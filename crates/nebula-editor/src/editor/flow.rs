//! Edição visual de fluxogramas: clicar nos passos e nas ligações do desenho,
//! em vez de escrever Mermaid. Cada mudança reescreve o código do bloco, que
//! continua sendo o que fica guardado; as posições são do desenhista.

use nebula_diagram::{Flow, FlowDirection, FlowLine, FlowShape, LANGUAGE, is_flowchart};

use super::{diagram::Picture, *};

/// Área clicável no meio de uma ligação.
const EDGE_HANDLE: f32 = 18.;

#[derive(Clone, Debug, PartialEq)]
enum Selected {
    Node(String),
    /// A posição da ligação no código.
    Edge(usize),
}

pub(super) struct FlowEdit {
    block: BlockId,
    selected: Option<Selected>,
    /// "Ligar a…": o próximo passo clicado recebe a ligação.
    connecting: bool,
    label: Entity<InputState>,
    /// O foco está no campo do texto: as teclas são dele, não do código.
    pub(super) typing: bool,
    _subscription: Subscription,
}

/// Um passo arrastado até outro, para ligar os dois.
#[derive(Clone)]
struct DraggedNode {
    block: BlockId,
    id: String,
}

impl Render for DraggedNode {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(color(ACCENT_VIOLET))
            .bg(color(BG_ELEVATED))
            .text_xs()
            .text_color(color(TEXT_PRIMARY))
            .font_family(nebula_theme::UI_FONT)
            .child("Solte em outro passo para ligar")
    }
}

fn chip(active: bool) -> gpui_kit::Div {
    div()
        .px_2()
        .py_0p5()
        .rounded_md()
        .text_xs()
        .cursor_pointer()
        .text_color(color(if active { TEXT_PRIMARY } else { TEXT_MUTED }))
        .when(active, |this| this.bg(accent_gradient_alpha(0.22)))
        .hover(|style| style.bg(color(BG_HOVER)).text_color(color(TEXT_PRIMARY)))
}

impl PageEditor {
    pub(super) fn editing_flow(&self, id: BlockId) -> bool {
        self.flow.as_ref().is_some_and(|flow| flow.block == id)
    }

    fn flow_of(&self, id: BlockId) -> Option<Flow> {
        Flow::parse(&self.row(id)?.block.text)
    }

    fn toggle_flow(&mut self, id: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.editing_flow(id);
        self.flow = None;
        if !open {
            let label = cx.new(|cx| InputState::new(window, cx).placeholder("Texto"));
            let subscription =
                cx.subscribe_in(
                    &label,
                    window,
                    |this, input, event, window, cx| match event {
                        InputEvent::Change => {
                            let text = input.read(cx).value().to_string();
                            this.rename_selected(text, window, cx);
                        }
                        InputEvent::Focus | InputEvent::Blur => {
                            if let Some(flow) = &mut this.flow {
                                flow.typing = matches!(event, InputEvent::Focus);
                            }
                        }
                        InputEvent::PressEnter { .. } => {}
                    },
                );
            self.flow = Some(FlowEdit {
                block: id,
                selected: None,
                connecting: false,
                label,
                typing: false,
                _subscription: subscription,
            });
        }
        if let Some(index) = self.row_index(id) {
            self.remeasure_row(index);
        }
        cx.notify();
    }

    fn select_in_flow(
        &mut self,
        id: BlockId,
        selected: Option<Selected>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let flow = self.flow_of(id);
        let Some(edit) = self.flow.as_mut().filter(|edit| edit.block == id) else {
            return;
        };
        let text = match (&selected, &flow) {
            (Some(Selected::Node(node)), Some(flow)) => {
                flow.node(node).map(|node| node.label.clone())
            }
            (Some(Selected::Edge(at)), Some(flow)) => {
                flow.edges.get(*at).map(|edge| edge.label.clone())
            }
            _ => None,
        };
        edit.connecting = false;
        edit.typing = false;
        edit.selected = selected.filter(|_| text.is_some());
        if let Some(text) = text {
            // Já aqui: o aviso de foco do campo só vem depois de desenhado.
            edit.typing = true;
            edit.label.update(cx, |input, cx| {
                input.set_value(text, window, cx);
                input.focus(window, cx);
                input.select_all(window, cx);
            });
        }
        if let Some(index) = self.row_index(id) {
            self.remeasure_row(index);
        }
        cx.notify();
    }

