//! Configurações: largura da página, tamanho e fonte do texto (guardadas no
//! workspace, em `settings`, e aplicadas a todos os editores), armazenamento,
//! backup e a lista de atalhos.

use gpui_kit::{
    AnyElement, Context, FontWeight, IntoElement, ParentElement, SharedString, Styled,
    TestSupportExt as _, Window,
    component::{h_flex, v_flex},
    div,
    prelude::*,
    px,
};
use nebula_theme::{accent_gradient, accent_gradient_alpha, color, palette::*};

use crate::workspace::{Route, Workspace};

/// Chave, em `settings`, das configurações.
pub(crate) const SETTINGS_KEY: &str = "preferences";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PageWidth {
    Normal,
    Wide,
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TextFont {
    Inter,
    System,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Settings {
    pub(crate) width: PageWidth,
    /// Tamanho do texto corrido, em px (os títulos acompanham).
    pub(crate) text_size: u8,
    pub(crate) font: TextFont,
}

pub(crate) const TEXT_SIZES: [u8; 6] = [13, 14, 15, 16, 17, 18];

impl Default for Settings {
    fn default() -> Self {
        Self {
            width: PageWidth::Normal,
            text_size: 15,
            font: TextFont::Inter,
        }
    }
}

impl Settings {
    pub(crate) fn page_width(&self) -> f32 {
        match self.width {
            PageWidth::Normal => nebula_editor::DEFAULT_COLUMN_WIDTH,
            PageWidth::Wide => 1200.,
            PageWidth::Full => 10_000.,
        }
    }

    pub(crate) fn font_family(&self) -> &'static str {
        match self.font {
            TextFont::Inter => nebula_theme::UI_FONT,
            TextFont::System => ".SystemUIFont",
        }
    }

    /// `chave=valor` por linha; chaves desconhecidas são ignoradas.
    pub(crate) fn encode(&self) -> String {
        let width = match self.width {
            PageWidth::Normal => "normal",
            PageWidth::Wide => "wide",
            PageWidth::Full => "full",
        };
        let font = match self.font {
            TextFont::Inter => "inter",
            TextFont::System => "system",
        };
        format!("width={width}\ntext_size={}\nfont={font}", self.text_size)
    }

    pub(crate) fn decode(text: &str) -> Self {
        let mut settings = Settings::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match (key.trim(), value.trim()) {
                ("width", "normal") => settings.width = PageWidth::Normal,
                ("width", "wide") => settings.width = PageWidth::Wide,
                ("width", "full") => settings.width = PageWidth::Full,
                ("font", "inter") => settings.font = TextFont::Inter,
                ("font", "system") => settings.font = TextFont::System,
                ("text_size", size) => {
                    if let Ok(size) = size.parse::<u8>()
                        && TEXT_SIZES.contains(&size)
                    {
                        settings.text_size = size;
                    }
                }
                _ => {}
            }
        }
        settings
    }
}

/// As partes da tela de configurações.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SettingsTab {
    #[default]
    Appearance,
    Connections,
    Backup,
    Updates,
    Shortcuts,
}

