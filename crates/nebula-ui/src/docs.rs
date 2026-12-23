//! A área "Docs": os guias passo a passo (`docs/guia/*.md`) e as novidades de
//! cada versão (`CHANGELOG.md`), embutidos no app para funcionar sem internet.
//!
//! Além de endereços da web, os textos usam dois tipos de link:
//! `docs:<guia>` abre outro guia e `settings:<parte>` abre as configurações.

use gpui_kit::{
    AnyElement, Context, FontWeight, IntoElement, ParentElement, SharedString, Styled,
    TestSupportExt as _, Window,
    component::{h_flex, text::TextView, v_flex},
    div,
    prelude::*,
    px,
};
use nebula_theme::{color, palette::*};

use crate::{
    settings::SettingsTab,
    workspace::{Route, Workspace},
};

pub(crate) struct Doc {
    /// Vai nos links e na sessão guardada.
    pub(crate) slug: &'static str,
    pub(crate) title: &'static str,
    group: &'static str,
    text: &'static str,
}

macro_rules! guide {
    ($slug:literal, $group:literal, $title:literal) => {
        Doc {
            slug: $slug,
            title: $title,
            group: $group,
            text: include_str!(concat!("../../../docs/guia/", $slug, ".md")),
        }
    };
}

/// Na ordem do índice; os do mesmo grupo ficam juntos.
static DOCS: [Doc; 12] = [
    guide!("primeiros-passos", "Começar", "Primeiros passos"),
    guide!("editor", "Começar", "Escrever e formatar"),
    guide!("tabelas", "Começar", "Tabelas, quadros e gráficos"),
    guide!("organizar", "Começar", "Organizar e encontrar"),
    guide!("capas", "Começar", "Capas e ícones"),
    guide!("conta-google", "Configurar", "Conta Google"),
    guide!("ia", "Configurar", "Conectar uma IA"),
    guide!("backup", "Configurar", "Backup e histórico"),
    guide!("atualizacoes", "Configurar", "Atualizações"),
    guide!("problemas", "Ajuda", "Problemas comuns"),
    guide!("criar-acesso-google", "Ajuda", "Criar o acesso ao Google"),
    Doc {
        slug: "novidades",
        title: "Novidades",
        group: "Versões",
        text: include_str!("../../../CHANGELOG.md"),
    },
];

/// O primeiro guia, para o item da barra lateral.
pub(crate) const HOME: &str = "primeiros-passos";

pub(crate) fn find(slug: &str) -> Option<&'static Doc> {
    DOCS.iter().find(|doc| doc.slug == slug)
}

/// Para onde um link dos textos leva.
#[derive(Debug, PartialEq)]
enum Target {
    Doc(&'static str),
    Settings(SettingsTab),
    Web,
}

fn target(url: &str) -> Option<Target> {
    match url.split_once(':')? {
        ("docs", slug) => find(slug).map(|doc| Target::Doc(doc.slug)),
        ("settings", part) => Some(Target::Settings(match part {
            "conexoes" => SettingsTab::Connections,
            "backup" => SettingsTab::Backup,
            "atualizacoes" => SettingsTab::Updates,
            _ => return None,
        })),
        ("https", _) => Some(Target::Web),
        _ => None,
    }
}

impl Workspace {
    fn follow_doc_link(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        match target(url) {
            Some(Target::Doc(slug)) => self.navigate(Route::Docs(slug), window, cx),
            Some(Target::Settings(tab)) => self.open_settings_tab(tab, window, cx),
            Some(Target::Web) => cx.open_url(url),
            None => {}
        }
    }

    pub(crate) fn render_docs(&self, slug: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let doc = find(slug).unwrap_or(&DOCS[0]);
        let mut index: Vec<AnyElement> = Vec::new();
        let mut group = "";
        for item in &DOCS {
            if item.group != group {
                group = item.group;
                index.push(
                    div()
                        .px_2()
                        .pt_4()
                        .pb_1()
                        .text_xs()
                        .text_color(color(TEXT_FAINT))
                        .child(group)
                        .into_any_element(),
                );
            }
            let active = item.slug == doc.slug;
            index.push(
                div()
                    .id(SharedString::from(format!("doc-{}", item.slug)))
                    .test_support()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .text_sm()
                    .cursor_pointer()
                    .text_color(color(if active { TEXT_PRIMARY } else { TEXT_SECONDARY }))
                    .when(active, |this| {
                        this.bg(color(BG_HOVER)).font_weight(FontWeight::MEDIUM)
                    })
                    .hover(|style| style.bg(color(BG_HOVER)))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.navigate(Route::Docs(item.slug), window, cx)
                    }))
                    .child(item.title)
                    .into_any_element(),
            );
        }
        let workspace = cx.entity().downgrade();
        let text = TextView::markdown(
            SharedString::from(format!("doc-text-{}", doc.slug)),
            doc.text,
        )
        .selectable(true)
        .on_link_click(move |url, _, window, cx| {
            workspace
                .update(cx, |this, cx| this.follow_doc_link(url, window, cx))
                .ok();
        });
        h_flex()
            .id("docs")
            .test_support()
            .flex_1()
            .min_h_0()
            .w_full()
            .items_start()
            .child(
                v_flex()
                    .id("docs-index")
                    .h_full()
                    .w(px(210.))
                    .flex_none()
                    .px_3()
                    .pb_6()
                    .overflow_y_scroll()
                    .border_r_1()
                    .border_color(color(BORDER_SUBTLE))
                    .children(index),
            )
            .child(
                div()
                    // Um id por guia: cada um começa do topo.
                    .id(SharedString::from(format!("doc-scroll-{}", doc.slug)))
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .mx_auto()
                            .w_full()
                            .max_w(px(780.))
                            .px_10()
                            .pt_10()
                            .pb_24()
                            .line_height(gpui_kit::relative(1.6))
                            .text_color(color(TEXT_SECONDARY))
                            .child(text),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_link_leads_somewhere() {
        for doc in &DOCS {
            assert!(doc.text.starts_with("# "), "{}", doc.slug);
            for part in doc.text.split("](").skip(1) {
                let url = part.split(')').next().unwrap();
                assert!(target(url).is_some(), "{}: {url}", doc.slug);
            }
        }
    }

    /// Lembra de dar versão e data às novidades antes de publicar.
    #[test]
    fn this_version_is_in_the_changelog() {
        let header = concat!("\n## ", env!("CARGO_PKG_VERSION"), " — ");
        assert!(find("novidades").unwrap().text.contains(header));
    }
}
