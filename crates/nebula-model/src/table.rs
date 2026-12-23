//! O que uma tabela tem além do texto das células: o tipo de cada coluna, o
//! filtro e a ordem das linhas, e o jeito de mostrar (tabela, quadro,
//! calendário ou gráfico).
//!
//! As células continuam sendo texto. O tipo diz como ler esse texto: datas em
//! `aaaa-mm-dd`, caixas marcadas como `x`, números como a pessoa escreveu. Assim
//! uma tabela funciona em versões antigas do app e em Markdown, e trocar o tipo
//! de uma coluna não perde o que estava escrito.

use std::cmp::Ordering;

use serde::{Deserialize, Serialize};

use crate::{date::Date, fuzzy::fold};

/// O texto de uma caixa marcada.
pub const CHECKED: &str = "x";
/// Grupos que um gráfico de barras ou de pizza mostra; o resto vira "Outros".
const MAX_CHART_GROUPS: usize = 20;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColumnKind {
    #[default]
    Text,
    Number,
    Select,
    Date,
    Checkbox,
}

impl ColumnKind {
    pub const ALL: [ColumnKind; 5] = [
        ColumnKind::Text,
        ColumnKind::Number,
        ColumnKind::Select,
        ColumnKind::Date,
        ColumnKind::Checkbox,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ColumnKind::Text => "text",
            ColumnKind::Number => "number",
            ColumnKind::Select => "select",
            ColumnKind::Date => "date",
            ColumnKind::Checkbox => "checkbox",
        }
    }

    /// Tipos desconhecidos (de uma versão mais nova) são mostrados como texto.
    pub fn parse(text: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == text)
            .unwrap_or_default()
    }

    pub fn label(self) -> &'static str {
        match self {
            ColumnKind::Text => "Texto",
            ColumnKind::Number => "Número",
            ColumnKind::Select => "Seleção",
            ColumnKind::Date => "Data",
            ColumnKind::Checkbox => "Caixa de marcar",
        }
    }

    pub fn glyph(self) -> &'static str {
        match self {
            ColumnKind::Text => "T",
            ColumnKind::Number => "#",
            ColumnKind::Select => "◉",
            ColumnKind::Date => "▦",
            ColumnKind::Checkbox => "☑",
        }
    }

    /// O texto de uma célula, no formato deste tipo. O que não dá para ler
    /// fica como estava.
    pub fn normalize(self, text: &str) -> String {
        match self {
            ColumnKind::Date => Date::parse(text).map_or_else(|| text.to_string(), Date::iso),
            ColumnKind::Checkbox if is_checked(text) => CHECKED.into(),
            ColumnKind::Checkbox => String::new(),
            ColumnKind::Select => text.split_whitespace().collect::<Vec<_>>().join(" "),
            ColumnKind::Text | ColumnKind::Number => text.to_string(),
        }
    }

    /// Como mostrar o texto de uma célula deste tipo.
    pub fn display(self, text: &str) -> String {
        match self {
            ColumnKind::Date => Date::parse(text).map_or_else(|| text.into(), |d| d.to_string()),
            ColumnKind::Checkbox if is_checked(text) => "☑".into(),
            ColumnKind::Checkbox => "☐".into(),
            _ => text.to_string(),
        }
    }
}

/// A caixa está marcada. Aceita também o que se escreve à mão ou vem de CSV.
pub fn is_checked(text: &str) -> bool {
    matches!(
        fold(text.trim()).as_str(),
        "x" | "[x]" | "sim" | "yes" | "true" | "verdadeiro" | "1" | "✓" | "✅" | "☑"
    )
}

