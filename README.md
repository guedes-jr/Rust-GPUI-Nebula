# Nebula

App desktop (macOS + Linux) no estilo Notion, 100% Rust, focado em documentação
técnica com código e imagens. As páginas ficam no seu computador: não precisa de
conta nem de internet para escrever.

**[Baixar a última versão](https://github.com/guedes-jr/Rust-GPUI-Nebula/releases/latest)** ·
[Novidades](CHANGELOG.md) · [Plano](PLANO.md) · [Privacidade](PRIVACY.md)

![Página inicial de um projeto no Nebula, com capa, dica e checklist](docs/imagens/inicio.webp)

> Nome provisório.

## O que dá para fazer

**Documentar código**, com cores por linguagem, nome do arquivo, destaques e tabelas.

![Página com um bloco de código Rust, um aviso e uma tabela](docs/imagens/codigo.webp)

**Desenhar diagramas** em Mermaid. Fluxogramas também podem ser editados clicando
no desenho.

![Fluxograma de um pedido, com o código Mermaid acima do desenho](docs/imagens/fluxograma.webp)

**Organizar tarefas** numa tabela com tipos de coluna, filtros e ordenação, e ver os
mesmos dados como quadro, calendário ou gráfico.

| Quadro | Calendário |
|---|---|
| ![Quadro de tarefas separado por status](docs/imagens/quadro.webp) | ![Calendário com as entregas do mês](docs/imagens/calendario.webp) |
| **Tabela** | **Gráfico** |
| ![Lista de tarefas com status, área e data](docs/imagens/lista.webp) | ![Gráfico de barras com as páginas por mês](docs/imagens/graficos.webp) |

**Aprender no próprio app**, com guias passo a passo na área Docs.

![Área Docs com o guia de primeiros passos](docs/imagens/docs.webp)

E mais: busca em tudo com `⌘K`, histórico de versões, backup automático,
sincronização e compartilhamento pelo Google Drive, IA (Claude, OpenAI ou Gemini) com um
chat que cria e altera páginas, e importação e exportação em Markdown, HTML e PDF.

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
| `nebula-covers` | galeria de capas embutida e busca no Unsplash, sem GPUI |
| `nebula-update` | atualização pelos releases do GitHub, sem GPUI |
| `nebula-sync` | sincronização entre dispositivos e cópias compartilhadas pelo Drive, sem GPUI |
| `nebula-ai` | conexões com Claude, OpenAI e Gemini (app instalado ou chave de API), sem GPUI |
| `nebula-diagram` | diagramas Mermaid e gráficos em SVG, sem GPUI |

`model`, `storage`, `io`, `backup`, `covers`, `update`, `sync`, `ai` e
`diagram` não dependem de GPUI. Arquivos grandes ficam
divididos em submódulos por assunto (`editor/`, `block/`, `workspace/`).

## Docs no app

Os guias de `docs/guia/` e o `CHANGELOG.md` são embutidos no app (item "Docs" da
sidebar). Ao publicar uma versão, troque "Próxima versão" no changelog pelo número
e a data: um teste falha se a versão do `Cargo.toml` não estiver lá.

## Backup e Google Drive

O app faz uma cópia do workspace por dia em `backups/`, ao lado do arquivo do
workspace, e guarda as 5 mais recentes (Configurações → Backup automático).
Para restaurar, use Configurações → Backup: o estado atual é guardado antes. Se o
arquivo não abrir, o app oferece os backups em vez de começar vazio.

O envio ao Google Drive só acontece depois que a pessoa conecta a conta nas
Configurações (autorizando no navegador) e com o envio ligado. Os backups vão
para a pasta "Nebula", e as imagens e anexos para a subpasta `assets/`.
O escopo é `drive.file`: o app só enxerga os arquivos que ele mesmo criou. O
token fica no chaveiro do sistema (Keychain ou Secret Service), nunca no
workspace.

A build precisa de um cliente OAuth do Google, do tipo "App para computador",
criado no Google Cloud Console com a Google Drive API ativada. Guarde o JSON que
o Google oferece em `~/.config/nebula/google-oauth.json` e a compilação o usa
sozinha (passo a passo em `docs/guia/criar-acesso-google.md`). As variáveis
`NEBULA_GOOGLE_CLIENT_ID` e `NEBULA_GOOGLE_CLIENT_SECRET`, usadas no release,
têm prioridade sobre o arquivo.

Sem ele, a seção do Drive avisa que a integração não está configurada.

## Sincronização e compartilhamento

Com a mesma conta Google em vários computadores (Configurações → Conexões), as
páginas ficam iguais em todos: cada uma é um arquivo em `Nebula/paginas` no
Drive, juntado pelo histórico do Loro. Não é edição ao vivo: o app confere a cada
minuto, e envia poucos segundos depois de uma edição. "Compartilhar…" cria uma
cópia de leitura como documento do Google. Usa o mesmo cliente OAuth do backup.

## IA

Em Configurações → Conexões, escolha o Claude Code, o Codex, o Gemini CLI ou o
Antigravity instalado (com o login que você já tem), ou uma chave de API. Peça
pela seleção de texto, por `/ia`, pelo menu da página ou pela busca (⌘K: perguntar
às páginas, organizar). O painel mostra o que vai e para onde, e nada muda sem você
aceitar. As chaves ficam no chaveiro do sistema.

## Atualização automática

Ao abrir e a cada 6 horas o app consulta o último release no GitHub. Se houver
versão nova, baixa o instalador, confere o SHA-256 publicado pelo GitHub (e, no
macOS, a assinatura e a versão) e troca o app ao clicar em "Reiniciar para
atualizar" ou ao fechar. Dá para desligar em Configurações → Atualizações.

Vale para o `.app` no macOS e o AppImage no Linux. O `.deb` só avisa e abre a
página do release; builds de desenvolvimento só verificam quando se pede. Uma
versão só chega às pessoas quando a tag `v*` vira um release com os instaladores.

O teste com o release de verdade fica ignorado por padrão; ele troca a cópia
indicada: `NEBULA_TEST_APP=/tmp/x/Nebula.app cargo test -p nebula-update -- --ignored`.

## Capas

A galeria embutida funciona sem internet (créditos em
[assets/covers/CREDITS.md](assets/covers/CREDITS.md)). Para buscar no Unsplash,
crie um app em <https://unsplash.com/oauth/applications> e cole a Access Key no
seletor de capa: ela fica no chaveiro do sistema. Não a coloque na build, porque
o Unsplash exige que ela fique em segredo. Em desenvolvimento, também vale
`NEBULA_UNSPLASH_ACCESS_KEY`. As fotos do Unsplash são mostradas pelo endereço
original, como a API exige: sem internet, a capa mostra um gradiente.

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
