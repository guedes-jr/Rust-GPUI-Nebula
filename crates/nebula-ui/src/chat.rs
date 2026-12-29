//! O chat com a IA, num painel à direita da página.
//!
//! A IA lê, busca e altera páginas pelas ações de [`nebula_ai::chat`], em
//! etapas. As mudanças valem na hora: cada resposta guarda como tudo estava,
//! para desfazer com um clique, e páginas excluídas só vão para a lixeira.

use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use gpui_kit::{
    AnyElement, AnyWindowHandle, Context, Entity, IntoElement, KeyDownEvent, ParentElement,
    ScrollHandle, SharedString, Styled, Subscription, TestSupportExt as _, Window,
    component::{
        Disableable, Icon, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Escape, InputEvent, Textarea, TextareaState},
        text::TextView,
        v_flex,
    },
    div,
    prelude::*,
    px,
};
use nebula_ai::chat::{self, Action, PageLine, Step, Target, Turn};
use nebula_editor::BlockEdit;
use nebula_model::{
    Block, BlockId, PageId, PageMeta, Placement, markdown::to_markdown, page_link, parse_page_link,
};
use nebula_storage::SearchQuery;
use nebula_theme::{accent_gradient_alpha, color, palette::*};

use crate::{
    assets::LucideIcon,
    cover::{Cover, GRADIENTS},
    dialog::{note, problem},
    settings::chip,
    workspace::{ToggleAiChat, Workspace},
};

const PANEL_WIDTH: f32 = 380.;
/// Numa janela mais estreita que isto, a sidebar dá lugar ao chat.
const NARROW_WINDOW: f32 = 1040.;
/// A conversa guardada para a próxima vez.
const HISTORY_SETTING: &str = "ai.chat";
/// `on` se o painel estava aberto.
const OPEN_SETTING: &str = "ai.chat_open";
/// Quantas mensagens guardar.
const MAX_SAVED: usize = 60;
const MAX_HITS: usize = 12;

const SUGGESTIONS: [(&str, &str); 5] = [
    (
        "Resumir esta página",
        "Resuma esta página em poucos tópicos.",
    ),
    (
        "Melhorar o texto",
        "Melhore a clareza e corrija a escrita desta página, sem mudar o sentido.",
    ),
    (
        "Criar uma subpágina",
        "Crie uma subpágina desta página sobre ",
    ),
    (
        "Listar as tarefas pendentes",
        "Procure nas minhas páginas as tarefas que ainda não foram marcadas e liste por página.",
    ),
    (
        "Organizar as páginas",
        "Veja a lista de páginas e organize: agrupe as que tratam do mesmo assunto e dê título às que não têm.",
    ),
];

/// Algo que a IA fez, e a página onde fez.
struct Done {
    text: String,
    page: Option<PageId>,
}

struct Message {
    person: bool,
    text: SharedString,
    done: Vec<Done>,
    undo: Undo,
    undone: bool,
    failed: Option<SharedString>,
}

impl Message {
    fn new(person: bool, text: String) -> Self {
        Self {
            person,
            text: text.into(),
            done: Vec::new(),
            undo: Undo::default(),
            undone: false,
            failed: None,
        }
    }

    fn turn(&self) -> Turn {
        let mut done: Vec<String> = self.done.iter().map(|done| done.text.clone()).collect();
        if self.undone {
            done.push("a pessoa desfez essas mudanças".into());
        }
        Turn {
            person: self.person,
            text: self.text.to_string(),
            done,
        }
    }
}

/// Como uma página estava antes da resposta, e como ficou.
struct PageBefore {
    before: PageMeta,
    /// A irmã que vinha antes dela.
    previous: Option<PageId>,
    after: Option<PageMeta>,
    /// Versões do conteúdo, se ele mudou: antes e depois.
    content: Option<(Vec<u8>, Vec<u8>)>,
}

impl PageBefore {
    fn changed(&self) -> bool {
        let place = |page: &PageMeta| PageMeta {
            updated_at: 0,
            ..page.clone()
        };
        self.content.is_some() || self.after.as_ref().map(place) != Some(place(&self.before))
    }
}

#[derive(Default)]
struct Undo {
    pages: Vec<PageBefore>,
    created: Vec<PageId>,
}

impl Undo {
    fn is_empty(&self) -> bool {
        self.pages.is_empty() && self.created.is_empty()
    }
}

/// A resposta em andamento.
struct Running {
    cancel: Arc<AtomicBool>,
    question: String,
    history: Vec<Turn>,
    current: Option<PageId>,
    steps: Vec<Step>,
    /// As páginas pelo número (menos um) que a IA usa.
    numbers: Vec<PageId>,
    names: HashMap<String, PageId>,
    /// Os blocos de cada página como a IA os viu, na ordem dos números.
    seen: HashMap<PageId, Vec<Block>>,
    done: Vec<Done>,
    undo: Undo,
}

pub(crate) struct ChatState {
    pub(crate) open: bool,
    pub(crate) input: Entity<TextareaState>,
    /// Mandar a página aberta junto.
    attach: bool,
    messages: Vec<Message>,
    running: Option<Running>,
    scroll: ScrollHandle,
    window: AnyWindowHandle,
    _subscription: Subscription,
}

