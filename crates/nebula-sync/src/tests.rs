use super::*;
use nebula_model::{BlockKind, Placement};

/// Um Drive na memória.
#[derive(Default)]
struct Memory {
    files: Vec<(RemoteFile, Vec<u8>)>,
    saves: usize,
}

impl Remote for Memory {
    fn list(&mut self) -> Result<Vec<RemoteFile>> {
        Ok(self.files.iter().map(|(file, _)| file.clone()).collect())
    }
    fn download(&mut self, id: &str) -> Result<Vec<u8>> {
        let found = self.files.iter().find(|(file, _)| file.id == id);
        Ok(found.expect("existe").1.clone())
    }
    fn save(&mut self, id: Option<&str>, name: &str, bytes: &[u8]) -> Result<RemoteFile> {
        self.saves += 1;
        let file = RemoteFile {
            id: id.map_or_else(|| format!("f{}", self.files.len()), str::to_string),
            name: name.into(),
            checksum: format!("v{}", self.saves),
        };
        match self.files.iter_mut().find(|(other, _)| other.id == file.id) {
            Some(slot) => *slot = (file.clone(), bytes.to_vec()),
            None => self.files.push((file.clone(), bytes.to_vec())),
        }
        Ok(file)
    }
}

struct Device {
    tree: PageTree,
    store: Store,
}

impl Device {
    fn new() -> Self {
        Self {
            tree: PageTree::default(),
            store: Store::open_in_memory().unwrap(),
        }
    }

    fn page(&mut self, title: &str, parent: Option<PageId>, text: &str) -> PageId {
        let id = self.tree.create(parent).unwrap();
        self.tree.rename(id, title).unwrap();
        self.store.save_tree(&self.tree).unwrap();
        self.save(
            id,
            &PageDoc::with_blocks(&[(BlockKind::Paragraph, 0, text)]),
        );
        id
    }

    fn save(&mut self, id: PageId, doc: &PageDoc) {
        tick();
        self.store
            .save_content(id, &doc.snapshot(), &doc.plain_text())
            .unwrap();
    }

    fn doc(&self, id: PageId) -> PageDoc {
        PageDoc::from_snapshot(&self.store.load_content(id).unwrap().unwrap()).unwrap()
    }

    fn append(&mut self, id: PageId, text: &str) {
        let mut doc = self.doc(id);
        let last = doc.blocks().last().unwrap().id;
        doc.insert_after(last, BlockKind::Paragraph, text).unwrap();
        self.save(id, &doc);
    }

    fn pull(&mut self, remote: &mut Memory) -> Pulled {
        pull(remote, &self.store.sync_records().unwrap()).unwrap()
    }

    fn rest(&mut self, pulled: Pulled) -> Vec<Upload> {
        let merged = merge(pulled, &mut self.tree, &mut self.store, |_, _| None).unwrap();
        assert!(merged.errors.is_empty(), "{:?}", merged.errors);
        self.store.save_tree(&self.tree).unwrap();
        plan(&merged, &self.tree, &mut self.store).unwrap()
    }

    fn send(&mut self, remote: &mut Memory, uploads: Vec<Upload>) {
        let (sent, error) = push(remote, uploads);
        assert!(error.is_none());
        finish(&mut self.store, &sent).unwrap();
    }

    fn sync(&mut self, remote: &mut Memory) {
        let pulled = self.pull(remote);
        let uploads = self.rest(pulled);
        self.send(remote, uploads);
    }

    fn outline(&self) -> Vec<(String, Option<PageId>)> {
        self.tree
            .all()
            .iter()
            .map(|page| (page.title.clone(), page.parent))
            .collect()
    }
}

/// Garante que duas mudanças seguidas tenham horários diferentes.
fn tick() {
    std::thread::sleep(std::time::Duration::from_millis(3));
}

fn pair() -> (Memory, Device, Device, PageId) {
    let mut drive = Memory::default();
    let (mut a, mut b) = (Device::new(), Device::new());
    let id = a.page("Notas", None, "primeira");
    a.sync(&mut drive);
    b.sync(&mut drive);
    (drive, a, b, id)
}

