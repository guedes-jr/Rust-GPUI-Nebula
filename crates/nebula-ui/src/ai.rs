//! A IA na interface: as conexões (nas configurações) e o painel de pedidos.
//!
//! Regras do painel: nada é enviado antes de a pessoa clicar, ele diz para onde e
//! o que vai, e nada muda nas páginas antes de ela aceitar. O chat, que age
//! sozinho e deixa desfazer, fica em `chat.rs`.

use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Context as _, Result};
use gpui_kit::{
    AnyElement, ClipboardItem, Context, Entity, IntoElement, ParentElement, SharedString, Styled,
    Subscription, TestSupportExt as _, Window,
    component::{
        Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    div,
    prelude::*,
};
use nebula_ai::{
    Connection, Provider, Request, Task, Via,
    apps::{self, Installed},
    keys,
    organize::{self, Change, PageInfo, Suggestion},
    tasks::{self, STARTERS, Source},
};
use nebula_editor::{AiPlacement, AiTarget};
use nebula_model::{PageId, Placement, markdown::to_markdown};
use nebula_storage::SearchQuery;
use nebula_theme::{color, palette::*};

use crate::{
    dialog::{Dialog, note, problem, text_box},
    settings::{SettingsTab, chip, section},
    workspace::Workspace,
};

/// `app:<nome>` ou `key:<provedor>`.
const CHOICE_SETTING: &str = "ai.connection";
/// A pasta de configuração do Claude Code (vazio: a padrão).
const PROFILE_SETTING: &str = "ai.claude_profile";
/// `ai.key.<provedor>` = `on` quando há uma chave no chaveiro.
const KEY_SETTING: &str = "ai.key.";
/// `ai.model.<app ou key>.<nome>`: o modelo, se não for o padrão.
const MODEL_SETTING: &str = "ai.model.";
/// Quantas páginas vão numa pergunta.
const MAX_SOURCES: usize = 6;

/// A conexão escolhida.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    App(String),
    Key(Provider),
}

impl Choice {
    fn encode(&self) -> String {
        match self {
            Choice::App(name) => format!("app:{name}"),
            Choice::Key(provider) => format!("key:{}", provider.id()),
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text.split_once(':')? {
            ("app", name) => Some(Choice::App(name.into())),
            ("key", id) => Provider::parse(id).map(Choice::Key),
            _ => None,
        }
    }
}

pub(crate) struct AiState {
    pub(crate) apps: Vec<Installed>,
    pub(crate) choice: Option<Choice>,
    profile: Option<PathBuf>,
    /// Provedores com chave guardada.
    keys: Vec<Provider>,
    key_input: Entity<InputState>,
    model_input: Entity<InputState>,
    busy: bool,
    message: Option<Result<SharedString, SharedString>>,
    /// Troca a IA por respostas prontas nos testes.
    #[cfg(test)]
    pub(crate) fake: Option<fn(&Request) -> Result<String>>,
}

impl AiState {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        Self {
            apps: Vec::new(),
            choice: None,
            profile: None,
            keys: Vec::new(),
            key_input: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("Cole a chave de API")
                    .masked(true)
            }),
            model_input: cx
                .new(|cx| InputState::new(window, cx).placeholder("Modelo (vazio: o padrão)")),
            busy: false,
            message: None,
            #[cfg(test)]
            fake: None,
        }
    }

    /// A escolha da pessoa ou, sem uma, o primeiro app instalado.
    fn active(&self) -> Option<Choice> {
        self.choice
            .clone()
            .or_else(|| self.apps.first().map(|app| Choice::App(app.name.into())))
    }

    fn profile_name(&self) -> Option<&str> {
        self.apps
            .iter()
            .find(|app| app.provider == Provider::Claude)?
            .profiles
            .iter()
            .find(|(_, path)| *path == self.profile)
            .map(|(name, _)| name.as_str())
    }

    /// "Claude Code (pessoal)", "Gemini (chave de API)".
    pub(crate) fn destination(&self) -> Option<String> {
        Some(match self.active()? {
            Choice::App(name) if name == "Claude Code" => match self.profile_name() {
                Some(profile) => format!("{name} ({profile})"),
                None => name,
            },
            Choice::App(name) => name,
            Choice::Key(provider) => format!("{} (chave de API)", provider.name()),
        })
    }
}

/// O que o painel está fazendo.
enum Job {
    /// Escrever ou mexer num trecho da página.
    Write {
        page: PageId,
        target: AiTarget,
        /// A última tarefa pedida.
        task: Option<Task>,
    },
    /// Perguntar às páginas; `bool` marca as que vão.
    Ask { sources: Vec<(PageId, bool)> },
    Organize {
        pages: Vec<PageId>,
        suggestions: Vec<(Suggestion, bool)>,
    },
}

enum Status {
    Idle,
    Running,
    Answer(SharedString),
    Failed(SharedString),
}