impl ChatState {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 8)
                .soft_wrap(true)
                .submit_on_enter(true)
                .placeholder("Peça algo à IA…")
        });
        let subscription = cx.subscribe_in(&input, window, |this, input, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { shift: false, .. }) {
                let text = input.read(cx).value().to_string();
                this.send_chat(text, window, cx);
            }
        });
        Self {
            open: false,
            input,
            attach: true,
            messages: Vec::new(),
            running: None,
            scroll: ScrollHandle::new(),
            window: window.window_handle(),
            _subscription: subscription,
        }
    }

    /// A sidebar não cabe junto do chat nesta janela.
    pub(crate) fn hides_sidebar(&self, window: &Window) -> bool {
        self.open && window.viewport_size().width < px(NARROW_WINDOW)
    }
}

impl Workspace {
    pub(crate) fn start_chat(&mut self) {
        self.chat.open = self.read_flag(OPEN_SETTING).as_deref() == Some("on");
        self.chat.scroll.scroll_to_bottom();
        let Some(saved) = self.read_flag(HISTORY_SETTING) else {
            return;
        };
        self.chat.messages = chat::decode(&saved)
            .into_iter()
            .map(|turn| {
                let mut message = Message::new(turn.person, turn.text);
                message.done = turn
                    .done
                    .into_iter()
                    .map(|text| Done { text, page: None })
                    .collect();
                message
            })
            .collect();
    }

    fn save_chat(&mut self) {
        let skip = self.chat.messages.len().saturating_sub(MAX_SAVED);
        let turns: Vec<Turn> = self.chat.messages[skip..]
            .iter()
            .map(Message::turn)
            .collect();
        self.write_setting(HISTORY_SETTING, &chat::encode(&turns));
    }

    pub(crate) fn toggle_ai_chat(
        &mut self,
        _: &ToggleAiChat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chat.open {
            self.close_chat(window, cx);
        } else {
            self.open_chat(window, cx);
        }
    }

