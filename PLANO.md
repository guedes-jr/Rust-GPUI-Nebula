# Nebula — Plano de Implementação

> Codinome provisório. App desktop (macOS + Linux) estilo Notion, 100% Rust, focado em
> **documentação técnica com código e imagens**. Compartilhamento e cloud ficam para uma fase
> posterior, mas a arquitetura já nasce preparada para eles.

---

## 1. Decisões de stack

| Camada | Escolha | Por quê |
|---|---|---|
| UI | **GPUI** (framework do editor Zed) + **gpui-component** | Renderização na GPU (Metal no macOS, Vulkan/Wayland/X11 no Linux), feita para editores de texto, 100% Rust, sem webview. gpui-component traz input, editor de código com tree-sitter, dock, menus, ícones e temas. |
| Modelo de documento | **Loro** (CRDT em Rust) | Árvore de blocos + rich text com histórico. Dá undo/redo grátis e deixa **sync, colaboração e cloud** prontos para depois, sem reescrever. |
| Persistência | **SQLite** (`rusqlite`, modo WAL) | Um arquivo por workspace: páginas (snapshot Loro), metadados e índice de busca. |
| Busca | **SQLite FTS5** | Busca full-text instantânea em títulos, texto e código. |
| Imagens/arquivos | Pasta `assets/` endereçada por hash (**blake3**) + crate `image` | Sem duplicatas, thumbnails em cache, fácil de sincronizar depois. |
| Highlight de código | **tree-sitter** (via gpui-component) | Highlight incremental e preciso, as mesmas gramáticas do Zed. |
| Markdown | **comrak** (GFM) | Importar/exportar `.md`, colar Markdown e mostrar o conteúdo como blocos. |
| Async/IO | `smol` (executor do GPUI) + `notify` | Watcher de arquivos e IO sem travar a UI. |
| Empacotamento | `cargo-bundle` (.app/.dmg) · `cargo-packager` (AppImage/.deb) | Builds nativos para as duas plataformas. |

**Alternativas avaliadas:** Tauri + Leptos (mais fácil para fazer o editor, mas roda em webview,
então perde o "tudo em Rust nativo"); egui/iced (o editor de texto rico é fraco e o visual fica
difícil de deixar premium); Slint (bom para formulários, ruim para editor de documentos).

---

## 2. Arquitetura (cargo workspace)

```
nebula/
├── Cargo.toml                 # workspace
├── crates/
│   ├── nebula-app/            # binário: janela, rotas, atalhos, ciclo de vida
│   ├── nebula-theme/          # design tokens (cores, gradientes, tipografia, espaçamento)
│   ├── nebula-ui/             # componentes: sidebar, tabs, command palette, menus
│   ├── nebula-model/          # schema de blocos sobre Loro (Page, Block, Inline marks)
│   ├── nebula-editor/         # editor de blocos: render, seleção, cursor, comandos, slash menu
│   ├── nebula-storage/        # SQLite, migrações, assets content-addressed
│   ├── nebula-backup/         # backups locais (5 mais recentes) e envio ao Google Drive
│   ├── nebula-io/             # import/export: Markdown, HTML, PDF, Notion export
│   └── nebula-sync/           # (fase futura) protocolo de sync / cloud
└── assets/                    # fontes, ícones, gramáticas
```

A busca (FTS5) mora em `nebula-storage`, junto da conexão SQLite.

Regra: `model`, `storage`, `io` e `backup` **não dependem de GPUI**. Eles ficam testáveis
isoladamente e podem ser reaproveitados no servidor cloud depois.

### Modelo de blocos

```
Workspace
└── Page (id, título, ícone, capa, parent_id → árvore de páginas)
    └── Block (id, tipo, props, filhos)
        tipos: paragraph · heading(1-3) · bullet/numbered/todo list · quote · callout
               divider · toggle · code{lang, filename?, wrap} · image{asset, width, caption}
               table (simples) · page_link · embed (futuro)
        inline: bold · italic · code · strike · link · mention(página)
```

---

## 3. Identidade visual

Tema escuro em tons de cinza neutro, com um gradiente **roxo → azul** usado só como destaque
(nunca em grandes áreas).

| Token | Valor | Uso |
|---|---|---|
| `bg.base` | `#0E0E11` | fundo da janela |
| `bg.surface` | `#16161B` | sidebar, painéis |
| `bg.elevated` | `#1E1E25` | menus, popovers, code blocks |
| `border.subtle` | `#2A2A33` | divisores |
| `text.primary` | `#E7E7EC` | texto |
| `text.muted` | `#8E8E9A` | placeholders, metadados |
| `accent.violet` | `#8B5CF6` | início do gradiente |
| `accent.indigo` | `#6366F1` | meio |
| `accent.blue` | `#3B82F6` | fim do gradiente |
| `gradient.accent` | `linear(135°, violet → blue)` | botão primário, indicador da página ativa, anel de foco, barra de progresso, seleção do slash menu |