pub(crate) struct AiPanel {
    job: Job,
    input: Entity<InputState>,
    status: Status,
    /// As páginas enviadas na pergunta respondida, na ordem dos números.
    sent: Vec<PageId>,
    cancel: Arc<AtomicBool>,
    _subscription: Subscription,
}

impl Drop for AiPanel {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl AiPanel {
    pub(crate) fn title(&self) -> SharedString {
        match &self.job {
            Job::Write { target, .. } if target.text.is_empty() => "Escrever com IA",
            Job::Write { .. } => "Pedir à IA",
            Job::Ask { .. } => "Perguntar às páginas",
            Job::Organize { .. } => "Organizar as páginas",
        }
        .into()
    }
}

impl Workspace {
    // Conexões

    pub(crate) fn start_ai(&mut self, cx: &mut Context<Self>) {
        if self.store.path().is_none() {
            return;
        }
        self.ai.choice = self
            .read_flag(CHOICE_SETTING)
            .and_then(|text| Choice::parse(&text));
        self.ai.profile = self
            .read_flag(PROFILE_SETTING)
            .filter(|path| !path.is_empty())
            .map(PathBuf::from);
        self.ai.keys = Provider::ALL
            .into_iter()
            .filter(|provider| {
                self.read_flag(&format!("{KEY_SETTING}{}", provider.id()))
                    .as_deref()
                    == Some("on")
            })
            .collect();
        self.find_ai_apps(cx);
    }

    fn find_ai_apps(&mut self, cx: &mut Context<Self>) {
        self.background(
            cx,
            || Ok(apps::installed()),
            |this, apps, _| this.ai.apps = apps.unwrap_or_default(),
        );
    }

    fn model_setting(choice: &Choice) -> String {
        format!("{MODEL_SETTING}{}", choice.encode())
    }

    fn choose_ai(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        self.write_setting(CHOICE_SETTING, &choice.encode());
        self.ai
            .key_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.ai.choice = Some(choice);
        self.ai.message = None;
        self.show_saved_model(window, cx);
        cx.notify();
    }

    /// Põe no campo o modelo guardado para a conexão atual.
    pub(crate) fn show_saved_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let model = self
            .ai
            .active()
            .and_then(|choice| self.read_flag(&Self::model_setting(&choice)))
            .unwrap_or_default();
        self.ai
            .model_input
            .update(cx, |input, cx| input.set_value(model, window, cx));
    }

    fn choose_profile(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        let text = path
            .as_deref()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.write_setting(PROFILE_SETTING, &text);
        self.ai.profile = path;
        self.ai.message = None;
        cx.notify();
    }

    fn save_model(&mut self, cx: &mut Context<Self>) {
        let Some(choice) = self.ai.active() else {
            return;
        };
        let model = self.ai.model_input.read(cx).value().trim().to_string();
        self.write_setting(&Self::model_setting(&choice), &model);
    }

    /// Confere a chave com o serviço e guarda no chaveiro.
    fn save_ai_key(&mut self, provider: Provider, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.ai.key_input.read(cx).value().trim().to_string();
        if key.is_empty() || self.ai.busy {
            return;
        }
        self.ai
            .key_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.ai.busy = true;
        self.ai.message = None;
        self.background(
            cx,
            move || {
                nebula_ai::api::check_key(provider, &key)?;
                keys::save(provider, &key)
            },
            move |this, result, _| {
                this.ai.busy = false;
                this.ai.message = Some(match result {
                    Ok(()) => {
                        this.write_setting(&format!("{KEY_SETTING}{}", provider.id()), "on");
                        if !this.ai.keys.contains(&provider) {
                            this.ai.keys.push(provider);
                        }
                        Ok("Chave conferida e guardada no chaveiro do sistema".into())
                    }
                    Err(error) => Err(format!("{error:#}").into()),
                });
            },
        );
        cx.notify();
    }

    fn remove_ai_key(&mut self, provider: Provider, cx: &mut Context<Self>) {
        self.background(
            cx,
            move || keys::delete(provider),
            move |this, result, _| match result {
                Ok(()) => {
                    this.write_setting(&format!("{KEY_SETTING}{}", provider.id()), "off");
                    this.ai.keys.retain(|other| *other != provider);
                    this.ai.message = Some(Ok("Chave apagada".into()));
                }
                Err(error) => this.ai.message = Some(Err(format!("{error:#}").into())),
            },
        );
    }

    /// Uma pergunta mínima, sem nada das páginas.
    fn test_ai(&mut self, cx: &mut Context<Self>) {
        if self.ai.busy {
            return;
        }
        self.save_model(cx);
        self.ai.busy = true;
        self.ai.message = None;
        let request = Request {
            system: "Responda só com a palavra pedida.".into(),
            prompt: "Responda: ok".into(),
        };
        self.ask_ai(
            request,
            Arc::new(AtomicBool::new(false)),
            |this, answer, _| {
                this.ai.busy = false;
                this.ai.message = Some(match answer {
                    Ok(_) => Ok("Funcionando".into()),
                    Err(error) => Err(format!("{error:#}").into()),
                });
            },
            cx,
        );
        cx.notify();
    }

