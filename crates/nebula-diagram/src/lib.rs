//! Diagramas Mermaid (fluxo, sequência, classes, estados, ER, Gantt…)
//! desenhados em SVG, sem navegador, e os gráficos das tabelas ([`chart`]). Um
//! fluxograma também pode ser editado como passos e ligações ([`Flow`]).

mod chart;
mod flow;

pub use chart::{Chart, chart, format_number};
pub use flow::{Flow, FlowDirection, FlowEdge, FlowLine, FlowNode, FlowShape, is_flowchart};

use std::panic::{AssertUnwindSafe, catch_unwind};

use anyhow::{Result, anyhow, bail};
use mermaid_rs_renderer::{
    DiagramKind, RenderOptions, Theme, compute_layout, measure_svg_dimensions,
    parse_mermaid_strict, render_svg,
};

/// A linguagem dos blocos de código que viram diagrama.
pub const LANGUAGE: &str = "mermaid";

/// Um diagrama maior que isto não é desenhado (o desenho fica lento).
const MAX_SOURCE: usize = 50_000;

/// O exemplo de um diagrama novo.
pub const EXAMPLE: &str =
    "flowchart LR\n    A[Início] --> B{Decisão}\n    B -->|Sim| C[Faz]\n    B -->|Não| D[Não faz]";

/// Exemplos dos outros tipos de diagrama.
pub const SEQUENCE: &str = "sequenceDiagram\n    participant P as Pessoa\n    participant A as API\n    participant B as Banco\n    P->>A: Faz o pedido\n    A->>B: Consulta\n    B-->>A: Dados\n    A-->>P: Resposta";
pub const DATABASE: &str = "erDiagram\n    CLIENTE ||--o{ PEDIDO : faz\n    PEDIDO ||--|{ ITEM : contem\n    CLIENTE {\n        int id PK\n        string nome\n    }\n    PEDIDO {\n        int id PK\n        int cliente_id FK\n        date data\n    }\n    ITEM {\n        int id PK\n        int quantidade\n    }";
pub const CLASSES: &str = "classDiagram\n    class Conta {\n        +String titular\n        +depositar(valor)\n    }\n    class Poupanca {\n        +render()\n    }\n    Conta <|-- Poupanca";
pub const STATES: &str = "stateDiagram-v2\n    [*] --> Rascunho\n    Rascunho --> Revisao: envia\n    Revisao --> Publicado: aprova\n    Revisao --> Recusado: recusa\n    Publicado --> [*]";
pub const TIMELINE: &str = "gantt\n    title Cronograma\n    dateFormat YYYY-MM-DD\n    section Planejamento\n    Escopo :a1, 2027-01-04, 5d\n    Design :a2, after a1, 7d\n    section Entrega\n    Desenvolvimento :b1, after a2, 14d\n    Testes :b2, after b1, 5d";
pub const MINDMAP: &str = "mindmap\n  root((Projeto))\n    Ideias\n      Pesquisa\n      Referencias\n    Tarefas\n      Agora\n      Depois\n    Riscos";

/// Um diagrama pronto.
#[derive(Clone, Debug, PartialEq)]
pub struct Diagram {
    pub svg: String,
    pub width: f32,
    pub height: f32,
    /// Fluxograma: onde cada passo ficou no desenho.
    pub nodes: Vec<NodeBox>,
    /// Fluxograma: o meio de cada ligação, na ordem do código.
    pub edges: Vec<(f32, f32)>,
}

/// O retângulo de um passo no desenho.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeBox {
    pub id: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// As cores do desenho.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Palette {
    /// Para o tema escuro do app.
    Dark,
    /// Para páginas exportadas e impressas.
    Light,
}

fn theme(palette: Palette) -> Theme {
    let mut theme = Theme::modern();
    theme.font_family = "Inter, Helvetica, Arial, sans-serif".into();
    if palette == Palette::Dark {
        let mut set = |field: fn(&mut Theme) -> &mut String, value: &str| {
            *field(&mut theme) = value.to_string();
        };
        set(|t| &mut t.background, "transparent");
        set(|t| &mut t.primary_color, "#26263a");
        set(|t| &mut t.primary_text_color, "#ececf4");
        set(|t| &mut t.primary_border_color, "#8b7cf6");
        set(|t| &mut t.line_color, "#9a9ab0");
        set(|t| &mut t.secondary_color, "#1f2a3d");
        set(|t| &mut t.tertiary_color, "#1b1b28");
        set(|t| &mut t.text_color, "#ececf4");
        set(|t| &mut t.edge_label_background, "#1b1b28");
        set(|t| &mut t.cluster_background, "#1b1b28");
        set(|t| &mut t.cluster_border, "#44445c");
        set(|t| &mut t.sequence_actor_fill, "#26263a");
        set(|t| &mut t.sequence_actor_border, "#8b7cf6");
        set(|t| &mut t.sequence_actor_line, "#5e5e74");
        set(|t| &mut t.sequence_note_fill, "#33301f");
        set(|t| &mut t.sequence_note_border, "#8a7a3a");
        set(|t| &mut t.sequence_activation_fill, "#3a3a56");
        set(|t| &mut t.sequence_activation_border, "#8b7cf6");
        set(|t| &mut t.pie_title_text_color, "#ececf4");
        set(|t| &mut t.pie_legend_text_color, "#ececf4");
    }
    theme
}