- Tipografia: **Inter** (UI/texto) e **JetBrains Mono** (código), embutidas no app.
- Seleção de texto: violeta translúcido (`#8B5CF6` a 30%).
- Code blocks: tema de sintaxe próprio, alinhado com a paleta (strings em azul, keywords em violeta).
- Microanimações curtas (120–180 ms) em hover, abertura de menus e drag de blocos.

---

## 4. Fases

### Fase 0 — Fundação (≈1 semana)
- [x] Instalar toolchain: `rustup` (stable) e dependências de Linux documentadas no README. (`cargo-bundle` fica para a Fase 7.)
- [x] Workspace cargo + crates vazios, `clippy`/`rustfmt`, CI (GitHub Actions: macOS + Ubuntu).
- [x] Janela GPUI abrindo com o tema aplicado: sidebar + área de conteúdo.
- [x] `nebula-theme` com todos os tokens acima e o gradiente funcionando.

### Fase 1 — Shell do app (≈1–2 semanas)
- [x] Sidebar com árvore de páginas (criar, renomear, mover por drag, excluir → lixeira).
- [x] Abas de páginas e navegação voltar/avançar (histórico por aba, sessão restaurada ao abrir).
- [x] Command palette (`⌘K` / `Ctrl+K`): ir para página, criar página, executar comandos.
- [x] Persistência básica: workspace em SQLite, autosave com debounce.