/// `1234.5`, `1.234,50`, `R$ 10` ou `15%` como número.
pub fn parse_number(text: &str) -> Option<f64> {
    let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let (negative, text) = match text.strip_prefix('-') {
        Some(rest) => (true, rest.to_string()),
        None => (false, text),
    };
    let text = ["R$", "US$", "$", "€", "£"]
        .iter()
        .find_map(|symbol| text.strip_prefix(symbol))
        .unwrap_or(&text);
    let text = text.strip_suffix('%').unwrap_or(text);
    if !text.contains(|c: char| c.is_ascii_digit()) {
        return None;
    }
    // O último separador é o dos decimais, menos quando o ponto se repete.
    let decimal = match (text.rfind(','), text.rfind('.')) {
        (Some(comma), Some(dot)) if comma > dot => Some(','),
        (Some(_), Some(_)) => Some('.'),
        (Some(_), None) => Some(','),
        (None, Some(_)) if text.matches('.').count() == 1 => Some('.'),
        _ => None,
    };
    let clean: String = text
        .chars()
        .filter(|c| !matches!(c, ',' | '.') || Some(*c) == decimal)
        .map(|c| if c == ',' { '.' } else { c })
        .collect();
    if !clean.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return None;
    }
    let value: f64 = clean.parse().ok()?;
    Some(if negative { -value } else { value })
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Column {
    /// Estável quando outras colunas entram ou saem. Vazio numa tabela que
    /// ainda só tem texto.
    pub id: String,
    pub kind: ColumnKind,
    /// Seleção: as opções, na ordem em que aparecem.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// Só as linhas que passam aparecem; ver [`Column::accepts`].
    #[serde(skip_serializing_if = "String::is_empty")]
    pub filter: String,
}

impl Column {
    /// A célula passa pelo filtro da coluna. Texto, número e data: um trecho,
    /// ou uma comparação (`>10`, `<=31/12/2026`). Seleção: ver
    /// [`Column::filter_values`]. Caixa: `x` só as marcadas, `-` só as outras.
    pub fn accepts(&self, text: &str) -> bool {
        if self.filter.is_empty() {
            return true;
        }
        match self.kind {
            ColumnKind::Select => self.filter_values().any(|value| value == text.trim()),
            ColumnKind::Checkbox => is_checked(text) == (self.filter == CHECKED),
            kind => {
                let filter = self.filter.trim();
                if let Some((accepted, wanted)) = comparison(filter) {
                    if wanted.is_empty() {
                        // A pessoa ainda está digitando o valor.
                        return true;
                    }
                    let ordering = match kind {
                        ColumnKind::Date => Date::parse(text)
                            .zip(Date::parse(wanted))
                            .map(|(a, b)| a.cmp(&b)),
                        ColumnKind::Number => parse_number(text)
                            .zip(parse_number(wanted))
                            .and_then(|(a, b)| a.partial_cmp(&b)),
                        _ => Some(fold(text.trim()).cmp(&fold(wanted))),
                    };
                    return ordering.is_some_and(|ordering| accepted.contains(&ordering));
                }
                fold(&kind.display(text)).contains(&fold(filter))
            }
        }
    }

    /// Seleção: os valores que passam pelo filtro (`""` é "sem valor").
    pub fn filter_values(&self) -> impl Iterator<Item = &str> {
        self.filter
            .split_inclusive('\n')
            .map(|value| value.trim_end_matches('\n'))
    }

    /// Seleção: põe ou tira `value` do filtro.
    pub fn toggle_filter_value(&mut self, value: &str) {
        let mut values: Vec<String> = self.filter_values().map(str::to_string).collect();
        match values.iter().position(|other| other == value) {
            Some(at) => {
                values.remove(at);
            }
            None => values.push(value.to_string()),
        }
        self.filter = values.iter().map(|value| format!("{value}\n")).collect();
    }
}

/// `>=10` como as ordens aceitas e o valor.
fn comparison(filter: &str) -> Option<(&'static [Ordering], &str)> {
    use Ordering::*;
    const OPERATORS: [(&str, &[Ordering]); 5] = [
        (">=", &[Greater, Equal]),
        ("<=", &[Less, Equal]),
        (">", &[Greater]),
        ("<", &[Less]),
        ("=", &[Equal]),
    ];
    OPERATORS.iter().find_map(|(operator, accepted)| {
        filter
            .strip_prefix(operator)
            .map(|rest| (*accepted, rest.trim()))
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TableView {
    #[default]
    Table,
    /// Kanban: uma coluna para cada valor de uma seleção.
    Board,
    Calendar,
    Chart,
}

impl TableView {
    pub const ALL: [TableView; 4] = [
        TableView::Table,
        TableView::Board,
        TableView::Calendar,
        TableView::Chart,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            TableView::Table => "table",
            TableView::Board => "board",
            TableView::Calendar => "calendar",
            TableView::Chart => "chart",
        }
    }

    pub fn parse(text: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|view| view.as_str() == text)
            .unwrap_or_default()
    }

    pub fn label(self) -> &'static str {
        match self {
            TableView::Table => "Tabela",
            TableView::Board => "Quadro",
            TableView::Calendar => "Calendário",
            TableView::Chart => "Gráfico",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChartKind {
    #[default]
    Bar,
    Line,
    Pie,
}

impl ChartKind {
    pub const ALL: [ChartKind; 3] = [ChartKind::Bar, ChartKind::Line, ChartKind::Pie];

    pub fn as_str(self) -> &'static str {
        match self {
            ChartKind::Bar => "bar",
            ChartKind::Line => "line",
            ChartKind::Pie => "pie",
        }
    }

    pub fn parse(text: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == text)
            .unwrap_or_default()
    }

    pub fn label(self) -> &'static str {
        match self {
            ChartKind::Bar => "Barras",
            ChartKind::Line => "Linha",
            ChartKind::Pie => "Pizza",
        }
    }
}

