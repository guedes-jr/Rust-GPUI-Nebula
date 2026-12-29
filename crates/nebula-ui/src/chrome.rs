//! O topo (capa, ícone, título) e o rodapé (subpáginas, "Mencionada em") de
//! uma página, como views que o editor mostra dentro da lista dele.

use gpui_kit::{Context, IntoElement, Render, WeakEntity, Window, div};
use nebula_model::PageId;

use crate::workspace::Workspace;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
    Top,
    Bottom,
}

/// Uma parte da página desenhada com o estado do workspace.
pub(crate) struct PageChrome {
    pub(crate) workspace: WeakEntity<Workspace>,
    pub(crate) page: PageId,
    pub(crate) part: Part,
}

impl Render for PageChrome {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (page, part) = (self.page, self.part);
        self.workspace
            .update(cx, |workspace, cx| match part {
                Part::Top => workspace.render_page_top(page, window, cx),
                Part::Bottom => workspace.render_page_bottom(page, cx),
            })
            .unwrap_or_else(|_| div().into_any_element())
    }
}