#[test]
fn a_new_device_gets_every_page_in_its_place() {
    let mut drive = Memory::default();
    let mut a = Device::new();
    let one = a.page("Um", None, "um");
    let two = a.page("Dois", None, "dois");
    let child = a.page("Filha", Some(one), "filha");
    a.page("Neta", Some(child), "neta");
    a.page("Filha 2", Some(one), "filha 2");
    tick();
    a.tree.move_page(two, Placement::Before(one)).unwrap();
    a.store.save_tree(&a.tree).unwrap();
    a.sync(&mut drive);

    let mut b = Device::new();
    b.sync(&mut drive);
    for parent in [None, Some(one), Some(child)] {
        let titles = |device: &Device| -> Vec<String> {
            let children = device.tree.children_of(parent);
            children.map(|page| page.title.clone()).collect()
        };
        assert_eq!(titles(&a), titles(&b));
    }
    assert_eq!(b.doc(child).plain_text(), a.doc(child).plain_text());

    // Sem mudanças, nada é enviado.
    let saves = drive.saves;
    a.sync(&mut drive);
    b.sync(&mut drive);
    assert_eq!(drive.saves, saves);
}

#[test]
fn edits_on_both_devices_are_kept() {
    let (mut drive, mut a, mut b, id) = pair();
    a.append(id, "do A");
    b.append(id, "do B");
    tick();
    b.tree.rename(id, "Notas do B").unwrap();
    b.store.save_tree(&b.tree).unwrap();
    a.sync(&mut drive);
    b.sync(&mut drive);
    a.sync(&mut drive);
    let text = a.doc(id).plain_text();
    assert!(text.contains("do A") && text.contains("do B"), "{text}");
    assert_eq!(text, b.doc(id).plain_text());
    assert_eq!(a.tree.get(id).unwrap().title, "Notas do B");
    assert_eq!(a.outline(), b.outline());
    assert!(!b.store.versions(id).unwrap().is_empty());
}

#[test]
fn uploads_at_the_same_time_lose_nothing() {
    let (mut drive, mut a, mut b, id) = pair();
    a.append(id, "do A");
    b.append(id, "do B");
    // Os dois leem antes de qualquer um enviar; o envio do B cobre o do A.
    let (from_a, from_b) = (a.pull(&mut drive), b.pull(&mut drive));
    let (from_a, from_b) = (a.rest(from_a), b.rest(from_b));
    a.send(&mut drive, from_a);
    b.send(&mut drive, from_b);
    a.sync(&mut drive);
    b.sync(&mut drive);
    let text = b.doc(id).plain_text();
    assert!(text.contains("do A") && text.contains("do B"), "{text}");
    assert_eq!(text, a.doc(id).plain_text());
}

#[test]
fn deletions_travel_unless_the_page_was_edited_later() {
    let (mut drive, mut a, mut b, id) = pair();
    let other = a.page("Outra", None, "outra");
    a.sync(&mut drive);
    b.sync(&mut drive);

    tick();
    a.tree.delete(id).unwrap();
    a.tree.delete(other).unwrap();
    a.store.save_tree(&a.tree).unwrap();
    b.append(other, "ainda preciso");
    a.sync(&mut drive);
    b.sync(&mut drive);
    assert!(b.tree.get(id).is_none(), "excluída nos dois");
    assert!(b.tree.get(other).is_some(), "editada depois, fica");
    a.sync(&mut drive);
    assert!(a.tree.get(id).is_none());
    assert!(a.doc(other).plain_text().contains("ainda preciso"));
    let saves = drive.saves;
    b.sync(&mut drive);
    a.sync(&mut drive);
    assert_eq!(drive.saves, saves, "assentou");
}

#[test]
fn a_page_added_under_a_deleted_one_survives() {
    let (mut drive, mut a, mut b, id) = pair();
    tick();
    a.tree.delete(id).unwrap();
    a.store.save_tree(&a.tree).unwrap();
    a.sync(&mut drive);
    // B excluiria a mãe, mas criou uma filha nela. A mãe não mudou.
    let child = b.tree.create(Some(id)).unwrap();
    b.store.save_tree(&b.tree).unwrap();
    b.sync(&mut drive);
    assert!(b.tree.get(id).is_none());
    assert_eq!(b.tree.get(child).unwrap().parent, None);
}

#[test]
fn a_file_removed_from_drive_is_sent_again_and_junk_is_left_alone() {
    let (mut drive, mut a, _, id) = pair();
    drive.files.clear();
    a.sync(&mut drive);
    assert_eq!(drive.files.len(), 1);

    drive.files[0].0.checksum = "outro".into();
    drive.files[0].1 = b"NEBULA9\nfuturo".to_vec();
    a.append(id, "mais");
    let pulled = a.pull(&mut drive);
    let merged = merge(pulled, &mut a.tree, &mut a.store, |_, _| None).unwrap();
    assert_eq!(merged.errors.len(), 1);
    assert!(plan(&merged, &a.tree, &mut a.store).unwrap().is_empty());
}