/// As colunas de uma tabela e o jeito de mostrá-la. As colunas escolhidas para
/// cada visão são guardadas pelo id; uma que sumiu ou mudou de tipo dá lugar à
/// primeira que serve.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TableSetup {
    pub columns: Vec<Column>,
    pub view: TableView,
    /// Quadro: a coluna que separa os cartões.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub group: String,
    /// Calendário: a coluna da data.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub date: String,
    pub chart: ChartKind,
    /// Gráfico: a coluna dos rótulos.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// Gráfico: a coluna somada; vazio conta as linhas.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub value: String,
    /// A coluna que ordena as linhas; vazio deixa a ordem da tabela.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sort: String,
    pub descending: bool,
}

impl TableSetup {
    /// Uma tabela só de texto, sem filtro nem ordem.
    pub fn is_plain(&self) -> bool {
        self.view == TableView::Table
            && self.sort.is_empty()
            && self
                .columns
                .iter()
                .all(|column| column.kind == ColumnKind::Text && column.filter.is_empty())
    }

    pub fn kind(&self, c: usize) -> ColumnKind {
        self.columns.get(c).map_or(ColumnKind::Text, |c| c.kind)
    }

    fn index_of(&self, id: &str) -> Option<usize> {
        if id.is_empty() {
            return None;
        }
        self.columns.iter().position(|column| column.id == id)
    }

    fn choose(&self, id: &str, candidates: Vec<usize>) -> Option<usize> {
        self.index_of(id)
            .filter(|c| candidates.contains(c))
            .or(candidates.first().copied())
    }

    fn of_kind(&self, kinds: &[ColumnKind]) -> Vec<usize> {
        (0..self.columns.len())
            .filter(|c| kinds.contains(&self.kind(*c)))
            .collect()
    }

    /// As colunas que podem separar um quadro.
    pub fn group_candidates(&self) -> Vec<usize> {
        self.of_kind(&[ColumnKind::Select, ColumnKind::Checkbox])
    }

    pub fn group_column(&self) -> Option<usize> {
        let selects = self.of_kind(&[ColumnKind::Select]);
        self.index_of(&self.group)
            .filter(|c| self.group_candidates().contains(c))
            .or(selects.first().copied())
            .or(self.group_candidates().first().copied())
    }

    pub fn date_candidates(&self) -> Vec<usize> {
        self.of_kind(&[ColumnKind::Date])
    }

    pub fn date_column(&self) -> Option<usize> {
        self.choose(&self.date, self.date_candidates())
    }

    pub fn label_candidates(&self) -> Vec<usize> {
        (0..self.columns.len()).collect()
    }

    pub fn label_column(&self) -> usize {
        self.choose(&self.label, self.label_candidates())
            .unwrap_or(0)
    }

    pub fn value_candidates(&self) -> Vec<usize> {
        self.of_kind(&[ColumnKind::Number])
    }

    /// A coluna somada no gráfico; `None` conta as linhas.
    pub fn value_column(&self) -> Option<usize> {
        self.index_of(&self.value)
            .filter(|c| self.kind(*c) == ColumnKind::Number)
    }

    pub fn sort_column(&self) -> Option<usize> {
        self.index_of(&self.sort)
    }

    pub fn has_filter(&self) -> bool {
        self.columns.iter().any(|column| !column.filter.is_empty())
    }