    pub(crate) fn open_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.chat.open = true;
        self.write_setting(OPEN_SETTING, "on");
        self.chat.scroll.scroll_to_bottom();
        self.chat
            .input
            .update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    /// Fechar não para a resposta em andamento.
    fn close_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.chat.open = false;
        self.write_setting(OPEN_SETTING, "off");
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    fn new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_chat(cx);
        self.chat.messages.clear();
        self.save_chat();
        self.open_chat(window, cx);
    }

    // Conversa

    pub(crate) fn send_chat(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let question = text.trim().to_string();
        if question.is_empty() || self.chat.running.is_some() || self.ai.destination().is_none() {
            return;
        }
        self.chat
            .input
            .update(cx, |input, cx| input.set_value("", window, cx));
        let history = self.chat.messages.iter().map(Message::turn).collect();
        self.chat
            .messages
            .push(Message::new(true, question.clone()));
        let (trashed, visible): (Vec<PageId>, Vec<PageId>) = self
            .tree
            .all()
            .iter()
            .map(|page| page.id)
            .partition(|id| self.tree.is_hidden(*id));
        self.chat.running = Some(Running {
            cancel: Arc::new(AtomicBool::new(false)),
            question,
            history,
            current: self.active_page().filter(|_| self.chat.attach),
            steps: Vec::new(),
            numbers: visible.into_iter().chain(trashed).collect(),
            names: HashMap::new(),
            seen: HashMap::new(),
            done: Vec::new(),
            undo: Undo::default(),
        });
        self.chat.scroll.scroll_to_bottom();
        self.ask_chat_step(cx);
    }

    fn ask_chat_step(&mut self, cx: &mut Context<Self>) {
        let Some(mut run) = self.chat.running.take() else {
            return;
        };
        let pages: Vec<PageLine> = run
            .numbers
            .iter()
            .enumerate()
            .filter_map(|(index, id)| {
                let page = self.tree.get(*id)?;
                Some(PageLine {
                    number: index + 1,
                    title: page.display_title().to_string(),
                    parent: page.parent.and_then(|parent| number_of(&run, parent)),
                    trashed: self.tree.is_hidden(*id),
                })
            })
            .collect();
        // A página aberta vai uma vez só, como estava no começo: depois disso
        // os números dela mudariam no meio da resposta.
        let current = run.current.map(|id| match run.seen.get(&id) {
            Some(blocks) if !run.steps.is_empty() => self.numbered_page(&run, id, blocks, 1),
            _ => {
                let blocks = self.page_blocks(id, cx);
                let text = self.numbered_page(&run, id, &blocks, 1);
                run.seen.insert(id, blocks);
                text
            }
        });
        let request = chat::request(
            &pages,
            current.as_deref(),
            &run.history,
            &run.question,
            &run.steps,
        );
        let cancel = run.cancel.clone();
        self.chat.running = Some(run);
        let window = self.chat.window;
        self.ask_ai(
            request,
            cancel.clone(),
            move |_, answer, cx| {
                // As ações precisam da janela.
                let this = cx.entity();
                cx.defer(move |cx| {
                    window
                        .update(cx, |_, window, cx| {
                            this.update(cx, |this, cx| {
                                if cancel.load(Ordering::Relaxed) {
                                    return;
                                }
                                match answer {
                                    Ok(answer) => this.chat_answered(&answer, window, cx),
                                    Err(error) => {
                                        this.finish_chat("", Some(format!("{error:#}")), cx)
                                    }
                                }
                            })
                        })
                        .ok();
                });
            },
            cx,
        );
        cx.notify();
    }

    fn chat_answered(&mut self, answer: &str, window: &mut Window, cx: &mut Context<Self>) {
        let parsed = chat::parse(answer);
        let Some(mut run) = self.chat.running.take() else {
            return;
        };
        if parsed.actions.is_empty() {
            let text = self.resolve_links(&run, &parsed.text);
            self.chat.running = Some(run);
            return self.finish_chat(&text, None, cx);
        }
        // Só volta para a IA se ela pediu para ver algo, ou se algo falhou.
        let mut again = false;
        let mut results = Vec::new();
        for (index, action) in parsed.actions.into_iter().enumerate() {
            let reads = matches!(action, Ok(Action::Ler { .. } | Action::Buscar { .. }));
            let result =
                action.and_then(|action| self.run_chat_action(&mut run, action, window, cx));
            again |= reads || result.is_err();
            results.push(match result {
                Ok(text) => format!("{}. {text}", index + 1),
                Err(error) => format!("{}. FALHOU: {error}", index + 1),
            });
        }
        let text = self.resolve_links(&run, &parsed.text);
        run.steps.push(Step {
            answer: answer.to_string(),
            results: results.join("\n\n"),
        });
        let steps = run.steps.len();
        self.chat.running = Some(run);
        self.chat.scroll.scroll_to_bottom();
        if !again {
            self.finish_chat(&text, None, cx);
        } else if steps >= chat::MAX_STEPS {
            let limit = "Parei porque o pedido precisou de etapas demais. Tente dividir em partes.";
            self.finish_chat(&text, Some(limit.into()), cx);
        } else {
            self.ask_chat_step(cx);
        }
    }

    fn finish_chat(&mut self, text: &str, failed: Option<String>, cx: &mut Context<Self>) {
        let Some(mut run) = self.chat.running.take() else {
            return;
        };
        for page in &mut run.undo.pages {
            page.after = self.tree.get(page.before.id).cloned();
        }
        // Uma ação que falhou pode não ter mudado nada.
        run.undo.pages.retain(PageBefore::changed);
        let text = if text.is_empty() && failed.is_none() {
            "Pronto."
        } else {
            text
        };
        let mut message = Message::new(false, text.to_string());
        message.done = run.done;
        message.undo = run.undo;
        message.failed = failed.map(SharedString::from);
        self.chat.messages.push(message);
        self.chat.scroll.scroll_to_bottom();
        self.save_chat();
        cx.notify();
    }

    /// O que já foi feito fica, e dá para desfazer.
    fn stop_chat(&mut self, cx: &mut Context<Self>) {
        if let Some(run) = &self.chat.running {
            run.cancel.store(true, Ordering::Relaxed);
            self.finish_chat("Parado.", None, cx);
        }
    }

    fn retry_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self
            .chat
            .messages
            .iter()
            .rposition(|message| message.person)
        else {
            return;
        };
        let question = self.chat.messages[at].text.to_string();
        // Uma tentativa que mudou algo fica na conversa, com o desfazer dela.
        if self.chat.messages[at..]
            .iter()
            .all(|message| message.undo.is_empty())
        {
            self.chat.messages.truncate(at);
        }
        self.send_chat(question, window, cx);
    }

    // O que a IA vê

    fn resolve_links(&self, run: &Running, text: &str) -> String {
        chat::replace_links(text, |target| find_page(run, target).ok().map(page_link))
    }

    /// Os blocos numerados, a partir do bloco `from`, até o limite de tamanho.
    fn numbered_page(&self, run: &Running, id: PageId, blocks: &[Block], from: usize) -> String {
        let title = self
            .tree
            .get(id)
            .map_or("", |page| page.display_title())
            .replace('"', "'");
        let number = number_of(run, id).unwrap_or(0);
        let mut text = format!("<pagina numero=\"{number}\" titulo=\"{title}\">\n");
        let from = from.max(1);
        let mut size = 0;
        for (index, block) in blocks.iter().enumerate().skip(from - 1) {
            let mut tag = (index + 1).to_string();
            if block.indent > 0 {
                tag.push_str(&format!(" nível {}", block.indent));
            }
            if let Some(slot) = block.column {
                tag.push_str(&format!(" coluna {}", slot.index + 1));
            }
            let mut flat = block.clone();
            flat.indent = 0;
            let line = format!("[{tag}] {}\n", to_markdown(&[flat]));
            size += line.len();
            if size > chat::PAGE_LIMIT && index >= from {
                text.push_str(&format!(
                    "(a página continua: leia com \"desde\":{})\n",
                    index + 1
                ));
                break;
            }
            text.push_str(&line);
        }
        text.push_str("</pagina>");
        text
    }

    fn search_for_chat(&mut self, run: &Running, text: &str, cx: &mut Context<Self>) -> String {
        // O que ainda não foi gravado também conta.
        self.flush(cx);
        let mut found: Vec<(PageId, String)> = self
            .store_search(&SearchQuery::parse(text), MAX_HITS, &[])
            .unwrap_or_default()
            .into_iter()
            .map(|hit| {
                let snippet = hit
                    .snippet
                    .replace([nebula_storage::MATCH_START, nebula_storage::MATCH_END], "");
                (hit.page, snippet)
            })
            .collect();
        if found.is_empty() {
            // Nenhuma página com todas as palavras: as que têm mais delas.
            found = self
                .rank_pages(text)
                .into_iter()
                .take(MAX_HITS)
                .map(|id| (id, String::new()))
                .collect();
        }
        if found.is_empty() {
            return format!("Busca por \"{text}\": nada encontrado.");
        }
        let lines: Vec<String> = found
            .into_iter()
            .filter_map(|(id, snippet)| {
                let title = self.tree.get(id)?.display_title();
                Some(format!(
                    "- página {} ({title:?}): {}",
                    number_of(run, id)?,
                    snippet.split_whitespace().collect::<Vec<_>>().join(" ")
                ))
            })
            .collect();
        format!("Busca por \"{text}\":\n{}", lines.join("\n"))
    }

    // Ações

    /// Guarda como a página está, na primeira vez que a resposta mexe nela.
    fn remember_page(&self, run: &mut Running, id: PageId) {
        let known = run.undo.created.contains(&id)
            || run.undo.pages.iter().any(|page| page.before.id == id);
        if let Some(page) = self.tree.get(id).filter(|_| !known) {
            run.undo.pages.push(PageBefore {
                before: page.clone(),
                previous: self.tree.previous_sibling(id),
                after: None,
                content: None,
            });
        }
    }

    fn run_chat_action(
        &mut self,
        run: &mut Running,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let done = match action {
            Action::Ler { pagina, desde } => {
                let id = find_page(run, &pagina)?;
                let blocks = self.page_blocks(id, cx);
                let text = self.numbered_page(run, id, &blocks, desde.unwrap_or(1));
                run.seen.insert(id, blocks);
                let label = format!("Leu {}", self.page_label(id));
                if !run.done.iter().any(|done| done.text == label) {
                    run.done.push(Done {
                        text: label,
                        page: Some(id),
                    });
                }
                return Ok(text);
            }
            Action::Buscar { texto } => {
                run.done.push(Done {
                    text: format!("Buscou “{texto}”"),
                    page: None,
                });
                return Ok(self.search_for_chat(run, &texto, cx));
            }
            Action::CriarPagina {
                titulo,
                texto,
                icone,
                dentro_de,
                apelido,
            } => {
                let parent = dentro_de
                    .map(|target| find_page(run, &target))
                    .transpose()?;
                let id = self
                    .tree
                    .create(parent)
                    .map_err(|error| error.to_string())?;
                run.undo.created.push(id);
                run.numbers.push(id);
                if let Some(name) = apelido {
                    run.names.insert(name, id);
                }
                self.tree.rename(id, titulo.trim()).ok();
                self.tree.set_icon(id, clean_icon(icone)).ok();
                if let Some(parent) = parent {
                    self.expanded.insert(parent);
                }
                self.changed(cx);
                let number = run.numbers.len();
                if !texto.trim().is_empty() {
                    let text = self.resolve_links(run, &texto);
                    self.edit_from_chat(run, id, BlockEdit::End(text), window, cx)?;
                }
                run.done.push(Done {
                    text: format!("Criou {}", self.page_label(id)),
                    page: Some(id),
                });
                return Ok(format!("Página criada, com o número {number}."));
            }
            Action::Inserir {
                pagina,
                depois_de,
                dentro,
                texto,
            } => {
                let id = find_page(run, &pagina)?;
                let text = self.resolve_links(run, &texto);
                let edit = match depois_de {
                    None => BlockEdit::End(text),
                    Some(0) => BlockEdit::Start(text),
                    Some(number) => BlockEdit::After {
                        block: seen_blocks(run, id, number, number)?[0].id,
                        inside: dentro,
                        text,
                    },
                };
                self.edit_from_chat(run, id, edit, window, cx)?;
                (format!("Escreveu em {}", self.page_label(id)), id)
            }
            Action::Trocar {
                pagina,
                de,
                ate,
                texto,
            } => {
                let id = find_page(run, &pagina)?;
                let blocks = self.unchanged_blocks(run, id, de, ate.unwrap_or(de), cx)?;
                let text = self.resolve_links(run, &texto);
                self.edit_from_chat(run, id, BlockEdit::Replace { blocks, text }, window, cx)?;
                (format!("Alterou {}", self.page_label(id)), id)
            }
            Action::ApagarBlocos { pagina, de, ate } => {
                let id = find_page(run, &pagina)?;
                let blocks = self.unchanged_blocks(run, id, de, ate.unwrap_or(de), cx)?;
                self.edit_from_chat(run, id, BlockEdit::Delete(blocks), window, cx)?;
                (format!("Apagou um trecho de {}", self.page_label(id)), id)
            }
            Action::Renomear { pagina, titulo } => {
                let id = find_page(run, &pagina)?;
                self.remember_page(run, id);
                let old = self.page_label(id);
                self.tree
                    .rename(id, titulo.trim())
                    .map_err(|error| error.to_string())?;
                self.refresh_from_chat(id, window, cx);
                (format!("Renomeou {old} para “{}”", titulo.trim()), id)
            }
            Action::Icone { pagina, icone } => {
                let id = find_page(run, &pagina)?;
                self.remember_page(run, id);
                self.tree
                    .set_icon(id, clean_icon(icone))
                    .map_err(|error| error.to_string())?;
                self.refresh_from_chat(id, window, cx);
                (format!("Trocou o ícone de {}", self.page_label(id)), id)
            }
            Action::Capa { pagina, capa } => {
                let id = find_page(run, &pagina)?;
                self.remember_page(run, id);
                let cover = capa.map(|index| Cover::Gradient(index % GRADIENTS.len()).encode());
                self.tree
                    .set_cover(id, cover)
                    .map_err(|error| error.to_string())?;
                self.refresh_from_chat(id, window, cx);
                (format!("Trocou a capa de {}", self.page_label(id)), id)
            }
            Action::Mover { pagina, dentro_de } => {
                let id = find_page(run, &pagina)?;
                let parent = dentro_de
                    .map(|target| find_page(run, &target))
                    .transpose()?;
                self.remember_page(run, id);
                self.tree
                    .move_page(id, Placement::Inside(parent))
                    .map_err(|error| error.to_string())?;
                self.expanded.extend(parent);
                self.changed(cx);
                let place = match parent {
                    Some(parent) => format!("para dentro de {}", self.page_label(parent)),
                    None => "para a raiz".into(),
                };
                (format!("Moveu {} {place}", self.page_label(id)), id)
            }
            Action::Favoritar { pagina, favorita } => {
                let id = find_page(run, &pagina)?;
                self.remember_page(run, id);
                self.tree
                    .set_favorite(id, favorita)
                    .map_err(|error| error.to_string())?;
                self.changed(cx);
                let label = self.page_label(id);
                if favorita {
                    (format!("Favoritou {label}"), id)
                } else {
                    (format!("Tirou {label} dos favoritos"), id)
                }
            }
            Action::Excluir { pagina } => {
                let id = find_page(run, &pagina)?;
                if self.tree.is_hidden(id) {
                    return Err("a página já está na lixeira".into());
                }
                self.remember_page(run, id);
                self.trash_page(id, window, cx);
                (format!("Mandou {} para a lixeira", self.page_label(id)), id)
            }
            Action::Restaurar { pagina } => {
                let id = find_page(run, &pagina)?;
                if !self.tree.get(id).is_some_and(|page| page.trashed) {
                    return Err("a página não está na lixeira".into());
                }
                self.remember_page(run, id);
                self.restore_page(id, cx);
                (format!("Restaurou {}", self.page_label(id)), id)
            }
            Action::Abrir { pagina } => {
                let id = find_page(run, &pagina)?;
                if self.tree.is_hidden(id) {
                    return Err("a página está na lixeira".into());
                }
                self.open_page(id, window, cx);
                return Ok("Página aberta.".into());
            }
        };
        let (text, page) = done;
        // Várias mudanças na mesma página viram uma linha só.
        if !run.done.iter().any(|done| done.text == text) {
            run.done.push(Done {
                text,
                page: Some(page),
            });
        }
        Ok("Feito.".into())
    }

    /// Depois de mudar título, ícone ou capa: a página aberta mostra na hora.
    fn refresh_from_chat(&mut self, id: PageId, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_page() == Some(id) {
            self.show_active(window, cx);
        } else {
            self.changed(cx);
        }
    }

    /// Os blocos de `from` a `to`, se continuam como a IA os viu.
    fn unchanged_blocks(
        &self,
        run: &Running,
        id: PageId,
        from: usize,
        to: usize,
        cx: &Context<Self>,
    ) -> Result<Vec<BlockId>, String> {
        let seen = seen_blocks(run, id, from, to)?;
        let now = self.page_blocks(id, cx);
        if !seen.iter().all(|block| now.contains(block)) {
            return Err("esses blocos mudaram desde que você viu a página; leia de novo".into());
        }
        Ok(seen.iter().map(|block| block.id).collect())
    }

    fn edit_from_chat(
        &mut self,
        run: &mut Running,
        id: PageId,
        edit: BlockEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.ensure_editor(id, window, cx);
        let Some(editor) = self.editors.get(&id).map(|open| open.editor.clone()) else {
            return Err("não deu para ler o conteúdo desta página".into());
        };
        self.remember_page(run, id);
        let before = editor.read(cx).doc().version();
        let first = run
            .undo
            .pages
            .iter()
            .any(|page| page.before.id == id && page.content.is_none());
        if first {
            self.keep_version(id, "Antes da IA", cx);
        }
        let edited = editor
            .update(cx, |editor, cx| editor.edit_blocks(&edit, window, cx))
            .map_err(|error| error.to_string())?;
        if !edited {
            return Err(
                "o texto está vazio, ou o bloco não existe mais; leia a página de novo".into(),
            );
        }
        let after = editor.read(cx).doc().version();
        if let Some(page) = run.undo.pages.iter_mut().find(|page| page.before.id == id) {
            let before = page.content.take().map_or(before, |(first, _)| first);
            page.content = Some((before, after));
        }
        Ok(())
    }

    /// Volta as páginas ao que eram antes da resposta. O que a pessoa mudou
    /// depois fica: nesse caso a página não volta, e um aviso diz qual.
    fn undo_chat(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat.running.is_some() {
            return;
        }
        let Some(message) = self.chat.messages.get_mut(index) else {
            return;
        };
        let undo = std::mem::take(&mut message.undo);
        message.undone = true;
        let mut kept: Vec<String> = Vec::new();
        for page in undo.pages.iter().rev() {
            let id = page.before.id;
            self.undo_page_place(page);
            if let Some((before, after)) = &page.content {
                self.ensure_editor(id, window, cx);
                let editor = self.editors.get(&id).map(|open| open.editor.clone());
                let restored = editor.is_some_and(|editor| {
                    editor.read(cx).doc().version() == *after
                        && editor
                            .update(cx, |editor, cx| editor.restore_version(before, window, cx))
                            .is_ok()
                });
                if !restored {
                    kept.push(self.page_label(id));
                }
            }
        }
        for id in undo.created {
            self.tree.trash(id).ok();
        }
        self.save_chat();
        self.changed(cx);
        self.repair_tabs(window, cx);
        self.show_active(window, cx);
        self.notify_user(
            if kept.is_empty() {
                "Mudanças da IA desfeitas".to_string()
            } else {
                format!(
                    "{} mudou depois: use o histórico da página",
                    kept.join(", ")
                )
            },
            cx,
        );
    }

    /// Título, ícone, capa, favorito e lugar; só o que ainda está como a IA deixou.
    fn undo_page_place(&mut self, page: &PageBefore) {
        let (before, id) = (&page.before, page.before.id);
        let (Some(after), Some(now)) = (&page.after, self.tree.get(id).cloned()) else {
            return;
        };
        if before.title != after.title && now.title == after.title {
            self.tree.rename(id, before.title.clone()).ok();
        }
        if before.icon != after.icon && now.icon == after.icon {
            self.tree.set_icon(id, before.icon.clone()).ok();
        }
        if before.cover != after.cover && now.cover == after.cover {
            self.tree.set_cover(id, before.cover.clone()).ok();
        }
        if before.favorite != after.favorite && now.favorite == after.favorite {
            self.tree.set_favorite(id, before.favorite).ok();
        }
        if before.trashed != after.trashed && now.trashed == after.trashed {
            if before.trashed {
                self.tree.trash(id).ok();
            } else {
                self.tree.restore(id).ok();
            }
        }
        if before.parent != after.parent && now.parent == after.parent {
            let sibling = page.previous.filter(|previous| {
                self.tree
                    .get(*previous)
                    .is_some_and(|previous| previous.parent == before.parent)
            });
            let first = self
                .tree
                .children_of(before.parent)
                .map(|page| page.id)
                .find(|other| *other != id);
            let placement = match (sibling, page.previous, first) {
                (Some(sibling), ..) => Placement::After(sibling),
                (None, None, Some(first)) => Placement::Before(first),
                _ => Placement::Inside(before.parent),
            };
            self.tree.move_page(id, placement).ok();
        }
    }

    // Desenho

    pub(crate) fn render_chat(&self, cx: &mut Context<Self>) -> AnyElement {
        let running = self.chat.running.is_some();
        let header_button = |id: &'static str, icon: Icon, tooltip: &'static str| {
            Button::new(id).ghost().xsmall().icon(icon).tooltip(tooltip)
        };
        let header = h_flex()
            .flex_none()
            .h(px(38.))
            .px_3()
            .gap_1()
            .border_b_1()
            .border_color(color(BORDER_SUBTLE))
            .child(
                Icon::new(LucideIcon::Sparkles)
                    .small()
                    .text_color(color(ACCENT_VIOLET_SOFT)),
            )
            .child(div().ml_1().flex_1().text_sm().child("Chat com a IA"))
            .child(
                header_button(
                    "chat-new",
                    Icon::new(LucideIcon::SquarePen),
                    "Nova conversa",
                )
                .on_click(cx.listener(|this, _, window, cx| this.new_chat(window, cx))),
            )
            .child(
                header_button("chat-close", Icon::new(IconName::Close), "Fechar")
                    .on_click(cx.listener(|this, _, window, cx| this.close_chat(window, cx))),
            );

        let last = self.chat.messages.len().saturating_sub(1);
        let messages: Vec<AnyElement> = self
            .chat
            .messages
            .iter()
            .enumerate()
            .map(|(index, message)| {
                if message.person {
                    render_question(message)
                } else {
                    self.render_answer(index, message, index == last && !running, cx)
                }
            })
            .collect();
        let empty = messages.is_empty() && !running;
        let body = div()
            .id("chat-messages")
            .test_support()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.chat.scroll)
            .child(
                v_flex()
                    .p_4()
                    .gap_5()
                    .when(empty, |this| this.child(self.render_chat_welcome(cx)))
                    .children(messages)
                    .children(self.chat.running.as_ref().map(|run| {
                        v_flex()
                            .gap_2()
                            .children(self.render_done("chat-running", &run.done, cx))
                            .child(note("Pensando…"))
                    })),
            );

        v_flex()
            .id("ai-chat")
            .test_support()
            .flex_none()
            .w(px(PANEL_WIDTH))
            .h_full()
            .bg(color(BG_SURFACE))
            .border_l_1()
            .border_color(color(BORDER_SUBTLE))
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                cx.stop_propagation();
                this.close_chat(window, cx);
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.close_chat(window, cx);
                }
            }))
            .child(header)
            .child(body)
            .child(self.render_chat_input(cx))
            .into_any_element()
    }

    fn render_chat_welcome(&self, cx: &mut Context<Self>) -> AnyElement {
        let column = v_flex()
            .pt_8()
            .gap_4()
            .child(div().text_lg().child("Como posso ajudar?"));
        if self.ai.destination().is_none() {
            return column
                .items_start()
                .child(note(
                    "Conecte uma IA primeiro: o Claude Code, o Codex ou o Gemini que você já usa, \
                     ou uma chave de API.",
                ))
                .child(self.connections_button("Conectar", cx))
                .into_any_element();
        }
        column
            .child(note(
                "Peça para criar, alterar, mover ou excluir conteúdo, nesta página ou em qualquer \
                 outra. As mudanças valem na hora, e você pode desfazer cada resposta.",
            ))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .children(
                        SUGGESTIONS
                            .iter()
                            .enumerate()
                            .map(|(index, (label, prompt))| {
                                chip(
                                    SharedString::from(format!("chat-suggestion-{index}")),
                                    (*label).into(),
                                    false,
                                )
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        // As que terminam em espaço esperam um complemento.
                                        if prompt.ends_with(' ') {
                                            this.chat.input.update(cx, |input, cx| {
                                                input.set_value(*prompt, window, cx);
                                                input.focus(window, cx);
                                                let end = prompt.len();
                                                input.set_selections(vec![(end..end, false)], cx);
                                            });
                                        } else {
                                            this.send_chat(prompt.to_string(), window, cx);
                                        }
                                    },
                                ))
                            }),
                    ),
            )
            .into_any_element()
    }

    fn render_answer(
        &self,
        index: usize,
        message: &Message,
        last: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let workspace = cx.entity().downgrade();
        let text = (!message.text.is_empty()).then(|| {
            TextView::markdown(
                SharedString::from(format!("chat-text-{index}")),
                message.text.clone(),
            )
            .selectable(true)
            .on_link_click(move |url, _, window, cx| {
                workspace
                    .update(cx, |this, cx| match parse_page_link(url) {
                        Some(id) => this.open_page(id, window, cx),
                        None if url.starts_with("https://") => cx.open_url(url),
                        None => {}
                    })
                    .ok();
            })
        });
        let failed = message.failed.is_some();
        v_flex()
            .id(("chat-answer", index))
            .test_support()
            .gap_2()
            .children(self.render_done(&format!("chat-done-{index}"), &message.done, cx))
            .children(text.map(|text| {
                div()
                    .w_full()
                    .min_w_0()
                    .text_sm()
                    .line_height(gpui_kit::relative(1.55))
                    .text_color(color(TEXT_PRIMARY))
                    .child(text)
            }))
            .children(message.failed.clone().map(problem))
            .child(
                h_flex()
                    .gap_1()
                    .when(!message.undo.is_empty(), |this| {
                        this.child(
                            Button::new(("chat-undo", index))
                                .xsmall()
                                .icon(Icon::new(IconName::Undo2))
                                .label("Desfazer")
                                .disabled(self.chat.running.is_some())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.undo_chat(index, window, cx)
                                })),
                        )
                    })
                    .when(message.undone, |this| this.child(note("Desfeito")))
                    .when(failed && last, |this| {
                        this.child(
                            Button::new("chat-retry")
                                .xsmall()
                                .label("Tentar de novo")
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.retry_chat(window, cx)),
                                ),
                        )
                    }),
            )
            .into_any_element()
    }

    /// As linhas do que a IA fez; clicar abre a página.
    fn render_done(&self, id: &str, done: &[Done], cx: &mut Context<Self>) -> Vec<AnyElement> {
        done.iter()
            .enumerate()
            .map(|(index, done)| {
                let page = done.page.filter(|page| self.tree.get(*page).is_some());
                h_flex()
                    .id(SharedString::from(format!("{id}-{index}")))
                    .test_support()
                    .items_start()
                    .gap_2()
                    .text_xs()
                    .text_color(color(TEXT_MUTED))
                    .child(
                        Icon::new(IconName::Check)
                            .xsmall()
                            .text_color(color(ACCENT_VIOLET_SOFT)),
                    )
                    .child(div().flex_1().min_w_0().child(done.text.clone()))
                    .when_some(page, |this, page| {
                        this.cursor_pointer()
                            .hover(|style| style.text_color(color(TEXT_PRIMARY)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if !this.tree.is_hidden(page) {
                                    this.open_page(page, window, cx);
                                }
                            }))
                    })
                    .into_any_element()
            })
            .collect()
    }

    fn render_chat_input(&self, cx: &mut Context<Self>) -> AnyElement {
        let running = self.chat.running.is_some();
        let destination = self.ai.destination();
        let send = if running {
            Button::new("chat-stop")
                .small()
                .icon(Icon::new(LucideIcon::Square))
                .tooltip("Parar")
                .on_click(cx.listener(|this, _, _, cx| this.stop_chat(cx)))
        } else {
            Button::new("chat-send")
                .primary()
                .small()
                .icon(Icon::new(IconName::ArrowUp))
                .tooltip("Enviar (Enter)")
                .disabled(destination.is_none())
                .on_click(cx.listener(|this, _, window, cx| {
                    let text = this.chat.input.read(cx).value().to_string();
                    this.send_chat(text, window, cx);
                }))
        };
        // A página aberta, que vai junto; clicar tira ou põe de volta.
        let attach = self.chat.attach;
        let page = self.active_page().map(|id| {
            h_flex()
                .id("chat-attach")
                .test_support()
                .min_w_0()
                .gap_1()
                .px_2()
                .py_0p5()
                .rounded_md()
                .border_1()
                .border_color(color(BORDER))
                .text_xs()
                .text_color(color(if attach { TEXT_SECONDARY } else { TEXT_FAINT }))
                .cursor_pointer()
                .hover(|style| style.bg(color(BG_HOVER)))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.chat.attach = !this.chat.attach;
                    cx.notify();
                }))
                .child(
                    Icon::new(if attach {
                        IconName::Check
                    } else {
                        IconName::Plus
                    })
                    .xsmall(),
                )
                .child(div().min_w_0().truncate().child(self.page_label(id)))
        });
        v_flex()
            .flex_none()
            .p_3()
            .gap_2()
            .child(
                v_flex()
                    .p_2()
                    .gap_2()
                    .rounded_lg()
                    .border_1()
                    .border_color(color(BORDER_STRONG))
                    .bg(color(BG_BASE))
                    .child(
                        Textarea::new(&self.chat.input)
                            .appearance(false)
                            .small()
                            .w_full(),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(h_flex().flex_1().min_w_0().children(page))
                            .child(send),
                    ),
            )
            .children(destination.map(|destination| {
                h_flex()
                    .gap_2()
                    .justify_between()
                    .child(div().flex_1().min_w_0().child(note(format!(
                        "Vai para {destination}. A IA vê os títulos e pode ler qualquer página."
                    ))))
                    .child(self.connections_button("Trocar", cx))
            }))
            .into_any_element()
    }
}

