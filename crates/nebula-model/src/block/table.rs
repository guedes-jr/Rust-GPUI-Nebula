//! Blocos de tabela: uma lista de linhas, cada linha uma lista de células.
//!
//! As colunas ficam em `columns`, uma lista paralela às células, com `id`,
//! `type`, `options` (uma por linha) e `filter`. Tabelas de texto simples não
//! têm essa lista; ela é criada na primeira configuração.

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

    /// Como [`PageDoc::insert_table`], com tipos de coluna e visão.
    pub fn insert_table_with(
        &mut self,
        index: usize,
        cells: &[Vec<String>],
        setup: &TableSetup,
    ) -> DocResult<BlockId> {
        let id = self.insert_table(index, cells)?;
        let (_, map) = self.map_of(id)?;
        let width = cells.iter().map(Vec::len).max().unwrap_or(0).max(1);
        Self::write_setup(&map, &TableSetup::default(), setup, width)?;
        self.commit();
        Ok(id)
    }

    fn columns_of(map: &LoroMap) -> Option<LoroList> {
        match map.get("columns")? {
            ValueOrContainer::Container(Container::List(columns)) => Some(columns),
            _ => None,
        }
    }

    fn string_of(map: &LoroMap, key: &str) -> String {
        match map.get(key) {
            Some(ValueOrContainer::Value(LoroValue::String(value))) => value.to_string(),
            _ => String::new(),
        }
    }

    /// As colunas (sempre `width`) e a visão de uma tabela.
    pub(super) fn read_setup(map: &LoroMap, width: usize) -> TableSetup {
        let mut columns: Vec<Column> = Vec::new();
        if let Some(list) = Self::columns_of(map) {
            for c in 0..list.len() {
                columns.push(match list.get(c) {
                    Some(ValueOrContainer::Container(Container::Map(column))) => Column {
                        id: Self::string_of(&column, "id"),
                        kind: ColumnKind::parse(&Self::string_of(&column, "type")),
                        options: Self::string_of(&column, "options")
                            .lines()
                            .map(str::to_string)
                            .collect(),
                        filter: Self::string_of(&column, "filter"),
                    },
                    _ => Column::default(),
                });
            }
        }
        columns.resize(width, Column::default());
        TableSetup {
            columns,
            view: TableView::parse(&Self::string_of(map, "view")),
            group: Self::string_of(map, "view_group"),
            date: Self::string_of(map, "view_date"),
            chart: ChartKind::parse(&Self::string_of(map, "view_chart")),
            label: Self::string_of(map, "view_label"),
            value: Self::string_of(map, "view_value"),
            sort: Self::string_of(map, "sort"),
            descending: matches!(
                map.get("sort_desc"),
                Some(ValueOrContainer::Value(LoroValue::Bool(true)))
            ),
        }
    }

    /// Grava só o que mudou de `old` para `new`.
    pub(super) fn write_setup(
        map: &LoroMap,
        old: &TableSetup,
        new: &TableSetup,
        width: usize,
    ) -> DocResult<()> {
        let list = match Self::columns_of(map) {
            Some(list) => list,
            None => map.insert_container("columns", LoroList::new())?,
        };
        if list.len() > width {
            list.delete(width, list.len() - width)?;
        }
        while list.len() < width {
            Self::insert_column_raw(&list, list.len())?;
        }
        for c in 0..width {
            let (Some(column), Some(ValueOrContainer::Container(Container::Map(map)))) =
                (new.columns.get(c), list.get(c))
            else {
                continue;
            };
            let put = |key: &str, value: String| -> DocResult<()> {
                if Self::string_of(&map, key) != value {
                    map.insert(key, value)?;
                }
                Ok(())
            };
            if !column.id.is_empty() {
                put("id", column.id.clone())?;
            }
            put("type", column.kind.as_str().into())?;
            put("options", column.options.join("\n"))?;
            put("filter", column.filter.clone())?;
        }
        for (key, before, after) in [
            ("view", old.view.as_str(), new.view.as_str()),
            ("view_group", &old.group, &new.group),
            ("view_date", &old.date, &new.date),
            ("view_chart", old.chart.as_str(), new.chart.as_str()),
            ("view_label", &old.label, &new.label),
            ("view_value", &old.value, &new.value),
            ("sort", &old.sort, &new.sort),
        ] {
            if before != after {
                map.insert(key, after)?;
            }
        }
        if old.descending != new.descending {
            map.insert("sort_desc", new.descending)?;
        }
        Ok(())
    }

    fn insert_column_raw(list: &LoroList, at: usize) -> DocResult<()> {
        let map = list.insert_container(at.min(list.len()), LoroMap::new())?;
        map.insert("id", Uuid::now_v7().to_string())?;
        Ok(())
    }

    /// Muda as colunas, o filtro, a ordem ou a visão. Dentro de `change` toda
    /// coluna já tem id.
    pub fn update_table(
        &mut self,
        id: BlockId,
        change: impl FnOnce(&mut TableSetup),
    ) -> DocResult<()> {
        let (_, map) = self.map_of(id)?;
        let block = Self::read(&map).ok_or(DocError::BlockNotFound(id))?;
        let width = block.cells.first().map_or(1, Vec::len);
        Self::write_setup(&map, &block.table, &block.table, width)?;
        let old = Self::read_setup(&map, width);
        let mut new = old.clone();
        change(&mut new);
        Self::write_setup(&map, &old, &new, width)?;
        self.commit();
        Ok(())
    }

    /// Troca o tipo da coluna `c` e passa as células para o formato dele.
    pub fn set_column_kind(&mut self, id: BlockId, c: usize, kind: ColumnKind) -> DocResult<()> {
        let cells = self.block(id).ok_or(DocError::BlockNotFound(id))?.cells;
        for (r, row) in cells.iter().enumerate().skip(1) {
            if let Some(text) = row.get(c) {
                self.set_cell(id, r, c, &kind.normalize(text))?;
            }
        }
        let options = TableSetup {
            columns: vec![Column::default(); c + 1],
            ..Default::default()
        }
        .options(
            &self.block(id).map(|block| block.cells).unwrap_or_default(),
            c,
        );
        self.update_table(id, |setup| {
            if let Some(column) = setup.columns.get_mut(c) {
                column.kind = kind;
                // O filtro de um tipo não serve para outro.
                column.filter.clear();
                if kind == ColumnKind::Select && column.options.is_empty() {
                    column.options = options;
                }
            }
        })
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
        if let Some(columns) = Self::columns_of(&self.map_of(id)?.1) {
            Self::insert_column_raw(&columns, at)?;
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
        if Self::row_at(&rows, 0).is_some_and(|row| row.len() > 1 && c < row.len())
            && let Some(columns) = Self::columns_of(&self.map_of(id)?.1)
            && c < columns.len()
        {
            columns.delete(c, 1)?;
        }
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