    /// As opções de uma seleção: as guardadas e as que só estão nas células.
    pub fn options(&self, cells: &[Vec<String>], c: usize) -> Vec<String> {
        let mut options = self
            .columns
            .get(c)
            .map(|column| column.options.clone())
            .unwrap_or_default();
        for row in cells.iter().skip(1) {
            let value = row.get(c).map_or("", |value| value.trim());
            if !value.is_empty() && !options.iter().any(|option| option == value) {
                options.push(value.to_string());
            }
        }
        options
    }

    /// As linhas que aparecem (sem o cabeçalho, que é a linha 0), filtradas e
    /// em ordem. Células vazias ficam no fim nos dois sentidos.
    pub fn visible_rows(&self, cells: &[Vec<String>]) -> Vec<usize> {
        let cell = |r: usize, c: usize| cells[r].get(c).map_or("", String::as_str);
        let mut rows: Vec<usize> = (1..cells.len())
            .filter(|r| {
                self.columns
                    .iter()
                    .enumerate()
                    .all(|(c, column)| column.accepts(cell(*r, c)))
            })
            .collect();
        let Some(c) = self.sort_column() else {
            return rows;
        };
        let options = self.options(cells, c);
        let kind = self.kind(c);
        rows.sort_by(|a, b| {
            let (a, b) = (cell(*a, c).trim(), cell(*b, c).trim());
            if kind == ColumnKind::Checkbox {
                let ordering = is_checked(a).cmp(&is_checked(b));
                return if self.descending {
                    ordering.reverse()
                } else {
                    ordering
                };
            }
            // `None` é o que não dá para comparar: vazio, ou texto numa coluna de números.
            fn compare<T>(
                a: Option<T>,
                b: Option<T>,
                descending: bool,
                order: impl Fn(&T, &T) -> Ordering,
            ) -> Ordering {
                match (a, b) {
                    (Some(a), Some(b)) if descending => order(&b, &a),
                    (Some(a), Some(b)) => order(&a, &b),
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    (None, None) => Ordering::Equal,
                }
            }
            match kind {
                ColumnKind::Number => compare(
                    parse_number(a),
                    parse_number(b),
                    self.descending,
                    f64::total_cmp,
                ),
                ColumnKind::Date => {
                    compare(Date::parse(a), Date::parse(b), self.descending, Date::cmp)
                }
                ColumnKind::Select => {
                    let place = |value: &str| options.iter().position(|option| option == value);
                    compare(place(a), place(b), self.descending, usize::cmp)
                }
                _ => {
                    let text = |value: &str| (!value.is_empty()).then(|| fold(value));
                    compare(text(a), text(b), self.descending, String::cmp)
                }
            }
        });
        rows
    }

    /// Os pontos do gráfico: um por valor da coluna dos rótulos, com a soma da
    /// coluna escolhida ou a contagem de linhas.
    pub fn chart_points(&self, cells: &[Vec<String>]) -> Vec<(String, f64)> {
        let label = self.label_column();
        let kind = self.kind(label);
        let value = self.value_column();
        let mut points: Vec<(String, f64)> = Vec::new();
        for r in self.visible_rows(cells) {
            let cell = |c: usize| cells[r].get(c).map_or("", |text| text.trim());
            if cells[r].iter().all(|text| text.trim().is_empty()) {
                continue;
            }
            let amount = match value {
                Some(c) => match parse_number(cell(c)) {
                    Some(number) => number,
                    None => continue,
                },
                None => 1.,
            };
            let key = match kind {
                ColumnKind::Checkbox => ColumnKind::Checkbox.normalize(cell(label)),
                _ => cell(label).to_string(),
            };
            match points.iter_mut().find(|(other, _)| *other == key) {
                Some((_, total)) => *total += amount,
                None => points.push((key, amount)),
            }
        }
        match kind {
            ColumnKind::Date => points.sort_by_key(|(key, _)| {
                let date = Date::parse(key);
                (date.is_none(), date)
            }),
            ColumnKind::Select => {
                let options = self.options(cells, label);
                points.sort_by_key(|(key, _)| {
                    options
                        .iter()
                        .position(|option| option == key)
                        .unwrap_or(usize::MAX)
                });
            }
            _ => {}
        }
        if self.chart != ChartKind::Line && points.len() > MAX_CHART_GROUPS {
            let rest: f64 = points
                .drain(MAX_CHART_GROUPS - 1..)
                .map(|(_, amount)| amount)
                .sum();
            points.push(("Outros".into(), rest));
        }
        for (key, _) in &mut points {
            *key = match kind {
                ColumnKind::Checkbox if key.is_empty() => "Não marcado".into(),
                ColumnKind::Checkbox => "Marcado".into(),
                _ if key.is_empty() => "Sem valor".into(),
                kind => kind.display(key),
            };
        }
        points
    }