/// O ponto a meio caminho de uma linha quebrada.
fn middle(points: &[(f32, f32)]) -> (f32, f32) {
    let length = |pair: &[(f32, f32)]| (pair[1].0 - pair[0].0).hypot(pair[1].1 - pair[0].1);
    let mut left = points.windows(2).map(length).sum::<f32>() / 2.;
    for pair in points.windows(2) {
        let size = length(pair);
        if size > 0. && left <= size {
            let part = left / size;
            return (
                pair[0].0 + (pair[1].0 - pair[0].0) * part,
                pair[0].1 + (pair[1].1 - pair[0].1) * part,
            );
        }
        left -= size;
    }
    points.first().copied().unwrap_or_default()
}

/// Desenha `source`. O erro diz o que não foi entendido.
pub fn render(source: &str, palette: Palette) -> Result<Diagram> {
    if source.trim().is_empty() {
        bail!("diagrama vazio");
    }
    if source.len() > MAX_SOURCE {
        bail!("diagrama grande demais para desenhar");
    }
    let options = || RenderOptions {
        theme: theme(palette),
        ..RenderOptions::default()
    };
    // O texto vem da pessoa enquanto ela digita: um caso que o desenhista não
    // previu não pode derrubar o app.
    catch_unwind(AssertUnwindSafe(|| {
        let options = options();
        let mut parsed = parse_mermaid_strict(source).map_err(|error| anyhow!("{error}"))?;
        if parsed.graph.kind == DiagramKind::Flowchart {
            for label in parsed
                .graph
                .edges
                .iter_mut()
                .filter_map(|e| e.label.as_mut())
            {
                *label = flow::unquote(label).to_string();
            }
        }
        let layout = compute_layout(&parsed.graph, &options.theme, &options.layout);
        let size = measure_svg_dimensions(&layout, &options.layout, None);
        let (mut nodes, mut edges) = (Vec::new(), Vec::new());
        if parsed.graph.kind == DiagramKind::Flowchart {
            let scale = size.width / size.viewbox_width.max(1.);
            let place =
                |x: f32, y: f32| ((x - size.viewbox_x) * scale, (y - size.viewbox_y) * scale);
            nodes = layout
                .nodes
                .values()
                .filter(|node| !node.hidden)
                .map(|node| {
                    let (x, y) = place(node.x, node.y);
                    NodeBox {
                        id: node.id.clone(),
                        x,
                        y,
                        width: node.width * scale,
                        height: node.height * scale,
                    }
                })
                .collect();
            edges = layout
                .edges
                .iter()
                .map(|edge| {
                    let (x, y) = edge.label_anchor.unwrap_or_else(|| middle(&edge.points));
                    place(x, y)
                })
                .collect();
        }
        Ok(Diagram {
            svg: render_svg(&layout, &options.theme, &options.layout),
            width: size.width,
            height: size.height,
            nodes,
            edges,
        })
    }))
    .unwrap_or_else(|_| bail!("não foi possível desenhar este diagrama"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_common_diagrams() {
        for source in [
            EXAMPLE,
            SEQUENCE,
            DATABASE,
            CLASSES,
            STATES,
            TIMELINE,
            MINDMAP,
            "sequenceDiagram\n  Ana->>API: pede\n  API-->>Ana: responde",
            "erDiagram\n  PAGINA ||--o{ BLOCO : tem",
            "stateDiagram-v2\n  [*] --> Aberto\n  Aberto --> [*]",
        ] {
            for palette in [Palette::Dark, Palette::Light] {
                let diagram = render(source, palette).unwrap();
                assert!(diagram.svg.contains("<svg"), "{source}");
                assert!(diagram.width > 0. && diagram.height > 0.);
                assert!(!diagram.svg.contains("foreignObject"));
            }
        }
    }

    #[test]
    fn flowcharts_say_where_the_steps_are() {
        let diagram = render(EXAMPLE, Palette::Dark).unwrap();
        assert_eq!(diagram.nodes.len(), 4);
        assert_eq!(diagram.edges.len(), 3);
        for node in &diagram.nodes {
            assert!(
                node.x >= 0. && node.x + node.width <= diagram.width,
                "{node:?}"
            );
            assert!(
                node.y >= 0. && node.y + node.height <= diagram.height,
                "{node:?}"
            );
        }
        let at = |id: &str| diagram.nodes.iter().find(|node| node.id == id).unwrap();
        let (a, b) = (at("A"), at("B"));
        assert!(a.x + a.width < diagram.edges[0].0 && diagram.edges[0].0 < b.x);
        // As ligações vêm na ordem do código: B-->C e depois B-->D.
        for (edge, id) in [(1, "C"), (2, "D")] {
            let (node, other) = (at(id), at(if id == "C" { "D" } else { "C" }));
            let away = |node: &NodeBox| (node.y + node.height / 2. - diagram.edges[edge].1).abs();
            assert!(away(node) < away(other), "{id}: {diagram:?}");
        }
        assert!(render(SEQUENCE, Palette::Dark).unwrap().nodes.is_empty());
        assert_eq!(middle(&[(0., 0.), (2., 0.), (2., 4.)]), (2., 1.));
    }

    #[test]
    fn mistakes_are_errors_not_crashes() {
        assert!(render("", Palette::Dark).is_err());
        assert!(render("isto não é um diagrama", Palette::Dark).is_err());
    }
}
