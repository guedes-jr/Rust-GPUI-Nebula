//! Mostrar um resultado da busca: achar o trecho na página, abrir o que o
//! esconde (toggles recolhidos, código recolhido), rolar até ele e
//! selecioná-lo.

use std::ops::Range;

use nebula_model::fuzzy;

use super::*;

/// Onde os termos foram achados num bloco.
#[derive(Clone, Debug, PartialEq)]
enum Found {
    Text(Range<usize>),
    Cell { r: usize, c: usize },
}

impl PageEditor {
    /// Leva o cursor ao bloco que tem mais `terms` (o primeiro, no empate) e
    /// seleciona o primeiro termo achado nele. Devolve se achou.
    pub fn reveal_text(
        &mut self,
        terms: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((index, found)) = self.find_terms(terms) else {
            return false;
        };
        let id = self.rows[index].block.id;
        self.expand_ancestors(index, window, cx);
        match found {
            Found::Cell { r, c } => self.focus_cell(id, r, c, window, cx),
            Found::Text(range) => {
                let block = &self.rows[index].block;
                let line = block.text[..range.start].matches('\n').count();
                if block.kind == BlockKind::Code && line >= CODE_COLLAPSED_LINES {
                    self.expanded_code.insert(id);
                }
                self.focus_block(id, Some(range.start), window, cx);
                self.rows[index].input.select(range, cx);
            }
        }
        cx.notify();
        true
    }

    /// O bloco com mais termos e onde está o primeiro deles.
    fn find_terms(&self, terms: &[String]) -> Option<(usize, Found)> {
        let terms: Vec<&str> = terms
            .iter()
            .map(|term| term.trim())
            .filter(|term| !term.is_empty())
            .collect();
        let mut best: Option<(usize, usize, Found)> = None;
        for (index, row) in self.rows.iter().enumerate() {
            let Some((count, found)) = matches_in(&row.block, &terms) else {
                continue;
            };
            if best.as_ref().is_none_or(|(most, _, _)| count > *most) {
                best = Some((count, index, found));
                if count == terms.len() {
                    break;
                }
            }
        }
        best.map(|(_, index, found)| (index, found))
    }

    /// Expande os toggles recolhidos acima de `index` que o escondem.
    pub(super) fn expand_ancestors(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let column = self.rows[index].block.column;
        let mut level = self.rows[index].block.indent;
        let mut collapsed = Vec::new();
        for row in self.rows[..index].iter().rev() {
            if level == 0 {
                break;
            }
            let block = &row.block;
            if block.column != column || block.indent >= level {
                continue;
            }
            level = block.indent;
            if block.kind == BlockKind::Toggle && block.collapsed {
                collapsed.push(block.id);
            }
        }
        for id in collapsed {
            self.toggle_collapsed(id, window, cx);
        }
    }
}

/// Quantos `terms` o bloco tem e onde está o primeiro achado.
fn matches_in(block: &Block, terms: &[&str]) -> Option<(usize, Found)> {
    let mut count = 0;
    let mut first = None;
    for term in terms {
        let found = match block.kind {
            BlockKind::Table => block.cells.iter().enumerate().find_map(|(r, row)| {
                row.iter()
                    .position(|cell| fuzzy::find(cell, term).is_some())
                    .map(|c| Found::Cell { r, c })
            }),
            kind if kind.has_text() => fuzzy::find(&block.text, term).map(Found::Text),
            _ => None,
        };
        if let Some(found) = found {
            count += 1;
            first.get_or_insert(found);
        }
    }
    first.map(|found| (count, found))
}

#[cfg(test)]
mod tests {
    use super::super::tests::*;
    use super::*;
    use gpui_kit::TestAppContext;

    fn terms(list: &[&str]) -> Vec<String> {
        list.iter().map(|term| term.to_string()).collect()
    }

    #[gpui_kit::test]
    fn reveals_the_block_with_most_terms(cx: &mut TestAppContext) {
        let doc = PageDoc::with_blocks(&[
            (BlockKind::Paragraph, 0, "Deploy do serviço"),
            (BlockKind::Paragraph, 0, "Outro parágrafo"),
            (
                BlockKind::Paragraph,
                0,
                "Reinicie o Serviço depois do deploy",
            ),
        ]);
        let (window, editor) = open(cx, doc);
        let found = cx
            .update_window(window.into(), |_, window, cx| {
                editor.update(cx, |editor, cx| {
                    editor.reveal_text(&terms(&["servico", "depois"]), window, cx)
                })
            })
            .unwrap();
        assert!(found);
        cx.run_until_parked();
        editor.read_with(cx, |editor, cx| {
            let third = editor.rows[2].block.id;
            assert_eq!(editor.focused_block(), Some(third));
            assert_eq!(editor.rows[2].input.selected_range(cx), 11..19);
        });
    }

    #[gpui_kit::test]
    fn opens_collapsed_toggles_and_finds_table_cells(cx: &mut TestAppContext) {
        let mut doc = PageDoc::with_blocks(&[
            (BlockKind::Toggle, 0, "Detalhes"),
            (BlockKind::Paragraph, 1, "escondido aqui"),
        ]);
        let toggle = doc.blocks()[0].id;
        doc.set_collapsed(toggle, true).unwrap();
        let table = doc
            .insert_table(
                2,
                &[
                    vec!["Nome".into(), "Porta".into()],
                    vec!["api".into(), "8080".into()],
                ],
            )
            .unwrap();
        let (window, editor) = open(cx, doc);
        cx.update_window(window.into(), |_, window, cx| {
            editor.update(cx, |editor, cx| {
                assert!(editor.reveal_text(&terms(&["escondido"]), window, cx));
            })
        })
        .unwrap();
        cx.run_until_parked();
        editor.read_with(cx, |editor, _| {
            assert!(!editor.doc().blocks()[0].collapsed, "o toggle abriu");
            assert_eq!(editor.focused_block(), Some(editor.rows[1].block.id));
        });
        cx.update_window(window.into(), |_, window, cx| {
            editor.update(cx, |editor, cx| {
                assert!(editor.reveal_text(&terms(&["8080"]), window, cx));
                assert!(!editor.reveal_text(&terms(&["inexistente"]), window, cx));
            })
        })
        .unwrap();
        editor.read_with(cx, |editor, _| {
            assert_eq!(editor.focused_block(), Some(table));
            assert_eq!(editor.table_cursor, Some((table, 1, 1)));
        });
    }
}