fn render_question(message: &Message) -> AnyElement {
    h_flex()
        .w_full()
        .justify_end()
        .child(
            div()
                .max_w(px(300.))
                .px_3()
                .py_2()
                .rounded_lg()
                .bg(accent_gradient_alpha(0.18))
                .text_sm()
                .child(message.text.clone()),
        )
        .into_any_element()
}

fn number_of(run: &Running, id: PageId) -> Option<usize> {
    run.numbers
        .iter()
        .position(|other| *other == id)
        .map(|index| index + 1)
}

fn find_page(run: &Running, target: &Target) -> Result<PageId, String> {
    let number = match target {
        Target::Number(number) => Some(*number),
        Target::Name(name) => {
            if let Some(id) = run.names.get(name) {
                return Ok(*id);
            }
            name.parse().ok()
        }
    };
    number
        .and_then(|number| run.numbers.get(number.checked_sub(1)?))
        .copied()
        .ok_or_else(|| format!("não existe a página {target:?}"))
}

/// Os blocos `from` a `to` da página, como a IA os viu.
fn seen_blocks(run: &Running, id: PageId, from: usize, to: usize) -> Result<&[Block], String> {
    let seen = run
        .seen
        .get(&id)
        .ok_or("leia a página antes de mexer nos blocos dela")?;
    if from == 0 || from > to || to > seen.len() {
        return Err(format!("a página só tem os blocos de 1 a {}", seen.len()));
    }
    Ok(&seen[from - 1..to])
}

fn clean_icon(icon: Option<String>) -> Option<String> {
    icon.map(|icon| icon.trim().to_string())
        // Um emoji, mesmo composto; não uma palavra.
        .filter(|icon| !icon.is_empty() && icon.chars().count() <= 8 && !icon.is_ascii())
}