    /// Muda o fluxograma e reescreve o código. Devolve o que `change` devolveu.
    fn change_flow<T>(
        &mut self,
        id: BlockId,
        step: bool,
        change: impl FnOnce(&mut Flow) -> T,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<T> {
        let mut flow = self.flow_of(id)?;
        let before = flow.clone();
        let result = change(&mut flow);
        if flow == before {
            return Some(result);
        }
        if step {
            self.doc.checkpoint();
        }
        self.doc.set_text(id, &flow.source()).ok()?;
        if step {
            self.doc.checkpoint();
        }
        self.sync(window, cx);
        self.changed(cx);
        Some(result)
    }

    fn rename_selected(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, selected)) = self
            .flow
            .as_ref()
            .and_then(|edit| Some((edit.block, edit.selected.clone()?)))
        else {
            return;
        };
        // Digitar é um passo só de desfazer, como no texto comum.
        self.change_flow(
            id,
            false,
            |flow| match selected {
                Selected::Node(node) => {
                    if let Some(node) = flow.node_mut(&node) {
                        node.label = text;
                    }
                }
                Selected::Edge(at) => {
                    if let Some(edge) = flow.edges.get_mut(at) {
                        edge.label = text;
                    }
                }
            },
            window,
            cx,
        );
    }

    fn click_node(
        &mut self,
        id: BlockId,
        node: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let from = self.flow.as_ref().and_then(|edit| match &edit.selected {
            Some(Selected::Node(from)) if edit.connecting => Some(from.clone()),
            _ => None,
        });
        match from {
            Some(from) => self.connect_nodes(id, &from, &node, window, cx),
            None => self.select_in_flow(id, Some(Selected::Node(node)), window, cx),
        }
    }

    fn connect_nodes(
        &mut self,
        id: BlockId,
        from: &str,
        to: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let edge = self.change_flow(id, true, |flow| flow.connect(from, to), window, cx);
        self.select_in_flow(id, edge.map(Selected::Edge), window, cx);
    }

    fn add_node(
        &mut self,
        id: BlockId,
        after: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let node = self.change_flow(id, true, |flow| flow.add_node(after.as_deref()), window, cx);
        self.select_in_flow(id, node.map(Selected::Node), window, cx);
    }

    /// Por cima do desenho: um retângulo em cada passo e um ponto em cada
    /// ligação. `scale` é o tamanho do desenho na tela.
    pub(super) fn render_flow_handles(
        &self,
        id: BlockId,
        picture: &Picture,
        scale: f32,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(edit) = self.flow.as_ref().filter(|edit| edit.block == id) else {
            return Vec::new();
        };
        let mut handles = Vec::new();
        for node in &picture.nodes {
            let selected = edit.selected == Some(Selected::Node(node.id.clone()));
            let name = node.id.clone();
            let target = node.id.clone();
            handles.push(
                div()
                    .id(SharedString::from(format!("flow-node-{}", node.id)))
                    .test_support()
                    .absolute()
                    .left(px(node.x * scale - 3.))
                    .top(px(node.y * scale - 3.))
                    .w(px(node.width * scale + 6.))
                    .h(px(node.height * scale + 6.))
                    .rounded_md()
                    .border_2()
                    .border_color(if selected {
                        color(ACCENT_BLUE)
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .cursor_pointer()
                    .hover(|style| style.border_color(color(ACCENT_VIOLET)))
                    .on_drag(
                        DraggedNode {
                            block: id,
                            id: node.id.clone(),
                        },
                        |dragged, _, _, cx| cx.new(|_| dragged.clone()),
                    )
                    .drag_over::<DraggedNode>(|style, _, _, _| {
                        style.border_color(color(ACCENT_BLUE))
                    })
                    .on_drop(cx.listener(move |this, dragged: &DraggedNode, window, cx| {
                        cx.stop_propagation();
                        if dragged.block == id && dragged.id != target {
                            this.connect_nodes(id, &dragged.id, &target, window, cx);
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.click_node(id, name.clone(), window, cx);
                    }))
                    .into_any_element(),
            );
        }
        for (at, (x, y)) in picture.edges.iter().enumerate() {
            let selected = edit.selected == Some(Selected::Edge(at));
            handles.push(
                div()
                    .id(("flow-edge", at))
                    .test_support()
                    .absolute()
                    .left(px(x * scale - EDGE_HANDLE / 2.))
                    .top(px(y * scale - EDGE_HANDLE / 2.))
                    .size(px(EDGE_HANDLE))
                    .rounded_full()
                    .border_2()
                    .border_color(if selected {
                        color(ACCENT_BLUE)
                    } else {
                        color(ACCENT_VIOLET).opacity(0.45)
                    })
                    .cursor_pointer()
                    .hover(|style| style.border_color(color(ACCENT_VIOLET)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.select_in_flow(id, Some(Selected::Edge(at)), window, cx);
                    }))
                    .into_any_element(),
            );
        }
        handles
    }

    /// A barra embaixo do desenho: abrir a edição e mudar o que está escolhido.
    pub(super) fn render_flow_bar(
        &self,
        index: usize,
        block: &Block,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if block.lang != LANGUAGE || !is_flowchart(&block.text) {
            return None;
        }
        let id = block.id;
        let open = self.editing_flow(id);
        let toggle = chip(open)
            .id(("flow-edit", index))
            .test_support()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    window.prevent_default();
                    this.toggle_flow(id, window, cx);
                }),
            )
            .child(if open {
                "Pronto"
            } else {
                "✎ Editar no desenho"
            });
        let bar = || {
            h_flex()
                .w_full()
                .flex_wrap()
                .justify_center()
                .gap_1()
                .font_family(nebula_theme::UI_FONT)
        };
        let Some(edit) = self.flow.as_ref().filter(|edit| edit.block == id) else {
            return Some(bar().child(toggle).into_any_element());
        };
        let Some(flow) = Flow::parse(&block.text) else {
            return Some(
                bar()
                    .text_xs()
                    .text_color(color(TEXT_MUTED))
                    .child(
                        "Este fluxograma tem grupos, estilos, comentários ou erros: \
                         edite pelo código.",
                    )
                    .child(toggle)
                    .into_any_element(),
            );
        };

        type Run = Box<dyn Fn(&mut PageEditor, &mut Window, &mut Context<PageEditor>)>;
        let button = |name: SharedString, active: bool, label: &'static str, run: Run| {
            chip(active)
                .id(name)
                .test_support()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        window.prevent_default();
                        run(this, window, cx);
                    }),
                )
                .child(label)
                .into_any_element()
        };

        let mut general = vec![button(
            "flow-add".into(),
            false,
            "+ Passo solto",
            Box::new(move |this, window, cx| this.add_node(id, None, window, cx)),
        )];
        for (at, direction) in FlowDirection::ALL.into_iter().enumerate() {
            general.push(button(
                format!("flow-direction-{at}").into(),
                flow.direction == direction,
                direction.label(),
                Box::new(move |this, window, cx| {
                    this.change_flow(id, true, |flow| flow.direction = direction, window, cx);
                }),
            ));
        }

        let mut details: Vec<AnyElement> = Vec::new();
        let mut styles: Vec<AnyElement> = Vec::new();
        match &edit.selected {
            Some(Selected::Node(name)) if let Some(node) = flow.node(name) => {
                let next = name.clone();
                details.push(button(
                    "flow-next".into(),
                    false,
                    "+ Próximo passo",
                    Box::new(move |this, window, cx| {
                        this.add_node(id, Some(next.clone()), window, cx)
                    }),
                ));
                details.push(button(
                    "flow-connect".into(),
                    edit.connecting,
                    if edit.connecting {
                        "Clique no passo de destino"
                    } else {
                        "Ligar a…"
                    },
                    Box::new(|this, _, cx| {
                        if let Some(edit) = &mut this.flow {
                            edit.connecting = !edit.connecting;
                            cx.notify();
                        }
                    }),
                ));
                let removed = name.clone();
                details.push(button(
                    "flow-remove".into(),
                    false,
                    "Apagar",
                    Box::new(move |this, window, cx| {
                        this.change_flow(id, true, |flow| flow.remove_node(&removed), window, cx);
                        this.select_in_flow(id, None, window, cx);
                    }),
                ));
                for (at, shape) in FlowShape::ALL.into_iter().enumerate() {
                    let name = name.clone();
                    styles.push(button(
                        format!("flow-shape-{at}").into(),
                        node.shape == shape,
                        shape.label(),
                        Box::new(move |this, window, cx| {
                            this.change_flow(
                                id,
                                true,
                                |flow| {
                                    if let Some(node) = flow.node_mut(&name) {
                                        node.shape = shape;
                                    }
                                },
                                window,
                                cx,
                            );
                        }),
                    ));
                }
            }
            Some(Selected::Edge(at)) if let Some(edge) = flow.edges.get(*at) => {
                let at = *at;
                details.push(button(
                    "flow-reverse".into(),
                    false,
                    "Inverter",
                    Box::new(move |this, window, cx| {
                        this.change_flow(
                            id,
                            true,
                            |flow| {
                                let edge = &mut flow.edges[at];
                                std::mem::swap(&mut edge.from, &mut edge.to);
                            },
                            window,
                            cx,
                        );
                    }),
                ));
                details.push(button(
                    "flow-remove".into(),
                    false,
                    "Apagar",
                    Box::new(move |this, window, cx| {
                        this.change_flow(
                            id,
                            true,
                            |flow| {
                                flow.edges.remove(at);
                            },
                            window,
                            cx,
                        );
                        this.select_in_flow(id, None, window, cx);
                    }),
                ));
                for (position, line) in FlowLine::ALL.into_iter().enumerate() {
                    styles.push(button(
                        format!("flow-line-{position}").into(),
                        edge.line == line,
                        line.label(),
                        Box::new(move |this, window, cx| {
                            this.change_flow(
                                id,
                                true,
                                |flow| flow.edges[at].line = line,
                                window,
                                cx,
                            );
                        }),
                    ));
                }
                styles.push(button(
                    "flow-arrow".into(),
                    edge.arrow,
                    "Com seta",
                    Box::new(move |this, window, cx| {
                        this.change_flow(
                            id,
                            true,
                            |flow| flow.edges[at].arrow = !flow.edges[at].arrow,
                            window,
                            cx,
                        );
                    }),
                ));
            }
            _ => {}
        }
        let nothing = details.is_empty();
        Some(
            v_flex()
                .w_full()
                .gap_1()
                .child(bar().children(general).child(toggle))
                .when(nothing, |this| {
                    this.child(bar().text_xs().text_color(color(TEXT_FAINT)).child(
                        "Clique num passo ou no círculo de uma ligação. Arraste um passo \
                             até outro para ligar os dois.",
                    ))
                })
                .when(!nothing, |this| {
                    this.child(
                        bar()
                            .child(
                                div().w(px(220.)).child(
                                    Input::new(&edit.label).id("flow-label").xsmall().text_sm(),
                                ),
                            )
                            .children(details),
                    )
                    .child(bar().children(styles))
                })
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::*;
    use super::*;
    use gpui_kit::{TestAppContext, WindowHandle, base::Root, test::TestWindowExt as _};

    fn flowchart(cx: &mut TestAppContext, code: &str) -> (WindowHandle<Root>, Entity<PageEditor>) {
        let mut doc = PageDoc::with_blocks(&[
            (BlockKind::Paragraph, 0, "antes"),
            (BlockKind::Code, 0, code),
        ]);
        let id = doc.blocks()[1].id;
        doc.set_lang(id, LANGUAGE).unwrap();
        let (window, editor) = open(cx, doc);
        settle(cx, window);
        click(cx, window, ("flow-edit", 1usize));
        (window, editor)
    }

    /// Espera o desenho, que é feito em segundo plano.
    fn settle(cx: &mut TestAppContext, window: WindowHandle<Root>) {
        for _ in 0..2 {
            cx.executor().advance_clock(Duration::from_millis(500));
            cx.run_until_parked();
            cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
                .unwrap();
        }
    }

    fn click(
        cx: &mut TestAppContext,
        window: WindowHandle<Root>,
        id: impl Into<gpui_kit::ElementId>,
    ) {
        let id = id.into();
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        settle(cx, window);
    }

    fn named(id: &str) -> SharedString {
        SharedString::from(id.to_string())
    }

    fn flow(cx: &mut TestAppContext, editor: &Entity<PageEditor>) -> Flow {
        editor.read_with(cx, |editor, _| {
            Flow::parse(&editor.doc().blocks()[1].text).expect("continua um fluxograma")
        })
    }

    #[gpui_kit::test]
    async fn steps_are_named_added_and_linked(cx: &mut TestAppContext) {
        let (window, editor) = flowchart(cx, "flowchart LR\n    A[Um] --> B[Dois]");
        click(cx, window, named("flow-node-A"));
        type_keys(cx, window, &["Começo (já)"]);
        assert_eq!(flow(cx, &editor).nodes[0].label, "Começo (já)");
        click(cx, window, named("flow-shape-2"));
        assert_eq!(flow(cx, &editor).nodes[0].shape, FlowShape::Pill);

        click(cx, window, named("flow-next"));
        type_keys(cx, window, &["Três"]);
        let now = flow(cx, &editor);
        assert_eq!(now.nodes[2].label, "Três");
        assert_eq!((&*now.edges[1].from, &*now.edges[1].to), ("A", "C"));

        // "Ligar a…" e um clique no destino; o texto digitado vai para a ligação.
        settle(cx, window);
        click(cx, window, named("flow-connect"));
        click(cx, window, named("flow-node-B"));
        type_keys(cx, window, &["volta"]);
        let now = flow(cx, &editor);
        assert_eq!((&*now.edges[2].from, &*now.edges[2].to), ("C", "B"));
        assert_eq!(now.edges[2].label, "volta");
        click(cx, window, named("flow-reverse"));
        click(cx, window, named("flow-line-1"));
        let now = flow(cx, &editor);
        assert_eq!((&*now.edges[2].from, &*now.edges[2].to), ("B", "C"));
        assert_eq!(now.edges[2].line, FlowLine::Dotted);

        click(cx, window, named("flow-node-B"));
        click(cx, window, named("flow-remove"));
        let now = flow(cx, &editor);
        assert_eq!(now.nodes.len(), 2);
        assert_eq!(now.edges.len(), 1);
    }

    #[gpui_kit::test]
    async fn dragging_a_step_onto_another_links_them(cx: &mut TestAppContext) {
        let (window, editor) = flowchart(cx, "flowchart LR\n    A[Um]\n    B[Dois]\n    A --> B");
        click(cx, window, ("flow-edge", 0usize));
        click(cx, window, named("flow-remove"));
        assert!(flow(cx, &editor).edges.is_empty());
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.drag_to(named("flow-node-B"), named("flow-node-A"), cx);
        })
        .unwrap();
        settle(cx, window);
        let now = flow(cx, &editor);
        assert_eq!((&*now.edges[0].from, &*now.edges[0].to), ("B", "A"));
    }

    #[gpui_kit::test]
    async fn what_would_be_lost_stays_in_the_code(cx: &mut TestAppContext) {
        let code = "flowchart LR\n    A --> B\n    style A fill:#f00";
        let (window, editor) = flowchart(cx, code);
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find(named("flow-add")).is_none());
        })
        .unwrap();
        editor.read_with(cx, |editor, _| {
            assert_eq!(editor.doc().blocks()[1].text, code);
        });
    }

    #[gpui_kit::test]
    async fn the_code_still_takes_its_own_keys(cx: &mut TestAppContext) {
        let (window, editor) = flowchart(cx, "flowchart LR\n    A[Um] --> B[Dois]");
        click(cx, window, named("flow-node-A"));
        // Backspace no campo do nome apaga texto, não mexe no bloco.
        type_keys(cx, window, &["x", "[backspace]", "[backspace]", "y"]);
        assert_eq!(flow(cx, &editor).nodes[0].label, "y");
        editor.update(cx, |editor, _| {
            assert_eq!(editor.doc().blocks()[1].kind, BlockKind::Code);
        });
        let id = editor.read_with(cx, |editor, _| editor.rows[1].block.id);
        cx.update_window(window.into(), |_, window, cx| {
            editor.update(cx, |editor, cx| editor.focus_block(id, None, window, cx));
        })
        .unwrap();
        type_keys(cx, window, &["[enter]", "B --> C"]);
        assert_eq!(flow(cx, &editor).edges.len(), 2);
    }
}