    /// As células e as colunas de uma tabela nova que já começa em `view`.
    pub fn preset(view: TableView) -> (Vec<Vec<String>>, TableSetup) {
        let column = |id: &str, kind: ColumnKind, options: &[&str]| Column {
            id: id.into(),
            kind,
            options: options.iter().map(|option| option.to_string()).collect(),
            filter: String::new(),
        };
        let grid = |rows: &[&[&str]]| {
            rows.iter()
                .map(|row| row.iter().map(|cell| cell.to_string()).collect())
                .collect()
        };
        let (cells, columns) = match view {
            TableView::Table => (vec![vec![String::new(); 3]; 3], vec![Column::default(); 3]),
            TableView::Board => (
                grid(&[&["Nome", "Status", "Prazo"]]),
                vec![
                    column("nome", ColumnKind::Text, &[]),
                    column("status", ColumnKind::Select, &STATUS),
                    column("prazo", ColumnKind::Date, &[]),
                ],
            ),
            TableView::Calendar => (
                grid(&[&["Nome", "Data"]]),
                vec![
                    column("nome", ColumnKind::Text, &[]),
                    column("data", ColumnKind::Date, &[]),
                ],
            ),
            TableView::Chart => (
                grid(&[
                    &["Item", "Valor"],
                    &["Janeiro", "12"],
                    &["Fevereiro", "19"],
                    &["Março", "15"],
                ]),
                vec![
                    column("item", ColumnKind::Text, &[]),
                    column("valor", ColumnKind::Number, &[]),
                ],
            ),
        };
        let setup = TableSetup {
            columns,
            view,
            value: if view == TableView::Chart {
                "valor".into()
            } else {
                String::new()
            },
            ..Default::default()
        };
        (cells, setup)
    }
}

