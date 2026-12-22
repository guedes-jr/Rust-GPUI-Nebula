//! As chamadas ao Google Drive contra um servidor HTTP local que imita a API.

use std::{
    collections::HashSet,
    io::{BufRead as _, BufReader, Read as _, Write as _},
    net::TcpListener,
    sync::{Arc, Mutex},
};

use nebula_backup::drive::Drive;
use nebula_model::{BlockKind, PageDoc, PageId, PageTree};
use nebula_storage::{AssetLibrary, Store};
use nebula_sync::drive::{DrivePages, share, sync_assets};
use serde_json::{Value, json};

#[derive(Clone)]
struct File {
    id: String,
    name: String,
    parent: String,
    bytes: Vec<u8>,
}

#[derive(Default)]
struct Cloud {
    files: Vec<File>,
    permissions: Vec<Value>,
}

/// Os valores de `query`, sem os `%XX`.
fn decode(text: &str) -> String {
    let mut out = Vec::new();
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        out.push(match byte {
            b'+' => b' ',
            b'%' => {
                let hex = [bytes.next().unwrap(), bytes.next().unwrap()];
                u8::from_str_radix(std::str::from_utf8(&hex).unwrap(), 16).unwrap()
            }
            other => other,
        });
    }
    String::from_utf8(out).unwrap()
}

/// O texto entre aspas simples depois de `key` numa busca do Drive.
fn quoted<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    query.split_once(key)?.1.split('\'').nth(1)
}

fn describe(file: &File) -> Value {
    // Só precisa mudar quando o conteúdo muda.
    let sum: u64 = file.bytes.iter().fold(7, |sum: u64, byte| {
        sum.wrapping_mul(31).wrapping_add(*byte as u64)
    });
    json!({ "id": file.id, "name": file.name, "md5Checksum": format!("{sum:x}"),
            "webViewLink": format!("https://docs.example/{}", file.id) })
}

fn answer(
    cloud: &mut Cloud,
    base: &str,
    method: &str,
    target: &str,
    body: Vec<u8>,
) -> (String, Vec<u8>) {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let query = decode(query);
    let id = path.rsplit('/').next().unwrap().to_string();
    let ok = |value: Value| (String::new(), value.to_string().into_bytes());
    let add = |cloud: &mut Cloud, body: &[u8], bytes: Vec<u8>| {
        let meta: Value = serde_json::from_slice(body).unwrap();
        let file = File {
            id: format!("id{}", cloud.files.len()),
            name: meta["name"].as_str().unwrap().into(),
            parent: meta["parents"][0].as_str().unwrap_or("root").into(),
            bytes,
        };
        cloud.files.push(file.clone());
        file
    };
    match (method, path) {
        ("GET", "/drive/v3/files") => {
            let files: Vec<Value> = cloud
                .files
                .iter()
                .filter(|file| quoted(&query, "name = ").is_none_or(|name| name == file.name))
                .filter(|file| {
                    let parent = query.split("' in parents").next().unwrap();
                    !query.contains("in parents") || parent.ends_with(&file.parent)
                })
                .map(describe)
                .collect();
            ok(json!({ "files": files }))
        }
        ("POST", "/drive/v3/files") => ok(describe(&add(cloud, &body, Vec::new()))),
        ("POST", "/upload/drive/v3/files") => {
            let file = add(cloud, &body, Vec::new());
            (
                format!("Location: {base}/session/{}\r\n", file.id),
                Vec::new(),
            )
        }
        ("PUT", _) | ("PATCH", _) => {
            let file = cloud.files.iter_mut().find(|file| file.id == id).unwrap();
            file.bytes = body;
            ok(describe(file))
        }
        ("POST", path) if path.ends_with("/permissions") => {
            cloud
                .permissions
                .push(serde_json::from_slice(&body).unwrap());
            ok(json!({}))
        }
        ("GET", _) => {
            let file = cloud.files.iter().find(|file| file.id == id).unwrap();
            if query.contains("alt=media") {
                (String::new(), file.bytes.clone())
            } else {
                ok(describe(file))
            }
        }
        other => panic!("chamada inesperada: {other:?}"),
    }
}

