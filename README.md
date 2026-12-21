# Nebula

App desktop (macOS + Linux) no estilo Notion, 100% Rust, focado em documentação
técnica com código e imagens. O plano completo está em [PLANO.md](PLANO.md).

> Nome provisório.

## Rodando

```sh
cargo run -p nebula-app          # abre o app
cargo test --workspace           # testes
cargo clippy --workspace --all-targets
cargo fmt --all
```

O workspace fica em `~/Library/Application Support/Nebula/` (macOS) ou
`~/.local/share/nebula/` (Linux). Para usar outro arquivo:
`NEBULA_WORKSPACE=/caminho/teste.nebula cargo run -p nebula-app`.
Imagens e anexos ficam na pasta `assets/` ao lado do arquivo do workspace,
com o hash do conteúdo como nome.

## Instaladores

```sh
./scripts/bundle-macos.sh   # dist/Nebula.app e dist/Nebula-<versão>.dmg (universal)
./scripts/bundle-linux.sh   # dist/nebula_<versão>_<arq>.deb e, com o appimagetool, o AppImage
```

O app do macOS é universal: roda em Apple Silicon e Intel (macOS 11 ou mais
novo). Para um build rápido só da arquitetura desta máquina, use
`NEBULA_UNIVERSAL=0 ./scripts/bundle-macos.sh`.

No macOS, sem configuração o app recebe uma assinatura ad hoc (abre na máquina
que o gerou; em outras, o Gatekeeper pede "Abrir" com o botão direito). Para
distribuir, defina `NEBULA_SIGN_IDENTITY="Developer ID Application: …"` e, para
notarizar, `NEBULA_NOTARY_PROFILE` (perfil do `xcrun notarytool store-credentials`).

Uma tag `v*` publicada no GitHub roda `.github/workflows/release.yml`, que gera
os instaladores das duas plataformas e anexa ao release (assinatura opcional,
pelos secrets descritos no arquivo).

## Toolchain

- Rust stable recente (o GPUI acompanha a última stable): `rustup update stable`.
- **macOS:** Xcode Command Line Tools (`xcode-select --install`).
- **Linux (Debian/Ubuntu):**

  ```sh
  sudo apt-get install -y clang pkg-config \
    libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
    libx11-xcb-dev libxcb1-dev libvulkan-dev \
    libfontconfig-dev libfreetype-dev libssl-dev libzstd-dev
  ```

  Fedora: `sudo dnf install clang pkgconf libxkbcommon-x11-devel wayland-devel
  libxcb-devel vulkan-loader-devel fontconfig-devel freetype-devel openssl-devel libzstd-devel`.

## Estrutura

| Crate | Papel |
|---|---|
| `nebula-app` | binário: janela, menus, atalhos |
| `nebula-theme` | paleta, gradiente, fontes e tema do gpui-component |
| `nebula-ui` | views: workspace, sidebar, página |
| `nebula-model` | árvore de páginas e blocos (Loro), sem GPUI |
| `nebula-storage` | SQLite (WAL) e busca FTS5 (palavras + trechos), sem GPUI |
| `nebula-editor` | editor de blocos da página |
| `nebula-io` | importar e exportar (Markdown, HTML, PDF, Notion), sem GPUI |
| `nebula-backup` | backups locais (os 5 mais recentes) e envio ao Google Drive, sem GPUI |

`model`, `storage`, `io` e `backup` não dependem de GPUI. Arquivos grandes ficam
divididos em submódulos por assunto (`editor/`, `block/`, `workspace/`).

## Backup e Google Drive

O app faz uma cópia do workspace por dia em `backups/`, ao lado do arquivo do
workspace, e guarda as 5 mais recentes (Configurações → Backup automático).
Para restaurar, feche o app e troque o `workspace.nebula` por um dos backups.

O envio ao Google Drive só acontece depois que a pessoa conecta a conta nas
Configurações (autorizando no navegador) e com o envio ligado. Os backups vão
para a pasta "Nebula Backups", e as imagens e anexos para a subpasta `assets/`.
O escopo é `drive.file`: o app só enxerga os arquivos que ele mesmo criou. O
token fica no chaveiro do sistema (Keychain ou Secret Service), nunca no
workspace.

A build precisa de um cliente OAuth do Google, do tipo "App para computador",
criado no Google Cloud Console com a Google Drive API ativada. Passe o cliente
na compilação ou ao rodar:

```sh
NEBULA_GOOGLE_CLIENT_ID=… NEBULA_GOOGLE_CLIENT_SECRET=… cargo run -p nebula-app
```

Sem ele, a seção do Drive avisa que a integração não está configurada.

## Atalhos

| Ação | macOS | Linux |
|---|---|---|
| Buscar páginas, conteúdo, comandos e modelos | ⌘K | Ctrl+K |
| Link para outra página | `[[` | `[[` |
| Negrito / itálico / código / tachado | ⌘B / ⌘I / ⌘E / ⌘⇧X | Ctrl+B / Ctrl+I / Ctrl+E / Ctrl+Shift+X |
| Link no texto selecionado | ⌘K | Ctrl+K |
| Selecionar o bloco / estender | Esc, ⇧↑ ⇧↓ | Esc, Shift+↑ Shift+↓ |
| Selecionar todos os blocos | ⌘A duas vezes | Ctrl+A duas vezes |
| Sair de um bloco de código | ⌘Enter | Ctrl+Enter |
| Selecionar vários blocos | ⇧+clique | Shift+clique |
| Configurações | ⌘, | Ctrl+, |
| Nova página | ⌘N | Ctrl+N |
| Mostrar/ocultar sidebar | ⌘\ | Ctrl+\ |
| Voltar / avançar | ⌘[ / ⌘] | Alt+← / Alt+→ |
| Nova aba / fechar aba | ⌘T / ⌘W | Ctrl+T / Ctrl+W |
| Próxima / anterior aba | ⌃Tab, ⌘⇧] / ⌃⇧Tab, ⌘⇧[ | Ctrl+Tab, Ctrl+PgDn / Ctrl+Shift+Tab, Ctrl+PgUp |
| Ir para a aba 1…9 (9 = última) | ⌘1…⌘9 | Alt+1…Alt+9 |
| Abrir página em nova aba | ⌘+clique | Ctrl+clique |
| Sair | ⌘Q | Ctrl+Q |

## Licença

Código sob a [licença MIT](LICENSE). As fontes incluídas em `assets/fonts/`
(Inter e JetBrains Mono) usam a SIL Open Font License, e os ícones em
`assets/icons/` vêm do [Lucide](https://lucide.dev) (licença ISC); os textos
estão ao lado de cada um.