/// As opções da coluna de status que um quadro cria.
pub const STATUS: [&str; 3] = ["A fazer", "Em andamento", "Feito"];

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(rows: &[&[&str]]) -> Vec<Vec<String>> {
        rows.iter()
            .map(|row| row.iter().map(|cell| cell.to_string()).collect())
            .collect()
    }

    fn setup(kinds: &[ColumnKind]) -> TableSetup {
        TableSetup {
            columns: kinds
                .iter()
                .enumerate()
                .map(|(c, kind)| Column {
                    id: format!("c{c}"),
                    kind: *kind,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn reads_numbers_written_by_people() {
        for (text, value) in [
            ("10", 10.),
            ("-3,5", -3.5),
            ("1.234,50", 1234.5),
            ("1,234.50", 1234.5),
            ("1.234.567", 1_234_567.),
            ("R$ 99,90", 99.9),
            ("15%", 15.),
            ("2.5", 2.5),
        ] {
            assert_eq!(parse_number(text), Some(value), "{text}");
        }
        for text in ["", "abc", "v1.2", "10 ou 12", "-", "."] {
            assert_eq!(parse_number(text), None, "{text}");
        }
    }

    #[test]
    fn changing_the_kind_keeps_what_it_cannot_read() {
        assert_eq!(ColumnKind::Date.normalize("22/12/2026"), "2026-12-22");
        assert_eq!(ColumnKind::Date.normalize("amanhã"), "amanhã");
        assert_eq!(ColumnKind::Checkbox.normalize("Sim"), "x");
        assert_eq!(ColumnKind::Checkbox.normalize("não"), "");
        assert_eq!(ColumnKind::Date.display("2026-12-22"), "22/12/2026");
    }

    #[test]
    fn sorts_by_the_kind_with_empty_cells_last() {
        let cells = grid(&[&["n"], &["10"], &[""], &["9"], &["100"]]);
        let mut table = setup(&[ColumnKind::Number]);
        assert_eq!(table.visible_rows(&cells), [1, 2, 3, 4]);
        table.sort = "c0".into();
        assert_eq!(table.visible_rows(&cells), [3, 1, 4, 2]);
        table.descending = true;
        assert_eq!(table.visible_rows(&cells), [4, 1, 3, 2]);
        table.columns[0].kind = ColumnKind::Text;
        table.descending = false;
        assert_eq!(table.visible_rows(&cells), [1, 4, 3, 2], "como texto");

        // Seleção segue a ordem das opções.
        let cells = grid(&[&["s"], &["Feito"], &["A fazer"], &["Outro"]]);
        let mut table = setup(&[ColumnKind::Select]);
        table.columns[0].options = vec!["A fazer".into(), "Feito".into()];
        table.sort = "c0".into();
        assert_eq!(table.visible_rows(&cells), [2, 1, 3]);
    }

    #[test]
    fn filters_by_text_comparison_and_choice() {
        let cells = grid(&[
            &["Nome", "Preço", "Status", "Data", "Pago"],
            &["Café", "12", "Feito", "2026-12-01", "x"],
            &["Chá", "8,50", "", "2027-01-10", ""],
            &["Bolo", "30", "A fazer", "", ""],
        ]);
        let mut table = setup(&[
            ColumnKind::Text,
            ColumnKind::Number,
            ColumnKind::Select,
            ColumnKind::Date,
            ColumnKind::Checkbox,
        ]);
        let mut rows = |c: usize, filter: &str| {
            for column in &mut table.columns {
                column.filter.clear();
            }
            table.columns[c].filter = filter.into();
            table.visible_rows(&cells)
        };
        assert_eq!(rows(0, "cha"), [2], "sem acento");
        assert_eq!(rows(0, "=café"), [1]);
        assert_eq!(rows(1, ">=12"), [1, 3]);
        assert_eq!(rows(1, "<10"), [2]);
        assert_eq!(rows(1, ">"), [1, 2, 3], "comparação ainda sem o valor");
        assert_eq!(rows(3, "12/2026"), [1]);
        assert_eq!(rows(3, ">31/12/2026"), [2]);
        assert_eq!(rows(4, "x"), [1]);
        assert_eq!(rows(4, "-"), [2, 3]);
        assert_eq!(rows(2, "Feito\n"), [1]);
        assert_eq!(rows(2, "\n"), [2], "sem valor");

        let mut column = Column::default();
        column.toggle_filter_value("");
        column.toggle_filter_value("Feito");
        assert_eq!(column.filter, "\nFeito\n");
        column.toggle_filter_value("");
        column.toggle_filter_value("Feito");
        assert_eq!(column.filter, "");
    }

    #[test]
    fn charts_count_or_sum_each_group() {
        let cells = grid(&[
            &["Status", "Horas", "Dia"],
            &["Feito", "2", "2026-12-02"],
            &["A fazer", "1,5", "2026-12-01"],
            &["Feito", "3", "2026-12-02"],
            &["", "?", ""],
            &["", "", ""],
        ]);
        let mut table = setup(&[ColumnKind::Select, ColumnKind::Number, ColumnKind::Date]);
        table.columns[0].options = vec!["A fazer".into(), "Feito".into()];
        let points = |table: &TableSetup| table.chart_points(&cells);
        assert_eq!(
            points(&table),
            [
                ("A fazer".into(), 1.),
                ("Feito".into(), 2.),
                ("Sem valor".into(), 1.)
            ]
        );
        table.value = "c1".into();
        assert_eq!(
            points(&table),
            [("A fazer".into(), 1.5), ("Feito".into(), 5.)]
        );
        table.label = "c2".into();
        assert_eq!(
            points(&table),
            [("01/12/2026".into(), 1.5), ("02/12/2026".into(), 5.)]
        );
    }

    #[test]
    fn views_fall_back_to_a_column_that_fits() {
        let mut table = setup(&[ColumnKind::Checkbox, ColumnKind::Select, ColumnKind::Text]);
        assert_eq!(table.group_column(), Some(1), "seleção antes de caixa");
        table.group = "c0".into();
        assert_eq!(table.group_column(), Some(0));
        table.group = "c2".into();
        assert_eq!(table.group_column(), Some(1), "texto não separa um quadro");
        assert_eq!(table.date_column(), None);
        assert_eq!(table.value_column(), None);
    }
}
