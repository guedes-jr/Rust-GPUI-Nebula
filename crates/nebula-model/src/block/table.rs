//! Blocos de tabela: uma lista de linhas, cada linha uma lista de células.

use super::*;

impl PageDoc {
    // Tabelas

    pub(super) fn read_cells(rows: &LoroMovableList) -> Vec<Vec<String>> {
        (0..rows.len())
            .filter_map(|r| match rows.get(r) {
                Some(ValueOrContainer::Container(Container::List(row))) => Some(
                    (0..row.len())
                        .map(|c| match row.get(c) {
                            Some(ValueOrContainer::Container(Container::Text(text))) => {
                                text.to_string()
                            }
                            _ => String::new(),
                        })
                        .collect(),
                ),
                _ => None,
            })
            .collect()
    }

    pub(super) fn rows_of(&self, id: BlockId) -> DocResult<LoroMovableList> {
        let (_, map) = self.map_of(id)?;
        match map.get("rows") {
            Some(ValueOrContainer::Container(Container::MovableList(rows))) => Ok(rows),
            _ => Ok(map.insert_container("rows", LoroMovableList::new())?),
        }
    }

    pub(super) fn row_at(rows: &LoroMovableList, r: usize) -> Option<LoroList> {
        match rows.get(r)? {
            ValueOrContainer::Container(Container::List(row)) => Some(row),
            _ => None,
        }
    }

    pub(super) fn insert_row_raw(
        rows: &LoroMovableList,
        at: usize,
        cells: &[String],
    ) -> DocResult<()> {
        let row = rows.insert_container(at, LoroList::new())?;
        for (c, cell) in cells.iter().enumerate() {
            let text = row.insert_container(c, LoroText::new())?;
            if !cell.is_empty() {
                text.insert_utf8(0, cell)?;
            }
        }
        Ok(())
    }

    /// Bloco de tabela com estas células (todas as linhas com o mesmo tamanho).
    pub fn insert_table(&mut self, index: usize, cells: &[Vec<String>]) -> DocResult<BlockId> {
        let index = index.min(self.len());
        let id = self.insert_raw(index, BlockKind::Table, 0, "")?;
        let width = cells.iter().map(Vec::len).max().unwrap_or(0).max(1);
        let rows = self.rows_of(id)?;
        for (r, row) in cells.iter().enumerate() {
            let mut row = row.clone();
            row.resize(width, String::new());
            Self::insert_row_raw(&rows, r, &row)?;
        }
        self.commit();
        Ok(id)
    }

    /// Troca o texto de uma célula (só o trecho que mudou).
    pub fn set_cell(&mut self, id: BlockId, r: usize, c: usize, new: &str) -> DocResult<()> {
        let rows = self.rows_of(id)?;
        let Some(row) = Self::row_at(&rows, r) else {
            return Err(DocError::BlockNotFound(id));
        };
        let Some(ValueOrContainer::Container(Container::Text(text))) = row.get(c) else {
            return Err(DocError::BlockNotFound(id));
        };
        let old = text.to_string();
        if old == new {
            return Ok(());
        }
        let (start, old_end, new_end) = changed_range(&old, new);
        if old_end > start {
            text.delete_utf8(start, old_end - start)?;
        }
        if new_end > start {
            text.insert_utf8(start, &new[start..new_end])?;
        }
        self.commit();
        Ok(())
    }

    /// Linha vazia na posição `at`.
    pub fn insert_table_row(&mut self, id: BlockId, at: usize) -> DocResult<()> {
        let width = self
            .block(id)
            .map_or(1, |block| block.cells.first().map_or(1, Vec::len));
        let rows = self.rows_of(id)?;
        Self::insert_row_raw(&rows, at.min(rows.len()), &vec![String::new(); width])?;
        self.commit();
        Ok(())
    }

    /// Coluna vazia na posição `at`.
    pub fn insert_table_column(&mut self, id: BlockId, at: usize) -> DocResult<()> {
        let rows = self.rows_of(id)?;
        for r in 0..rows.len() {
            if let Some(row) = Self::row_at(&rows, r) {
                row.insert_container(at.min(row.len()), LoroText::new())?;
            }
        }
        self.commit();
        Ok(())
    }

    /// Tira a linha `r` (a tabela fica com pelo menos uma).
    pub fn delete_table_row(&mut self, id: BlockId, r: usize) -> DocResult<()> {
        let rows = self.rows_of(id)?;
        if rows.len() > 1 && r < rows.len() {
            rows.delete(r, 1)?;
            self.commit();
        }
        Ok(())
    }

    /// Tira a coluna `c` (a tabela fica com pelo menos uma).
    pub fn delete_table_column(&mut self, id: BlockId, c: usize) -> DocResult<()> {
        let rows = self.rows_of(id)?;
        for r in 0..rows.len() {
            if let Some(row) = Self::row_at(&rows, r)
                && row.len() > 1
                && c < row.len()
            {
                row.delete(c, 1)?;
            }
        }
        self.commit();
        Ok(())
    }
}