impl SettingsTab {
    const ALL: [(SettingsTab, &'static str); 5] = [
        (SettingsTab::Appearance, "Aparência"),
        (SettingsTab::Connections, "Conexões"),
        (SettingsTab::Backup, "Backup"),
        (SettingsTab::Updates, "Atualizações"),
        (SettingsTab::Shortcuts, "Atalhos"),
    ];
}

/// Os atalhos, para a tela de configurações.
fn shortcuts() -> Vec<(&'static str, &'static str)> {
    let mac = cfg!(target_os = "macos");
    let pick = |mac_keys: &'static str, other: &'static str| if mac { mac_keys } else { other };
    vec![
        ("Buscar páginas, conteúdo e comandos", pick("⌘K", "Ctrl+K")),
        ("Nova página", pick("⌘N", "Ctrl+N")),
        ("Nova aba / fechar aba", pick("⌘T / ⌘W", "Ctrl+T / Ctrl+W")),
        ("Voltar / avançar", pick("⌘[ / ⌘]", "Alt+← / Alt+→")),
        ("Mostrar/ocultar sidebar", pick("⌘\\", "Ctrl+\\")),
        ("Chat com a IA", pick("⌘J", "Ctrl+J")),
        (
            "Negrito / itálico / código",
            pick("⌘B / ⌘I / ⌘E", "Ctrl+B / Ctrl+I / Ctrl+E"),
        ),
        ("Link no texto selecionado", pick("⌘K", "Ctrl+K")),
        ("Escolher o tipo de bloco", "/"),
        ("Link para outra página", "[["),
        ("Selecionar o bloco", "Esc"),
        ("Sair de um bloco de código", pick("⌘Enter", "Ctrl+Enter")),
        ("Configurações", pick("⌘,", "Ctrl+,")),
    ]
}

/// Uma opção clicável (marcada quando `active`).
pub(crate) fn chip(
    id: SharedString,
    label: SharedString,
    active: bool,
) -> impl gpui_kit::StatefulInteractiveElement + IntoElement {
    div()
        .id(id)
        .test_support()
        .px_3()
        .py_1p5()
        .rounded_md()
        .text_sm()
        .cursor_pointer()
        .border_1()
        .map(|this| {
            if active {
                this.border_color(color(ACCENT_VIOLET))
                    .bg(accent_gradient_alpha(0.18))
                    .text_color(color(TEXT_PRIMARY))
            } else {
                this.border_color(color(BORDER))
                    .text_color(color(TEXT_SECONDARY))
                    .hover(|style| style.bg(color(BG_HOVER)))
            }
        })
        .child(label)
}

/// Uma seção da tela: título, explicação e as opções.
pub(crate) fn section(
    title: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    options: Vec<AnyElement>,
) -> gpui_kit::Div {
    v_flex()
        .gap_2()
        .child(
            v_flex()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color(TEXT_PRIMARY))
                        .child(title.into()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(color(TEXT_MUTED))
                        .child(hint.into()),
                ),
        )
        .child(h_flex().flex_wrap().gap_2().children(options))
}

impl Workspace {
    pub(crate) fn set_settings(&mut self, settings: Settings, cx: &mut Context<Self>) {
        if self.settings == settings {
            return;
        }
        self.settings = settings;
        self.store
            .set_setting(SETTINGS_KEY, &settings.encode())
            .ok();
        self.apply_settings(cx);
        cx.notify();
    }

    /// Mostra uma parte das configurações.
    pub(crate) fn open_settings_tab(
        &mut self,
        tab: SettingsTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings_tab = tab;
        if tab == SettingsTab::Backup {
            self.refresh_backups();
        }
        if tab == SettingsTab::Connections {
            self.show_saved_model(window, cx);
        }
        if self.route() != Some(Route::Settings) {
            self.navigate(Route::Settings, window, cx);
        }
        cx.notify();
    }

    /// Passa as configurações aos editores abertos.
    pub(crate) fn apply_settings(&mut self, cx: &mut Context<Self>) {
        let settings = self.settings;
        for open in self.editors.values() {
            open.editor.update(cx, |editor, cx| {
                editor.set_column_width(settings.page_width(), cx);
                editor.set_text_size(settings.text_size as f32, cx);
                editor.set_font_family(settings.font_family(), cx);
            });
        }
    }