fn serve() -> (String, Arc<Mutex<Cloud>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let cloud = Arc::new(Mutex::new(Cloud::default()));
    let (url, state) = (base.clone(), cloud.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut first = String::new();
            reader.read_line(&mut first).unwrap();
            let mut size = 0;
            let mut authorized = false;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let line = line.trim().to_lowercase();
                if line.is_empty() {
                    break;
                }
                if let Some(value) = line.strip_prefix("content-length: ") {
                    size = value.parse().unwrap();
                }
                authorized |= line == "authorization: bearer teste";
            }
            assert!(authorized, "sem o token: {first}");
            let mut body = vec![0; size];
            reader.read_exact(&mut body).unwrap();
            let mut parts = first.split(' ');
            let (method, target) = (parts.next().unwrap(), parts.next().unwrap());
            let (headers, reply) = answer(&mut state.lock().unwrap(), &url, method, target, body);
            write!(
                stream,
                "HTTP/1.1 200 OK\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
                reply.len()
            )
            .unwrap();
            stream.write_all(&reply).unwrap();
        }
    });
    (base, cloud)
}

fn round(drive: &mut Drive, tree: &mut PageTree, store: &mut Store) {
    let records = store.sync_records().unwrap();
    let pulled = nebula_sync::pull(&mut DrivePages::open(drive).unwrap(), &records).unwrap();
    let merged = nebula_sync::merge(pulled, tree, store, |_, _| None).unwrap();
    store.save_tree(tree).unwrap();
    let uploads = nebula_sync::plan(&merged, tree, store).unwrap();
    let (sent, error) = nebula_sync::push(&mut DrivePages::open(drive).unwrap(), uploads);
    assert!(error.is_none(), "{error:?}");
    nebula_sync::finish(store, &sent).unwrap();
}

#[test]
fn pages_images_and_shared_copies_go_through_the_api() {
    let (base, cloud) = serve();
    let mut drive = Drive::for_tests(&base);

    let mut store = Store::open_in_memory().unwrap();
    let mut tree = PageTree::default();
    let id = tree.create(None).unwrap();
    tree.rename(id, "Notas").unwrap();
    store.save_tree(&tree).unwrap();
    let doc = PageDoc::with_blocks(&[(BlockKind::Paragraph, 0, "olá")]);
    store.save_content(id, &doc.snapshot(), "olá").unwrap();
    round(&mut drive, &mut tree, &mut store);
    // De novo, depois de mudar: troca o arquivo em vez de criar outro.
    std::thread::sleep(std::time::Duration::from_millis(3));
    tree.rename(id, "Notas 2").unwrap();
    store.save_tree(&tree).unwrap();
    round(&mut drive, &mut tree, &mut store);
    let names: Vec<String> = cloud
        .lock()
        .unwrap()
        .files
        .iter()
        .map(|file| file.name.clone())
        .collect();
    assert_eq!(names, ["Nebula", "paginas", &format!("{id}.nebula-page")]);

    let mut other = Store::open_in_memory().unwrap();
    let mut other_tree = PageTree::default();
    round(&mut drive, &mut other_tree, &mut other);
    assert_eq!(other_tree.get(id).unwrap().title, "Notas 2");
    assert!(other.load_content(id).unwrap().is_some());

    // Uma imagem sobe de um lado e desce do outro.
    let dir = std::env::temp_dir().join(format!("nebula-drive-{}", PageId::new()));
    let (here, there) = (
        AssetLibrary::new(dir.join("a")),
        AssetLibrary::new(dir.join("b")),
    );
    let picture = here.import_bytes(b"imagem", "foto.png").unwrap().id;
    let wanted = HashSet::from([picture.clone()]);
    assert_eq!(sync_assets(&mut drive, &here, &wanted).unwrap(), 0);
    assert_eq!(sync_assets(&mut drive, &there, &wanted).unwrap(), 1);
    assert_eq!(std::fs::read(there.path(&picture)).unwrap(), b"imagem");

    let (file, link) = share(&mut drive, None, "Notas", "<p>oi</p>", None).unwrap();
    assert_eq!(link, format!("https://docs.example/{file}"));
    let (again, _) = share(
        &mut drive,
        Some(&file),
        "Notas",
        "<p>2</p>",
        Some("a@b.com"),
    )
    .unwrap();
    assert_eq!(again, file);
    let cloud = cloud.lock().unwrap();
    assert_eq!(cloud.permissions[0]["type"], "anyone");
    assert_eq!(cloud.permissions[1]["emailAddress"], "a@b.com");
    std::fs::remove_dir_all(&dir).ok();
}