    /// Manda `request` para a conexão escolhida.
    pub(crate) fn ask_ai(
        &mut self,
        request: Request,
        cancel: Arc<AtomicBool>,
        done: impl FnOnce(&mut Self, Result<String>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        #[cfg(test)]
        if let Some(fake) = self.ai.fake {
            let answer = fake(&request);
            return done(self, answer, cx);
        }
        let choice = self.ai.active();
        let model = choice
            .as_ref()
            .and_then(|choice| self.read_flag(&Self::model_setting(choice)));
        let apps = self.ai.apps.clone();
        let profile = self.ai.profile.clone();
        self.background(
            cx,
            move || {
                let connection = match choice.context("nenhuma IA conectada")? {
                    Choice::App(name) => {
                        let app = apps
                            .into_iter()
                            .find(|app| app.name == name)
                            .with_context(|| format!("{name} não está instalado"))?;
                        Connection {
                            provider: app.provider,
                            via: Via::App {
                                // O perfil só existe para o Claude Code.
                                profile: profile.filter(|_| !app.profiles.is_empty()),
                                program: app.program,
                            },
                            model,
                        }
                    }
                    Choice::Key(provider) => Connection {
                        provider,
                        via: Via::Key(keys::load(provider)?.context("falta a chave de API")?),
                        model,
                    },
                };
                nebula_ai::ask(&connection, &request, &cancel)
            },
            done,
        );
    }

    // Abrir o painel

    fn open_ai(&mut self, job: Job, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = match &job {
            Job::Write { target, .. } if target.text.is_empty() => "O que você quer escrever?",
            Job::Write { .. } => "Ou peça com as suas palavras…",
            _ => "O que você quer saber?",
        };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let subscription = cx.subscribe_in(&input, window, |this, input, event, _, cx| {
            if !matches!(event, InputEvent::PressEnter { .. }) {
                return;
            }
            let text = input.read(cx).value().trim().to_string();
            match &this.dialog {
                Some(Dialog::Ai(AiPanel {
                    job: Job::Ask { .. },
                    ..
                })) => this.find_sources(&text, cx),
                _ if !text.is_empty() => this.run_ai_task(Task::Custom(text), cx),
                _ => {}
            }
        });
        let wants_input = !matches!(job, Job::Organize { .. });
        let panel = AiPanel {
            job,
            input: input.clone(),
            status: Status::Idle,
            sent: Vec::new(),
            cancel: Arc::new(AtomicBool::new(false)),
            _subscription: subscription,
        };
        self.show_dialog(Dialog::Ai(panel), window, cx);
        if wants_input {
            input.update(cx, |input, cx| input.focus(window, cx));
        }
    }

    pub(crate) fn open_ai_writer(
        &mut self,
        page: PageId,
        target: AiTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let job = Job::Write {
            page,
            target,
            task: None,
        };
        self.open_ai(job, window, cx);
    }

    /// Sobre a página inteira; a resposta vai para o fim dela.
    pub(crate) fn open_ai_page(&mut self, id: PageId, window: &mut Window, cx: &mut Context<Self>) {
        self.open_page(id, window, cx);
        let blocks = self.page_blocks(id, cx);
        let Some(last) = blocks.last().map(|block| block.id) else {
            return;
        };
        if !self.editors.contains_key(&id) {
            return;
        }
        let text = to_markdown(&blocks).trim().to_string();
        self.open_ai_writer(id, AiTarget::about(last, text), window, cx);
    }

    pub(crate) fn open_ai_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let job = Job::Ask {
            sources: Vec::new(),
        };
        self.open_ai(job, window, cx);
    }