### Fase 2 — Editor de blocos (núcleo, ≈3–4 semanas)
- [x] Render dos blocos de texto: parágrafo, títulos, listas, todo, quote, callout, divider, toggle.
- [x] Cursor, seleção dentro de um bloco e entre blocos, copiar/colar. *(blocos inteiros por teclado: Esc, ⇧↑/⇧↓, ⌘A; copiar/colar como Markdown. Arrastar o mouse pela margem seleciona vários blocos)*
- [x] **Slash menu** (`/`) para inserir qualquer bloco.
- [x] **Atalhos Markdown** ao digitar: `#`, `-`, `1.`, `[]`, `>`, ```` ``` ````, `---`.
- [x] Formatação inline (`⌘B/I/E`, links) e menu flutuante ao selecionar texto.
- [x] Arrastar blocos (handle `⋮⋮`), indentar/desindentar (Tab/Shift+Tab).
- [x] Undo/redo via Loro.

### Fase 3 — Code blocks de primeira classe (≈1–2 semanas)
- [x] Bloco de código com editor real: highlight tree-sitter, numeração de linhas, indentação automática.
- [x] Seletor de linguagem (com detecção automática ao colar) e nome de arquivo opcional.
- [x] Botão copiar, quebra de linha on/off, colapsar blocos longos.
- [x] Colar código vindo do VS Code/terminal mantendo a indentação.
- [x] Linguagens iniciais: Rust, Python, TS/JS, Go, Bash, SQL, JSON, YAML, TOML, HTML/CSS, Dockerfile. *(Dockerfile sem gramática: detecta, mas mostra sem cores)*

### Fase 4 — Imagens e arquivos (≈1–2 semanas)
- [x] Colar imagem da área de transferência (prints de tela) → cria o bloco de imagem na hora.
- [x] Drag & drop de arquivos do Finder/Nautilus.
- [x] Redimensionar pela borda, alinhar, legenda, visualizar em tela cheia (lightbox).
- [x] Assets deduplicados por hash, com miniaturas geradas em background para imagens grandes.
- [x] Anexos genéricos (PDF, zip) como bloco de arquivo.

### Fase 5 — Organização e busca (≈1 semana)
- [x] Busca global FTS5 (texto + código), com destaque dos termos. *(na command palette)*
- [x] Links entre páginas (`[[`) e backlinks ("Mencionada em").
- [x] Favoritos, páginas recentes, ícone e capa da página.
- [x] Templates de documentação (ex.: README, ADR, runbook, guia de API).

### Fase 6 — Import/Export (≈1 semana)
- [x] Exportar página/árvore para **Markdown + pasta de imagens**, **HTML estático** e **PDF**. *(PDF pelo diálogo de impressão do navegador)*
- [x] Importar Markdown (arquivo ou pasta) e o **export do Notion** (Markdown/CSV; cada CSV vira uma página com tabela).
- [x] Copiar página como Markdown.

### Fase 7 — Polimento e distribuição (≈1–2 semanas)
- [x] Performance: virtualização de blocos em páginas longas, meta de abertura < 300 ms e
      digitação < 8 ms por frame. *(2000 blocos: abre em ~70 ms, ~0,8 ms por frame)*
- [x] Configurações: fonte, largura da página, atalhos. *(atalhos listados; editar atalhos fica para depois)*
- [x] Builds `.dmg` (macOS, com assinatura e notarização) e `AppImage`/`.deb` (Linux). *(scripts em `scripts/`; assinatura/notarização precisam de uma conta Apple Developer; o build de Linux roda na CI de release e ainda não foi testado numa máquina Linux)*
- [x] Auto-update pelos releases do GitHub (`nebula-update`). *(`.app` no macOS e AppImage no Linux se trocam sozinhos; o `.deb` só avisa)*

### Melhorias pós-MVP
- [x] Blocos de código mostram até 50 linhas inteiros; acima disso começam recolhidos, com "Mostrar todas as N linhas".
- [x] Colunas: arrastar um bloco para a direita de outro põe os dois lado a lado (até 5 colunas); soltar acima/abaixo de um bloco de coluna entra nela, e a última coluna esvaziada desfaz o grupo. *(no Markdown/HTML exportado as colunas saem uma embaixo da outra)*

- [x] Busca melhor: índice de trechos (trigramas) que acha pedaços de palavras e de código
      (`Store` em `AssetStore`, `::new`), `"frases exatas"` e `-exclusões`; páginas na lixeira
      não ocupam vagas nos resultados; abrir um resultado leva o cursor ao trecho achado
      (abrindo toggles e código recolhidos).
- [x] Aviso de página grande (1000 blocos ou 4 MB gravados): oferece continuar numa página
      nova, irmã, com links de ida e volta; "Continuar aqui" só volta a avisar no dobro.
- [x] Backup automático diário guardando os 5 mais recentes, e envio ao Google Drive depois
      que a pessoa autoriza (OAuth com PKCE, escopo `drive.file`, token no chaveiro).
- [x] Seletor de capa: gradientes, galeria embutida (12 fotos da NASA), busca no Unsplash com a
      chave da pessoa e imagem do computador; com capa, o ícone fica sobre a borda dela.
- [x] Código reorganizado: `editor.rs`, `block.rs` e `workspace.rs` divididos em submódulos
      por assunto; o crate vazio `nebula-search` saiu.

### Proteção dos dados, IA e conta Google
- [x] Tela de erro quando o workspace não abre, restaurar backups pelo app, histórico de versões das páginas
- [x] Configurações em seções; diagramas Mermaid
- [x] Área Docs (guias e novidades)
- [x] Sumário, destaques com tipo, progresso no checklist e modelos de diagrama
- [x] Tabela com tipos de coluna (número, data, seleção, caixa), filtro e ordem; quadro (kanban), calendário e gráficos como visões da mesma tabela. *(as células continuam sendo texto; tipos e visão ficam em `columns` e em chaves do bloco, e no Markdown num comentário antes da tabela)*
- [x] Editor visual de fluxograma, sobre o desenho do Mermaid. *(o código continua sendo o que fica guardado, então as posições são automáticas; grupos e estilos só pelo código)*
- [x] Chat com a IA ao lado da página, que lê, cria e altera qualquer página, com desfazer por resposta.
- [x] IA pelos apps instalados (Claude Code, Codex, Gemini CLI, Antigravity) ou por chave de API: texto selecionado, `/ia`, perguntar às páginas, organizar
- [x] Sincronizar entre dispositivos da mesma conta Google e compartilhar cópias de leitura (falta testar com o Drive real: precisa do cliente OAuth)

### Fase 8 — Compartilhamento e cloud (a alinhar depois)
Já preparado pela escolha do Loro e pelo isolamento em `nebula-sync`:
- Publicar página como link público (HTML estático gerado pelo `nebula-io`).
- Servidor Rust (`axum` + Postgres + storage S3) reaproveitando `nebula-model`.
- Sync entre dispositivos e colaboração em tempo real via updates do Loro.
- Contas, permissões (leitura/edição) e criptografia ponta a ponta (opcional).

**Estimativa do MVP (fases 0–4):** ~8–11 semanas em ritmo de projeto pessoal dedicado.

---

## 5. Riscos e mitigação

| Risco | Mitigação |
|---|---|
| GPUI ainda é pré-1.0 e tem pouca documentação | Fixar a versão no `Cargo.lock`; usar o código do Zed e do gpui-component como referência; manter o editor atrás de uma interface própria. |
| Editor de blocos é a parte mais difícil | Começar com poucos tipos de bloco e uma seleção simples; criar testes de modelo (sem UI) para cada comando. |
| Diferenças no Linux (Wayland/X11, IME, clipboard de imagem) | CI em Ubuntu desde a Fase 0; testar em GNOME e KDE antes de fechar cada fase. |
| Perder dados | SQLite em WAL, snapshots Loro periódicos, backup automático diário do workspace (feito) e cópia no Google Drive (opcional). |

---

## 6. Uso da skill de engenharia reversa

Fica para **interoperabilidade**: entender formatos de export de outras ferramentas (Notion,
Obsidian, Confluence) para os importadores da Fase 6, e investigar o comportamento de apps de
referência em pontos específicos (ex.: o formato de clipboard que o Notion usa ao colar).
Nada de copiar código ou assets proprietários.

---

## 7. Próximos passos imediatos

Fases 0 a 7 concluídas (o bloco toggle e o nome de arquivo em código ficaram
para depois). Próximos:

1. Repositório remoto, para a CI e o release rodarem (e testar o build de Linux).
2. Pendências menores: editar atalhos, auto-update (depende de onde as versões
   serão publicadas). *(toggle, nome de arquivo, alinhamento de imagem, limpeza
   de assets sem uso, tabelas, miniaturas e seleção arrastando o mouse já feitos)*
3. Fase 8 (compartilhamento e cloud), quando alinharmos.