    pub(crate) fn render_settings(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = self.settings;
        let widths: Vec<AnyElement> = [
            (PageWidth::Normal, "Normal"),
            (PageWidth::Wide, "Larga"),
            (PageWidth::Full, "Toda a janela"),
        ]
        .into_iter()
        .map(|(width, label)| {
            chip(
                SharedString::from(format!("width-{label}")),
                label.into(),
                settings.width == width,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.set_settings(
                    Settings {
                        width,
                        ..this.settings
                    },
                    cx,
                )
            }))
            .into_any_element()
        })
        .collect();
        let sizes: Vec<AnyElement> = TEXT_SIZES
            .into_iter()
            .map(|size| {
                chip(
                    SharedString::from(format!("size-{size}")),
                    format!("{size}px").into(),
                    settings.text_size == size,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_settings(
                        Settings {
                            text_size: size,
                            ..this.settings
                        },
                        cx,
                    )
                }))
                .into_any_element()
            })
            .collect();
        let fonts: Vec<AnyElement> = [
            (TextFont::Inter, "Inter"),
            (TextFont::System, "Fonte do sistema"),
        ]
        .into_iter()
        .map(|(font, label)| {
            chip(
                SharedString::from(format!("font-{label}")),
                label.into(),
                settings.font == font,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.set_settings(
                    Settings {
                        font,
                        ..this.settings
                    },
                    cx,
                )
            }))
            .into_any_element()
        })
        .collect();
        let shortcut_rows: Vec<AnyElement> = shortcuts()
            .into_iter()
            .map(|(action, keys)| {
                h_flex()
                    .justify_between()
                    .py_1()
                    .text_sm()
                    .border_b_1()
                    .border_color(color(BORDER_SUBTLE))
                    .child(div().text_color(color(TEXT_SECONDARY)).child(action))
                    .child(crate::palette_view::kbd(keys))
                    .into_any_element()
            })
            .collect();

        let page = v_flex().gap_8();
        let content = match self.settings_tab {
            SettingsTab::Appearance => page
                .child(section(
                    "Largura da página",
                    "Quanto da janela o texto ocupa",
                    widths,
                ))
                .child(section(
                    "Tamanho do texto",
                    "Os títulos e o código acompanham",
                    sizes,
                ))
                .child(section("Fonte do texto", "Usada nas páginas", fonts)),
            SettingsTab::Connections => page
                .child(self.render_google_card(cx))
                .child(div().h(px(1.)).bg(color(BORDER_SUBTLE)))
                .child(self.render_ai_settings(cx)),
            SettingsTab::Backup => page.child(self.render_backup_section(cx)).child(section(
                "Armazenamento",
                "Apaga imagens e anexos que nenhuma página usa (as da lixeira contam como em uso)",
                vec![
                    chip(
                        "clean-assets".into(),
                        "Limpar arquivos não usados".into(),
                        false,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.clean_unused_assets(cx)))
                    .into_any_element(),
                ],
            )),
            SettingsTab::Updates => page.child(self.render_update_section(cx)),
            SettingsTab::Shortcuts => page.child(v_flex().children(shortcut_rows)),
        };

        div()
            .id("settings-scroll")
            .flex_1()
            .h_full()
            .min_w_0()
            .overflow_y_scroll()
            .child(
                v_flex()
                    .mx_auto()
                    .w_full()
                    .max_w(px(760.))
                    .px_12()
                    .pt_16()
                    .pb_24()
                    .gap_8()
                    .child(
                        v_flex()
                            .gap_3()
                            .child(
                                div()
                                    .text_size(px(36.))
                                    .line_height(px(44.))
                                    .font_weight(FontWeight::BOLD)
                                    .child("Configurações"),
                            )
                            .child(
                                div()
                                    .w(px(56.))
                                    .h(px(3.))
                                    .rounded_full()
                                    .bg(accent_gradient()),
                            ),
                    )
                    .child(
                        h_flex().flex_wrap().gap_2().children(
                            SettingsTab::ALL.into_iter().enumerate().map(
                                |(index, (tab, label))| {
                                    chip(
                                        SharedString::from(format!("settings-tab-{index}")),
                                        label.into(),
                                        self.settings_tab == tab,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.open_settings_tab(tab, window, cx)
                                        },
                                    ))
                                },
                            ),
                        ),
                    )
                    .child(content),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_ignore_junk() {
        let settings = Settings {
            width: PageWidth::Wide,
            text_size: 17,
            font: TextFont::System,
        };
        assert_eq!(Settings::decode(&settings.encode()), settings);
        assert_eq!(
            Settings::decode("text_size=99\nlixo\nwidth=giant"),
            Settings::default()
        );
        assert_eq!(Settings::decode(""), Settings::default());
    }
}