    pub(crate) fn open_ai_organizer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pages: Vec<PageId> = self
            .tree
            .all()
            .iter()
            .map(|page| page.id)
            .filter(|id| !self.tree.is_hidden(*id))
            .take(organize::MAX_PAGES)
            .collect();
        let job = Job::Organize {
            pages,
            suggestions: Vec::new(),
        };
        self.open_ai(job, window, cx);
    }

    // Pedidos

    fn ai_panel(&mut self) -> Option<&mut AiPanel> {
        match &mut self.dialog {
            Some(Dialog::Ai(panel)) => Some(panel),
            _ => None,
        }
    }

    /// Manda o pedido do painel; `done` recebe a resposta se ele ainda está
    /// aberto e não foi cancelado.
    fn run_panel_request(
        &mut self,
        request: Request,
        done: impl FnOnce(&mut Self, String, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let cancel = Arc::new(AtomicBool::new(false));
        let Some(panel) = self.ai_panel() else {
            return;
        };
        panel.cancel.store(true, Ordering::Relaxed);
        panel.cancel = cancel.clone();
        panel.status = Status::Running;
        self.ask_ai(
            request,
            cancel.clone(),
            move |this, answer, cx| {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                match answer {
                    Ok(answer) => done(this, answer, cx),
                    Err(error) => {
                        if let Some(panel) = this.ai_panel() {
                            panel.status = Status::Failed(format!("{error:#}").into());
                        }
                    }
                }
                cx.notify();
            },
            cx,
        );
        cx.notify();
    }

    fn cancel_ai(&mut self, cx: &mut Context<Self>) {
        if let Some(panel) = self.ai_panel() {
            panel.cancel.store(true, Ordering::Relaxed);
            panel.status = Status::Idle;
        }
        cx.notify();
    }

    pub(crate) fn run_ai_task(&mut self, new_task: Task, cx: &mut Context<Self>) {
        let Some(AiPanel {
            job: Job::Write { page, target, task },
            ..
        }) = self.ai_panel()
        else {
            return;
        };
        *task = Some(new_task.clone());
        let (page, text) = (*page, target.text.clone());
        let title = self
            .tree
            .get(page)
            .map(|page| page.title.clone())
            .unwrap_or_default();
        self.run_panel_request(
            new_task.request(&text, &title),
            |this, answer, _| {
                if let Some(panel) = this.ai_panel() {
                    let answer = tasks::unwrap_markdown(&answer).to_string();
                    panel.status = Status::Answer(answer.into());
                }
            },
            cx,
        );
    }

    /// Põe a resposta na página. A versão de antes vai para o histórico.
    pub(crate) fn accept_ai(
        &mut self,
        placement: AiPlacement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(AiPanel {
            job: Job::Write { page, target, .. },
            status: Status::Answer(answer),
            ..
        }) = self.ai_panel()
        else {
            return;
        };
        let (page, target, answer) = (*page, target.clone(), answer.clone());
        self.keep_version(page, "Antes da IA", cx);
        let Some(editor) = self.editors.get(&page).map(|open| open.editor.clone()) else {
            return;
        };
        let applied = editor.update(cx, |editor, cx| {
            editor.apply_ai(&target, &answer, placement, window, cx)
        });
        if applied {
            self.close_dialog(window, cx);
        } else {
            // A resposta continua na tela para copiar.
            self.notify_user("O trecho mudou: insira abaixo ou copie a resposta", cx);
        }
        cx.notify();
    }

    /// As páginas que casam com mais palavras de `question`.
    pub(crate) fn rank_pages(&self, question: &str) -> Vec<PageId> {
        let mut scores: Vec<(PageId, usize)> = Vec::new();
        let words = question
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| word.chars().count() > 2);
        for word in words {
            let hits = self
                .store_search(&SearchQuery::parse(word), 20, &[])
                .unwrap_or_default();
            for hit in hits {
                match scores.iter_mut().find(|(id, _)| *id == hit.page) {
                    Some((_, score)) => *score += 1,
                    None => scores.push((hit.page, 1)),
                }
            }
        }
        // A ordenação é estável: no empate, vale a ordem da busca.
        scores.sort_by_key(|(_, score)| std::cmp::Reverse(*score));
        scores.into_iter().map(|(id, _)| id).collect()
    }

    /// As páginas que parecem ter a resposta.
    pub(crate) fn find_sources(&mut self, question: &str, cx: &mut Context<Self>) {
        let pages = self.rank_pages(question);
        if let Some(panel) = self.ai_panel()
            && let Job::Ask { sources } = &mut panel.job
        {
            *sources = pages
                .into_iter()
                .take(MAX_SOURCES)
                .map(|id| (id, true))
                .collect();
            panel.status = if sources.is_empty() {
                Status::Failed("Nenhuma página fala disso".into())
            } else {
                Status::Idle
            };
        }
        cx.notify();
    }

    pub(crate) fn send_question(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = self.ai_panel() else {
            return;
        };
        let Job::Ask { sources } = &panel.job else {
            return;
        };
        let pages: Vec<PageId> = sources
            .iter()
            .filter(|(_, wanted)| *wanted)
            .map(|(id, _)| *id)
            .collect();
        panel.sent = pages.clone();
        let question = panel.input.read(cx).value().to_string();
        let texts: Vec<Source> = pages
            .iter()
            .filter_map(|id| {
                Some(Source {
                    title: self.tree.get(*id)?.display_title().to_string(),
                    text: to_markdown(&self.page_blocks(*id, cx)),
                })
            })
            .collect();
        self.run_panel_request(
            tasks::question(&question, &texts),
            |this, answer, _| {
                if let Some(panel) = this.ai_panel() {
                    panel.status = Status::Answer(answer.into());
                }
            },
            cx,
        );
    }

    pub(crate) fn analyze_pages(&mut self, cx: &mut Context<Self>) {
        let Some(AiPanel {
            job: Job::Organize { pages, .. },
            ..
        }) = self.ai_panel()
        else {
            return;
        };
        let pages = pages.clone();
        let infos: Vec<PageInfo> = pages
            .iter()
            .filter_map(|id| {
                let page = self.tree.get(*id)?;
                let text: Vec<String> = self
                    .page_blocks(*id, cx)
                    .into_iter()
                    .map(|block| block.text)
                    .collect();
                Some(PageInfo {
                    title: page.title.clone(),
                    parent: page
                        .parent
                        .and_then(|parent| pages.iter().position(|id| *id == parent)),
                    excerpt: text
                        .join(" ")
                        .chars()
                        .take(organize::EXCERPT_LIMIT)
                        .collect(),
                })
            })
            .collect();
        self.run_panel_request(
            organize::request(&infos),
            move |this, answer, _| {
                let Some(panel) = this.ai_panel() else {
                    return;
                };
                match organize::parse(&answer, &infos) {
                    Ok(found) => {
                        panel.status = if found.is_empty() {
                            Status::Answer("Nada a mudar: as páginas já estão organizadas.".into())
                        } else {
                            Status::Idle
                        };
                        if let Job::Organize { suggestions, .. } = &mut panel.job {
                            *suggestions = found
                                .into_iter()
                                .map(|suggestion| {
                                    // Páginas repetidas são só um aviso.
                                    let applies =
                                        !matches!(suggestion.change, Change::Duplicate { .. });
                                    (suggestion, applies)
                                })
                                .collect();
                        }
                    }
                    Err(error) => panel.status = Status::Failed(format!("{error:#}").into()),
                }
            },
            cx,
        );
    }

    pub(crate) fn apply_suggestions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(AiPanel {
            job: Job::Organize { pages, suggestions },
            ..
        }) = self.ai_panel()
        else {
            return;
        };
        let pages = pages.clone();
        let chosen: Vec<Change> = suggestions
            .iter()
            .filter(|(_, wanted)| *wanted)
            .map(|(suggestion, _)| suggestion.change.clone())
            .collect();
        let mut applied = 0;
        for change in chosen {
            let done = match change {
                Change::Rename { page, title } => self.tree.rename(pages[page], title).is_ok(),
                Change::Move { page, parent } => self
                    .tree
                    .move_page(
                        pages[page],
                        Placement::Inside(parent.map(|parent| pages[parent])),
                    )
                    .is_ok(),
                Change::Link { page, target } => {
                    self.link_pages(pages[page], pages[target], window, cx)
                }
                Change::Duplicate { .. } => false,
            };
            applied += usize::from(done);
        }
        self.close_dialog(window, cx);
        self.show_active(window, cx);
        self.notify_user(
            match applied {
                1 => "1 mudança aplicada".to_string(),
                n => format!("{n} mudanças aplicadas"),
            },
            cx,
        );
    }

    fn link_pages(
        &mut self,
        from: PageId,
        to: PageId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(label) = self
            .tree
            .get(to)
            .map(|page| page.display_title().to_string())
        else {
            return false;
        };
        self.ensure_editor(from, window, cx);
        self.keep_version(from, "Antes da IA", cx);
        let Some(editor) = self.editors.get(&from).map(|open| open.editor.clone()) else {
            return false;
        };
        editor.update(cx, |editor, cx| {
            editor.append_page_link("Veja também: ", to, &label, window, cx)
        });
        true
    }

    // Desenho

    pub(crate) fn render_ai(&self, panel: &AiPanel, cx: &mut Context<Self>) -> AnyElement {
        let Some(destination) = self.ai.destination() else {
            return v_flex()
                .gap_3()
                .items_start()
                .child(note(
                    "Conecte uma IA primeiro: o Claude Code, o Codex ou o Gemini que você já usa, \
                     ou uma chave de API.",
                ))
                .child(self.connections_button("Conectar", cx))
                .into_any_element();
        };
        let running = matches!(panel.status, Status::Running);
        let answered = matches!(panel.status, Status::Answer(_));
        let (what, body) = match &panel.job {
            Job::Write { target, task, .. } => {
                let what = match (target.text.is_empty(), target.can_replace()) {
                    (true, _) => "o seu pedido e o título da página",
                    (_, true) => "o trecho selecionado e o título da página",
                    _ => "o texto desta página",
                };
                (
                    what.to_string(),
                    self.render_writer(panel, target, task.as_ref(), cx),
                )
            }
            Job::Ask { sources } => (
                "a pergunta e o texto das páginas marcadas".to_string(),
                self.render_question(panel, sources, cx),
            ),
            Job::Organize { pages, suggestions } => (
                format!("os títulos e o começo do texto de {} páginas", pages.len()),
                self.render_organizer(panel, pages, suggestions, cx),
            ),
        };
        v_flex()
            .gap_3()
            .min_h_0()
            .child(
                h_flex()
                    .justify_between()
                    .child(note(format!("Vai para {destination}: {what}")))
                    .child(self.connections_button("Trocar", cx)),
            )
            .child(body)
            .when(running, |this| {
                this.child(
                    h_flex()
                        .gap_3()
                        .child(note("Pensando… pode levar um minuto"))
                        .child(
                            Button::new("ai-cancel")
                                .ghost()
                                .xsmall()
                                .label("Cancelar")
                                .on_click(cx.listener(|this, _, _, cx| this.cancel_ai(cx))),
                        ),
                )
            })
            .when_some(
                match &panel.status {
                    Status::Failed(error) => Some(error.clone()),
                    _ => None,
                },
                |this, error| this.child(problem(error)),
            )
            .when(answered, |this| {
                this.child(note("A IA pode errar: confira antes de usar"))
            })
            .into_any_element()
    }

    pub(crate) fn connections_button(
        &self,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        Button::new("ai-connections")
            .ghost()
            .xsmall()
            .label(label)
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_dialog(window, cx);
                this.open_settings_tab(SettingsTab::Connections, window, cx)
            }))
            .into_any_element()
    }

    fn render_writer(
        &self,
        panel: &AiPanel,
        target: &AiTarget,
        task: Option<&Task>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let column = v_flex().gap_3();
        if let Status::Answer(answer) = &panel.status {
            let copy = answer.clone();
            let again = task.cloned();
            let place = |id: &'static str, label: &'static str, placement: AiPlacement| {
                Button::new(id).small().label(label).on_click(
                    cx.listener(move |this, _, window, cx| this.accept_ai(placement, window, cx)),
                )
            };
            let replace_first = target.can_replace() && task.is_some_and(Task::replaces);
            let replace = target
                .can_replace()
                .then(|| place("ai-replace", "Substituir", AiPlacement::Replace))
                .map(|button| {
                    if replace_first {
                        button.primary()
                    } else {
                        button
                    }
                });
            let below = place("ai-below", "Inserir abaixo", AiPlacement::Below);
            let below = if replace_first {
                below
            } else {
                below.primary()
            };
            return column
                .child(text_box("ai-answer", answer.clone(), 340.))
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .children(replace)
                        .child(below)
                        .child(Button::new("ai-copy").small().label("Copiar").on_click(
                            cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copy.to_string()));
                                this.notify_user("Resposta copiada", cx);
                            }),
                        ))
                        .children(again.map(|task| {
                            Button::new("ai-again")
                                .ghost()
                                .small()
                                .label("Tentar de novo")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.run_ai_task(task.clone(), cx)
                                }))
                        }))
                        .child(
                            Button::new("ai-discard")
                                .ghost()
                                .small()
                                .label("Descartar")
                                .on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.close_dialog(window, cx)
                                    }),
                                ),
                        ),
                )
                .into_any_element();
        }
        if matches!(panel.status, Status::Running) {
            return column.into_any_element();
        }
        let options: Vec<AnyElement> = if target.text.is_empty() {
            STARTERS
                .iter()
                .map(|starter| {
                    chip(
                        SharedString::from(format!("ai-starter-{}", starter.label)),
                        starter.label.into(),
                        false,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        if let Some(panel) = this.ai_panel() {
                            panel.input.clone().update(cx, |input, cx| {
                                input.set_value(starter.prompt, window, cx);
                                let end = starter.prompt.len();
                                input.focus(window, cx);
                                input.set_selections(vec![(end..end, false)], cx);
                            });
                        }
                    }))
                    .into_any_element()
                })
                .collect()
        } else {
            let tasks = if target.code {
                vec![Task::Explain]
            } else {
                Task::for_selection()
            };
            tasks
                .into_iter()
                .enumerate()
                .map(|(index, task)| {
                    let label = SharedString::from(task.label().to_string());
                    chip(SharedString::from(format!("ai-task-{index}")), label, false)
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.run_ai_task(task.clone(), cx)),
                        )
                        .into_any_element()
                })
                .collect()
        };
        column
            .when(!target.text.is_empty(), |this| {
                this.child(text_box("ai-source", target.text.clone(), 120.))
            })
            .child(h_flex().flex_wrap().gap_2().children(options))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&panel.input).id("ai-prompt").small()),
                    )
                    .child(
                        Button::new("ai-send")
                            .primary()
                            .small()
                            .label("Pedir")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let Some(panel) = this.ai_panel() else {
                                    return;
                                };
                                let text = panel.input.read(cx).value().trim().to_string();
                                if !text.is_empty() {
                                    this.run_ai_task(Task::Custom(text), cx);
                                }
                            })),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn page_label(&self, id: PageId) -> String {
        self.tree
            .get(id)
            .map_or("Página excluída".into(), |page| match &page.icon {
                Some(icon) => format!("{icon} {}", page.display_title()),
                None => page.display_title().to_string(),
            })
    }

    fn render_question(
        &self,
        panel: &AiPanel,
        sources: &[(PageId, bool)],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let running = matches!(panel.status, Status::Running);
        let count = sources.iter().filter(|(_, wanted)| *wanted).count();
        let column = v_flex().gap_3().child(
            h_flex()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .child(Input::new(&panel.input).id("ai-prompt").small()),
                )
                .child(
                    Button::new("ai-find")
                        .small()
                        .label("Buscar páginas")
                        .on_click(cx.listener(|this, _, _, cx| {
                            let Some(panel) = this.ai_panel() else {
                                return;
                            };
                            let text = panel.input.read(cx).value().to_string();
                            this.find_sources(&text, cx);
                        })),
                ),
        );
        if let Status::Answer(answer) = &panel.status {
            let mut pages = tasks::cited(answer, panel.sent.len());
            if pages.is_empty() {
                pages = (0..panel.sent.len()).collect();
            }
            let links: Vec<AnyElement> = pages
                .into_iter()
                .map(|index| {
                    let id = panel.sent[index];
                    chip(
                        SharedString::from(format!("ai-cited-{index}")),
                        format!("[{}] {}", index + 1, self.page_label(id)).into(),
                        false,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.close_dialog(window, cx);
                        this.open_page(id, window, cx);
                    }))
                    .into_any_element()
                })
                .collect();
            return column
                .child(text_box("ai-answer", answer.clone(), 320.))
                .child(h_flex().flex_wrap().gap_2().children(links))
                .into_any_element();
        }
        let rows: Vec<AnyElement> = sources
            .iter()
            .enumerate()
            .map(|(index, (id, wanted))| {
                check_row(("ai-source", index), *wanted, self.page_label(*id), None)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(panel) = this.ai_panel()
                            && let Job::Ask { sources } = &mut panel.job
                        {
                            sources[index].1 = !sources[index].1;
                        }
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        column
            .children(rows)
            .when(count > 0 && !running, |this| {
                this.child(
                    h_flex().child(
                        Button::new("ai-ask")
                            .primary()
                            .small()
                            .label(match count {
                                1 => "Perguntar com 1 página".to_string(),
                                n => format!("Perguntar com {n} páginas"),
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.send_question(cx))),
                    ),
                )
            })
            .into_any_element()
    }

    fn render_organizer(
        &self,
        panel: &AiPanel,
        pages: &[PageId],
        suggestions: &[(Suggestion, bool)],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let column = v_flex().gap_3();
        if let Status::Answer(answer) = &panel.status {
            return column.child(note(answer.clone())).into_any_element();
        }
        if matches!(panel.status, Status::Running) {
            return column.into_any_element();
        }
        if suggestions.is_empty() {
            return column
                .items_start()
                .child(note(
                    "Sugere títulos, lugares e links, e aponta páginas repetidas. Você escolhe o \
                     que aplicar.",
                ))
                .child(
                    Button::new("ai-analyze")
                        .primary()
                        .small()
                        .label("Analisar as páginas")
                        .on_click(cx.listener(|this, _, _, cx| this.analyze_pages(cx))),
                )
                .into_any_element();
        }
        let label = |index: usize| self.page_label(pages[index]);
        let rows: Vec<AnyElement> = suggestions
            .iter()
            .enumerate()
            .map(|(index, (suggestion, wanted))| {
                let text = match &suggestion.change {
                    Change::Rename { page, title } => {
                        format!("Renomear {} → {title}", label(*page))
                    }
                    Change::Move {
                        page,
                        parent: Some(parent),
                    } => format!("Mover {} para dentro de {}", label(*page), label(*parent)),
                    Change::Move { page, parent: None } => {
                        format!("Mover {} para a raiz", label(*page))
                    }
                    Change::Link { page, target } => {
                        format!("Ligar {} a {}", label(*page), label(*target))
                    }
                    Change::Duplicate { page, target } => {
                        format!("Parecem repetidas: {} e {}", label(*page), label(*target))
                    }
                };
                // Nas repetidas, clicar abre a página para comparar.
                let open = match &suggestion.change {
                    Change::Duplicate { page, .. } => Some(pages[*page]),
                    _ => None,
                };
                check_row(
                    ("ai-suggestion", index),
                    *wanted,
                    text,
                    Some(suggestion.reason.clone()),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(id) = open {
                        this.close_dialog(window, cx);
                        this.open_page(id, window, cx);
                        return;
                    }
                    if let Some(panel) = this.ai_panel()
                        && let Job::Organize { suggestions, .. } = &mut panel.job
                    {
                        suggestions[index].1 = !suggestions[index].1;
                    }
                    cx.notify();
                }))
                .into_any_element()
            })
            .collect();
        column
            .child(
                div()
                    .id("ai-suggestions")
                    .max_h(gpui_kit::px(400.))
                    .overflow_y_scroll()
                    .children(rows),
            )
            .child(
                h_flex().child(
                    Button::new("ai-apply")
                        .primary()
                        .small()
                        .label("Aplicar as marcadas")
                        .on_click(
                            cx.listener(|this, _, window, cx| this.apply_suggestions(window, cx)),
                        ),
                ),
            )
            .into_any_element()
    }

    pub(crate) fn render_ai_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let active = self.ai.active();
        let providers: Vec<AnyElement> = Provider::ALL
            .into_iter()
            .map(|provider| {
                let apps: Vec<&Installed> = self
                    .ai
                    .apps
                    .iter()
                    .filter(|app| app.provider == provider)
                    .collect();
                let has_key = self.ai.keys.contains(&provider);
                let hint = match (apps.first(), has_key) {
                    (Some(_), _) => "Instalado neste computador, com o login que você já fez nele",
                    (None, true) => "Chave de API guardada",
                    (None, false) => "Nenhum app encontrado; dá para usar uma chave de API",
                };
                let mut options: Vec<AnyElement> = apps
                    .iter()
                    .map(|app| {
                        let choice = Choice::App(app.name.into());
                        chip(
                            SharedString::from(format!("ai-app-{}", app.name)),
                            app.name.into(),
                            active.as_ref() == Some(&choice),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.choose_ai(choice.clone(), window, cx)
                        }))
                        .into_any_element()
                    })
                    .collect();
                let choice = Choice::Key(provider);
                options.push(
                    chip(
                        SharedString::from(format!("ai-key-{}", provider.id())),
                        "Chave de API".into(),
                        active.as_ref() == Some(&choice),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.choose_ai(choice.clone(), window, cx)
                    }))
                    .into_any_element(),
                );
                section(provider.name(), hint, options)
                    .children(self.render_connection_details(provider, active.as_ref(), cx))
                    .into_any_element()
            })
            .collect();
        v_flex()
            .gap_5()
            .child(section(
                "Inteligência artificial",
                "Escolha uma. O Nebula só envia texto quando você pede, e diz para onde vai.",
                Vec::new(),
            ))
            .children(providers)
            .into_any_element()
    }

    /// Os detalhes da conexão escolhida, embaixo do provedor dela.
    fn render_connection_details(
        &self,
        provider: Provider,
        active: Option<&Choice>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let mut column = v_flex().gap_3().pt_1();
        match active? {
            Choice::App(name) => {
                let app = self
                    .ai
                    .apps
                    .iter()
                    .find(|app| app.name == name && app.provider == provider)?;
                if !app.profiles.is_empty() {
                    let profiles = app
                        .profiles
                        .iter()
                        .enumerate()
                        .map(|(index, (name, path))| {
                            let path = path.clone();
                            chip(
                                SharedString::from(format!("ai-profile-{index}")),
                                name.clone().into(),
                                self.ai.profile == path,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| this.choose_profile(path.clone(), cx),
                            ))
                        });
                    column = column
                        .child(note("Conta do Claude Code"))
                        .child(h_flex().flex_wrap().gap_2().children(profiles));
                }
            }
            Choice::Key(chosen) if *chosen == provider => {
                if !self.ai.keys.contains(&provider) {
                    return Some(
                        column
                            .child(Input::new(&self.ai.key_input).id("ai-key-input").small())
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        Button::new("ai-save-key")
                                            .primary()
                                            .small()
                                            .label(if self.ai.busy {
                                                "Conferindo…"
                                            } else {
                                                "Conectar"
                                            })
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.save_ai_key(provider, window, cx)
                                            })),
                                    )
                                    .child(
                                        Button::new("ai-get-key")
                                            .ghost()
                                            .small()
                                            .label("Criar uma chave")
                                            .on_click(move |_, _, cx| {
                                                cx.open_url(provider.keys_page())
                                            }),
                                    ),
                            )
                            .child(note("O uso da API é cobrado à parte pelo serviço"))
                            .children(self.render_ai_message())
                            .into_any_element(),
                    );
                }
            }
            _ => return None,
        }
        let is_key = matches!(active, Some(Choice::Key(_)));
        Some(
            column
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .w(gpui_kit::px(240.))
                                .child(Input::new(&self.ai.model_input).id("ai-model").small()),
                        )
                        .child(
                            Button::new("ai-test")
                                .small()
                                .label(if self.ai.busy {
                                    "Testando…"
                                } else {
                                    "Salvar e testar"
                                })
                                .on_click(cx.listener(|this, _, _, cx| this.test_ai(cx))),
                        )
                        .when(is_key, |this| {
                            this.child(
                                Button::new("ai-remove-key")
                                    .ghost()
                                    .small()
                                    .label("Apagar a chave")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.remove_ai_key(provider, cx)
                                    })),
                            )
                        }),
                )
                .children(self.render_ai_message())
                .into_any_element(),
        )
    }

    fn render_ai_message(&self) -> Option<AnyElement> {
        self.ai.message.clone().map(|message| match message {
            Ok(text) => note(text),
            Err(text) => problem(text),
        })
    }
}

/// Uma linha com caixa de marcar.
fn check_row(
    id: (&'static str, usize),
    checked: bool,
    text: String,
    detail: Option<String>,
) -> impl gpui_kit::StatefulInteractiveElement + IntoElement {
    h_flex()
        .id(id)
        .test_support()
        .items_start()
        .gap_2()
        .px_2()
        .py_1()
        .rounded_md()
        .cursor_pointer()
        .hover(|style| style.bg(color(BG_HOVER)))
        .child(
            div()
                .text_sm()
                .text_color(color(if checked { ACCENT_VIOLET } else { TEXT_FAINT }))
                .child(if checked { "☑" } else { "☐" }),
        )
        .child(
            v_flex()
                .min_w_0()
                .child(div().text_sm().child(text))
                .children(detail.filter(|text| !text.is_empty()).map(note)),
        )
}
