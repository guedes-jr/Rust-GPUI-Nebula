//! Colunas: pôr blocos lado a lado e manter os grupos consistentes.

use super::*;

impl PageDoc {
    /// Move o bloco, com os filhos, para uma coluna nova logo à direita de
    /// `anchor` (arrastar para o lado). Se `anchor` não está em colunas, ele e
    /// os filhos viram a primeira coluna de um grupo novo. Devolve se algo
    /// mudou; um grupo já com [`MAX_COLUMNS`] colunas não recebe outra.
    pub fn move_beside(&mut self, id: BlockId, anchor: BlockId) -> DocResult<bool> {
        let blocks = self.blocks();
        let moving = self.subtree(id).ok_or(DocError::BlockNotFound(id))?;
        let anchor_index = self
            .index_of(anchor)
            .ok_or(DocError::BlockNotFound(anchor))?;
        if moving.contains(&anchor_index) {
            return Ok(false);
        }
        let anchor_block = blocks[anchor_index].clone();
        let groups = column_groups(&blocks);
        let current_group = groups
            .iter()
            .find(|group| group.range.contains(&anchor_index));

        // Os blocos que formam a coluna da âncora (a coluna inteira, ou o
        // bloco com os filhos se ainda não há colunas) e o slot da coluna nova.
        let (left, slot) = match (anchor_block.column, current_group) {
            (Some(anchor_slot), Some(group)) => {
                let moving_alone = group.columns.iter().any(|column| {
                    !column.is_empty() && column.iter().all(|index| moving.contains(index))
                });
                if group.columns.len() >= MAX_COLUMNS && !moving_alone {
                    return Ok(false);
                }
                let column = group
                    .columns
                    .iter()
                    .find(|column| column.contains(&anchor_index))
                    .expect("a âncora está numa coluna do grupo");
                (
                    column.clone(),
                    ColumnSlot {
                        group: anchor_slot.group,
                        index: anchor_slot.index.saturating_add(1),
                    },
                )
            }
            _ => {
                let range = self
                    .subtree(anchor)
                    .ok_or(DocError::BlockNotFound(anchor))?;
                (
                    range.collect(),
                    ColumnSlot {
                        group: Uuid::now_v7(),
                        index: 1,
                    },
                )
            }
        };
        if anchor_block.column.is_none() {
            let base = anchor_block.indent;
            for index in &left {
                let block = &blocks[*index];
                let (_, map) = self.map_of(block.id)?;
                Self::write_slot(
                    &map,
                    Some(ColumnSlot {
                        group: slot.group,
                        index: 0,
                    }),
                )?;
                if base > 0 {
                    map.insert("indent", (block.indent - base) as i64)?;
                }
            }
        } else {
            // Abre espaço: as colunas à direita da âncora andam uma casa.
            for (index, block) in blocks.iter().enumerate() {
                if let Some(other) = block.column
                    && other.group == slot.group
                    && other.index >= slot.index
                    && !moving.contains(&index)
                {
                    let (_, map) = self.map_of(block.id)?;
                    Self::write_slot(
                        &map,
                        Some(ColumnSlot {
                            group: other.group,
                            index: other.index + 1,
                        }),
                    )?;
                }
            }
        }

        // O bloco vai logo depois do último bloco da coluna da âncora.
        let last = blocks[*left.last().expect("coluna com blocos")].id;
        let group_ids: Vec<BlockId> = blocks[moving.clone()]
            .iter()
            .map(|block| block.id)
            .collect();
        let current: Vec<BlockId> = blocks.iter().map(|block| block.id).collect();
        let mut order: Vec<BlockId> = current
            .iter()
            .copied()
            .filter(|block| !group_ids.contains(block))
            .collect();
        let at = order
            .iter()
            .position(|block| *block == last)
            .expect("o último da coluna fica")
            + 1;
        order.splice(at..at, group_ids.iter().copied());
        self.reorder(&current, &order)?;
        let base = blocks[moving.start].indent;
        for block in &blocks[moving] {
            let (_, map) = self.map_of(block.id)?;
            Self::write_slot(&map, Some(slot))?;
            if base > 0 {
                map.insert("indent", (block.indent - base) as i64)?;
            }
        }
        self.normalize_columns()?;
        self.commit();
        Ok(true)
    }

    /// Leva os blocos da ordem `current` para a ordem `order`, movendo cada
    /// um para a posição final, do primeiro ao último.
    pub(super) fn reorder(&self, current: &[BlockId], order: &[BlockId]) -> DocResult<()> {
        let list = self.list();
        let mut live = current.to_vec();
        for (target, id) in order.iter().enumerate() {
            let from = live
                .iter()
                .position(|block| block == id)
                .expect("bloco da lista");
            if from != target {
                list.mov(from, target)?;
                let moved = live.remove(from);
                live.insert(target, moved);
            }
        }
        Ok(())
    }

    /// Arruma as colunas depois de mover ou apagar blocos: cada grupo fica
    /// junto e em ordem de coluna, as colunas são numeradas 0, 1, 2… sem
    /// buracos, e um grupo que ficou com uma coluna só deixa de ser grupo.
    /// Não faz commit.
    pub(super) fn normalize_columns(&mut self) -> DocResult<()> {
        let blocks = self.blocks();
        if blocks.iter().all(|block| block.column.is_none()) {
            return Ok(());
        }
        let current: Vec<BlockId> = blocks.iter().map(|block| block.id).collect();
        let mut order = Vec::with_capacity(blocks.len());
        let mut slots: Vec<(BlockId, Option<ColumnSlot>)> = Vec::new();
        let mut seen = HashSet::new();
        let mut start = 0;
        while start < blocks.len() {
            let Some(slot) = blocks[start].column else {
                order.push(blocks[start].id);
                start += 1;
                continue;
            };
            let end = blocks[start..]
                .iter()
                .position(|block| block.column.map(|other| other.group) != Some(slot.group))
                .map_or(blocks.len(), |offset| start + offset);
            // O mesmo grupo em dois trechos (edições de outro dispositivo): o
            // segundo vira um grupo à parte.
            let group = if seen.insert(slot.group) {
                slot.group
            } else {
                Uuid::now_v7()
            };
            let run = &blocks[start..end];
            let mut indexes: Vec<u8> = run
                .iter()
                .filter_map(|block| block.column.map(|slot| slot.index))
                .collect();
            indexes.sort_unstable();
            indexes.dedup();
            let mut sorted: Vec<&Block> = run.iter().collect();
            sorted.sort_by_key(|block| block.column.map_or(0, |slot| slot.index));
            for block in sorted {
                order.push(block.id);
                let wanted = (indexes.len() > 1).then(|| ColumnSlot {
                    group,
                    index: indexes
                        .iter()
                        .position(|index| Some(*index) == block.column.map(|slot| slot.index))
                        .unwrap_or(0) as u8,
                });
                if wanted != block.column {
                    slots.push((block.id, wanted));
                }
            }
            start = end;
        }
        if order != current {
            self.reorder(&current, &order)?;
        }
        for (id, slot) in slots {
            Self::write_slot(&self.map_of(id)?.1, slot)?;
        }
        Ok(())
    }
}
