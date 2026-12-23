//! Um fluxograma como passos e ligações, para editar sem escrever Mermaid. O
//! documento continua guardando só o código: [`Flow::parse`] lê, a pessoa muda,
//! e [`Flow::source`] escreve de volta.

use std::panic::{AssertUnwindSafe, catch_unwind};

use mermaid_rs_renderer::{DiagramKind, Direction, EdgeStyle, NodeShape, parse_mermaid_strict};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlowDirection {
    Right,
    Down,
    Left,
    Up,
}

impl FlowDirection {
    pub const ALL: [FlowDirection; 4] = [
        FlowDirection::Right,
        FlowDirection::Down,
        FlowDirection::Left,
        FlowDirection::Up,
    ];

    fn code(self) -> &'static str {
        match self {
            FlowDirection::Right => "LR",
            FlowDirection::Down => "TD",
            FlowDirection::Left => "RL",
            FlowDirection::Up => "BT",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            FlowDirection::Right => "→",
            FlowDirection::Down => "↓",
            FlowDirection::Left => "←",
            FlowDirection::Up => "↑",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlowShape {
    Step,
    Rounded,
    Pill,
    Decision,
    Circle,
    Database,
    Hexagon,
    Data,
    Subroutine,
}

impl FlowShape {
    pub const ALL: [FlowShape; 9] = [
        FlowShape::Step,
        FlowShape::Rounded,
        FlowShape::Pill,
        FlowShape::Decision,
        FlowShape::Circle,
        FlowShape::Database,
        FlowShape::Hexagon,
        FlowShape::Data,
        FlowShape::Subroutine,
    ];

    fn delimiters(self) -> (&'static str, &'static str) {
        match self {
            FlowShape::Step => ("[", "]"),
            FlowShape::Rounded => ("(", ")"),
            FlowShape::Pill => ("([", "])"),
            FlowShape::Decision => ("{", "}"),
            FlowShape::Circle => ("((", "))"),
            FlowShape::Database => ("[(", ")]"),
            FlowShape::Hexagon => ("{{", "}}"),
            FlowShape::Data => ("[/", "/]"),
            FlowShape::Subroutine => ("[[", "]]"),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            FlowShape::Step => "Passo",
            FlowShape::Rounded => "Arredondado",
            FlowShape::Pill => "Início/fim",
            FlowShape::Decision => "Decisão",
            FlowShape::Circle => "Círculo",
            FlowShape::Database => "Banco",
            FlowShape::Hexagon => "Preparo",
            FlowShape::Data => "Dados",
            FlowShape::Subroutine => "Sub-rotina",
        }
    }

    fn from_mermaid(shape: NodeShape) -> Option<Self> {
        Some(match shape {
            NodeShape::Rectangle => FlowShape::Step,
            NodeShape::RoundRect => FlowShape::Rounded,
            NodeShape::Stadium => FlowShape::Pill,
            NodeShape::Diamond => FlowShape::Decision,
            // O parser lê `((texto))` como círculo duplo.
            NodeShape::Circle | NodeShape::DoubleCircle => FlowShape::Circle,
            NodeShape::Cylinder => FlowShape::Database,
            NodeShape::Hexagon => FlowShape::Hexagon,
            NodeShape::Parallelogram => FlowShape::Data,
            NodeShape::Subroutine => FlowShape::Subroutine,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlowLine {
    Solid,
    Dotted,
    Thick,
}

impl FlowLine {
    pub const ALL: [FlowLine; 3] = [FlowLine::Solid, FlowLine::Dotted, FlowLine::Thick];

    pub fn label(self) -> &'static str {
        match self {
            FlowLine::Solid => "Normal",
            FlowLine::Dotted => "Tracejada",
            FlowLine::Thick => "Grossa",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowNode {
    pub id: String,
    pub label: String,
    pub shape: FlowShape,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowEdge {
    pub from: String,
    pub to: String,
    pub label: String,
    pub line: FlowLine,
    pub arrow: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flow {
    pub direction: FlowDirection,
    pub nodes: Vec<FlowNode>,
    pub edges: Vec<FlowEdge>,
}

/// O código é de um fluxograma (mesmo um que [`Flow::parse`] não aceite).
pub fn is_flowchart(source: &str) -> bool {
    source
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with("%%"))
        .and_then(|line| line.split([' ', ';']).next())
        .is_some_and(|word| matches!(word, "flowchart" | "graph"))
}

impl Flow {
    /// Lê um fluxograma. `None` se não for um, ou se usar algo que o editor
    /// visual perderia ao escrever de volta (grupos, estilos, comentários…).
    pub fn parse(source: &str) -> Option<Self> {
        let lossy = ["%%", ":::", "((("];
        if !is_flowchart(source) || lossy.iter().any(|mark| source.contains(mark)) {
            return None;
        }
        let flow = Self::read(source)?;
        // A garantia de que nada se perde: escrever e ler dá no mesmo.
        (Self::read(&flow.source())? == flow).then_some(flow)
    }

    fn read(source: &str) -> Option<Self> {
        let graph = catch_unwind(AssertUnwindSafe(|| parse_mermaid_strict(source).ok()))
            .ok()
            .flatten()?
            .graph;
        let styled = !graph.subgraphs.is_empty()
            || !graph.class_defs.is_empty()
            || !graph.node_classes.is_empty()
            || !graph.node_styles.is_empty()
            || !graph.node_links.is_empty()
            || !graph.edge_styles.is_empty()
            || graph.edge_style_default.is_some();
        if graph.kind != DiagramKind::Flowchart || styled {
            return None;
        }
        let mut nodes = Vec::with_capacity(graph.nodes.len());
        for (id, node) in &graph.nodes {
            let order = graph.node_order.get(id).copied().unwrap_or(usize::MAX);
            nodes.push((
                order,
                FlowNode {
                    id: id.clone(),
                    label: node.label.clone(),
                    shape: FlowShape::from_mermaid(node.shape)?,
                },
            ));
        }
        nodes.sort_by_key(|(order, _)| *order);
        let mut edges = Vec::with_capacity(graph.edges.len());
        for edge in graph.edges {
            if edge.arrow_start
                || edge.start_decoration.is_some()
                || edge.end_decoration.is_some()
                || edge.start_label.is_some()
                || edge.end_label.is_some()
            {
                return None;
            }
            edges.push(FlowEdge {
                from: edge.from,
                to: edge.to,
                label: unquote(&edge.label.unwrap_or_default()).to_string(),
                line: match edge.style {
                    EdgeStyle::Solid => FlowLine::Solid,
                    EdgeStyle::Dotted => FlowLine::Dotted,
                    EdgeStyle::Thick => FlowLine::Thick,
                },
                arrow: edge.arrow_end,
            });
        }
        Some(Self {
            direction: match graph.direction {
                Direction::LeftRight => FlowDirection::Right,
                Direction::TopDown => FlowDirection::Down,
                Direction::RightLeft => FlowDirection::Left,
                Direction::BottomTop => FlowDirection::Up,
            },
            nodes: nodes.into_iter().map(|(_, node)| node).collect(),
            edges,
        })
    }

    /// O fluxograma em Mermaid.
    pub fn source(&self) -> String {
        let mut out = format!("flowchart {}", self.direction.code());
        for node in &self.nodes {
            let (open, close) = node.shape.delimiters();
            out.push_str(&format!(
                "\n    {}{open}{}{close}",
                node.id,
                quoted(&node.label)
            ));
        }
        for edge in &self.edges {
            let line = match (edge.line, edge.arrow) {
                (FlowLine::Solid, true) => "-->",
                (FlowLine::Solid, false) => "---",
                (FlowLine::Dotted, true) => "-.->",
                (FlowLine::Dotted, false) => "-.-",
                (FlowLine::Thick, true) => "==>",
                (FlowLine::Thick, false) => "===",
            };
            let label = if edge.label.is_empty() {
                String::new()
            } else {
                format!("|{}|", quoted(&edge.label))
            };
            out.push_str(&format!("\n    {} {line}{label} {}", edge.from, edge.to));
        }
        out
    }

    pub fn node(&self, id: &str) -> Option<&FlowNode> {
        self.nodes.iter().find(|node| node.id == id)
    }

    pub fn node_mut(&mut self, id: &str) -> Option<&mut FlowNode> {
        self.nodes.iter_mut().find(|node| node.id == id)
    }

    fn new_id(&self) -> String {
        ('A'..='Z')
            .map(String::from)
            .chain((1..).map(|number| format!("N{number}")))
            .find(|id| self.node(id).is_none())
            .expect("a sequência de nomes não acaba")
    }

    /// Um passo novo, ligado a `after` se houver. Devolve o id dele.
    pub fn add_node(&mut self, after: Option<&str>) -> String {
        let id = self.new_id();
        self.nodes.push(FlowNode {
            id: id.clone(),
            label: "Novo passo".into(),
            shape: FlowShape::Step,
        });
        if let Some(after) = after {
            self.connect(after, &id);
        }
        id
    }

    /// Liga dois passos. Devolve a posição da ligação, nova ou a que já havia.
    pub fn connect(&mut self, from: &str, to: &str) -> usize {
        if let Some(at) = self
            .edges
            .iter()
            .position(|edge| edge.from == from && edge.to == to)
        {
            return at;
        }
        self.edges.push(FlowEdge {
            from: from.into(),
            to: to.into(),
            label: String::new(),
            line: FlowLine::Solid,
            arrow: true,
        });
        self.edges.len() - 1
    }

    /// Tira o passo e as ligações dele. O último passo fica.
    pub fn remove_node(&mut self, id: &str) {
        if self.nodes.len() > 1 {
            self.nodes.retain(|node| node.id != id);
            self.edges.retain(|edge| edge.from != id && edge.to != id);
        }
    }
}

/// O texto de um passo ou ligação: entre aspas quando tem sinais que o Mermaid
/// leria como código. As aspas do próprio texto viram simples.
fn quoted(text: &str) -> String {
    let text = text.replace('"', "'").replace(['\n', '\r'], " ");
    let text = text.trim();
    let simple = |c: char| c.is_alphanumeric() || " .,?!+-_ºª".contains(c);
    // "end" sozinho é uma palavra do Mermaid.
    if text.is_empty() {
        "\" \"".into()
    } else if text.chars().all(simple) && !text.contains("--") && !text.contains("end") {
        text.into()
    } else {
        format!("\"{text}\"")
    }
}

/// O parser deixa as aspas nos rótulos das ligações.
pub(crate) fn unquote(text: &str) -> &str {
    text.trim()
        .strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'))
        .unwrap_or(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EXAMPLE, Palette, SEQUENCE, render};

    #[test]
    fn reads_the_example_and_writes_it_back() {
        let flow = Flow::parse(EXAMPLE).unwrap();
        assert_eq!(flow.direction, FlowDirection::Right);
        let ids: Vec<&str> = flow.nodes.iter().map(|node| node.id.as_str()).collect();
        assert_eq!(ids, ["A", "B", "C", "D"]);
        assert_eq!(flow.nodes[1].label, "Decisão");
        assert_eq!(flow.nodes[1].shape, FlowShape::Decision);
        assert_eq!(flow.edges[1].label, "Sim");
        assert_eq!(Flow::parse(&flow.source()), Some(flow));
    }

    #[test]
    fn every_shape_and_line_survives() {
        let mut flow = Flow::parse("flowchart TD\n  A[um]").unwrap();
        for shape in FlowShape::ALL {
            let id = flow.add_node(Some("A"));
            let node = flow.node_mut(&id).unwrap();
            node.shape = shape;
            node.label = format!("({}) [a] | {{b}}; c > d", shape.label());
        }
        for (at, line) in FlowLine::ALL.into_iter().enumerate() {
            flow.edges[at].line = line;
            flow.edges[at].label = "se (x > 1)".into();
            flow.edges[at + 3].line = line;
            flow.edges[at + 3].arrow = false;
        }
        assert_eq!(
            Flow::parse(&flow.source()),
            Some(flow.clone()),
            "{}",
            flow.source()
        );
        render(&flow.source(), Palette::Dark).unwrap();
    }

    #[test]
    fn refuses_what_it_would_lose() {
        for source in [
            SEQUENCE,
            "",
            "flowchart LR\n  subgraph um\n  A --> B\n  end",
            "flowchart LR\n  A --> B\n  style A fill:#f00",
            "flowchart LR\n  %% nota\n  A --> B",
            "flowchart LR\n  A <--> B",
        ] {
            assert_eq!(Flow::parse(source), None, "{source}");
        }
        assert!(is_flowchart("graph TD; A-->B"));
        assert!(!is_flowchart(SEQUENCE));
    }

    #[test]
    fn edits_steps_and_links() {
        let mut flow = Flow::parse(EXAMPLE).unwrap();
        let new = flow.add_node(Some("C"));
        assert_eq!(new, "E");
        assert_eq!(flow.edges.last().unwrap().from, "C");
        assert_eq!(flow.connect("C", "E"), flow.edges.len() - 1, "sem repetir");
        flow.remove_node("B");
        assert_eq!(flow.edges.len(), 1, "as ligações dele saem junto");
        for id in ["A", "C", "D", "E"] {
            flow.remove_node(id);
        }
        assert_eq!(flow.nodes.len(), 1, "sobra um passo");
        flow.nodes[0].label = "diz \"oi\"".into();
        let read = Flow::parse(&flow.source()).unwrap();
        assert_eq!(read.nodes[0].label, "diz 'oi'");
    }
}
