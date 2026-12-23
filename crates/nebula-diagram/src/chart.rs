//! Gráficos de barras, linha e pizza em SVG, a partir de rótulos e valores.

use std::{f64::consts::TAU, fmt::Write as _};

use crate::{Diagram, Palette};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chart {
    Bar,
    Line,
    Pie,
}

const WIDTH: f64 = 720.;
const HEIGHT: f64 = 340.;
const FONT: &str = "Inter, Helvetica, Arial, sans-serif";
/// As cores das fatias, na mesma ordem das opções de uma seleção.
const SERIES: [&str; 8] = [
    "#8B5CF6", "#3B82F6", "#22C55E", "#F59E0B", "#EF4444", "#14B8A6", "#EC4899", "#A3A3B5",
];

/// Um número como se escreve em português: `1.234,5`.
pub fn format_number(value: f64) -> String {
    let rounded = (value * 100.).round() / 100.;
    let text = format!("{:.2}", rounded.abs());
    let (whole, decimals) = text.split_once('.').unwrap_or((&text, ""));
    let mut out = String::new();
    if rounded < 0. {
        out.push('-');
    }
    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index).is_multiple_of(3) {
            out.push('.');
        }
        out.push(digit);
    }
    let decimals = decimals.trim_end_matches('0');
    if !decimals.is_empty() {
        out.push(',');
        out.push_str(decimals);
    }
    out
}

/// O intervalo entre as linhas do eixo: 1, 2 ou 5 vezes uma potência de dez.
fn step(span: f64) -> f64 {
    let raw = span / 4.;
    let power = 10f64.powf(raw.log10().floor());
    [1., 2., 5., 10.]
        .into_iter()
        .map(|factor| factor * power)
        .find(|step| *step >= raw)
        .unwrap_or(10. * power)
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn shorten(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return escape(text);
    }
    let cut: String = text.chars().take(max.saturating_sub(1).max(1)).collect();
    escape(&format!("{}…", cut.trim_end()))
}

/// Desenha os pontos. `None` se não há o que mostrar.
pub fn chart(kind: Chart, points: &[(String, f64)], palette: Palette) -> Option<Diagram> {
    let points: Vec<(&str, f64)> = points
        .iter()
        .filter(|(_, value)| value.is_finite())
        .filter(|(_, value)| kind != Chart::Pie || *value > 0.)
        .map(|(label, value)| (label.as_str(), *value))
        .collect();
    if points.is_empty() {
        return None;
    }
    let (text, muted, grid) = match palette {
        Palette::Dark => ("#E7E7EC", "#8E8E9A", "#2A2A33"),
        Palette::Light => ("#1f2230", "#6b6b78", "#e4e4ea"),
    };
    let body = match kind {
        Chart::Pie => pie(&points, text, muted),
        _ => axes(kind, &points, text, muted, grid),
    };
    let height = match kind {
        // A legenda pode ser mais alta que a pizza.
        Chart::Pie => HEIGHT.max(points.len() as f64 * 24. + 32.),
        _ => HEIGHT,
    };
    Some(Diagram {
        svg: format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{WIDTH}\" height=\"{height}\" \
             viewBox=\"0 0 {WIDTH} {height}\" font-family=\"{FONT}\" font-size=\"12\">{body}</svg>"
        ),
        width: WIDTH as f32,
        height: height as f32,
        nodes: Vec::new(),
        edges: Vec::new(),
    })
}

fn axes(kind: Chart, points: &[(&str, f64)], text: &str, muted: &str, grid: &str) -> String {
    let highest = points.iter().map(|(_, value)| *value).fold(0., f64::max);
    let lowest = points.iter().map(|(_, value)| *value).fold(0., f64::min);
    let span = highest - lowest;
    let step = step(if span > 0. { span } else { 1. });
    let top_value = (highest / step).ceil().max(1.) * step;
    let low_value = (lowest / step).floor() * step;
    let top_value = if highest <= 0. && lowest < 0. {
        0.
    } else {
        top_value
    };

    let widest = [top_value, low_value]
        .map(|value| format_number(value).chars().count())
        .into_iter()
        .max()
        .unwrap_or(1);
    let left = 20. + widest as f64 * 7.;
    let (top, right, bottom) = (24., WIDTH - 16., HEIGHT - 36.);
    let y = |value: f64| bottom - (value - low_value) / (top_value - low_value) * (bottom - top);
    let slot = (right - left) / points.len() as f64;
    let x = |index: usize| left + slot * (index as f64 + 0.5);

    let mut out = String::new();
    let lines = ((top_value - low_value) / step).round() as usize;
    for line in 0..=lines {
        let value = low_value + step * line as f64;
        let at = y(value);
        let color = if value.abs() < step / 1000. {
            muted
        } else {
            grid
        };
        let _ = write!(
            out,
            "<line x1=\"{left:.1}\" y1=\"{at:.1}\" x2=\"{right:.1}\" y2=\"{at:.1}\" stroke=\"{color}\"/>\
             <text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\" fill=\"{muted}\">{}</text>",
            left - 8.,
            at + 4.,
            format_number(value)
        );
    }

    match kind {
        Chart::Line => {
            let path: String = points
                .iter()
                .enumerate()
                .map(|(index, (_, value))| {
                    let command = if index == 0 { 'M' } else { 'L' };
                    format!("{command}{:.1} {:.1}", x(index), y(*value))
                })
                .collect();
            let _ = write!(
                out,
                "<path d=\"{path}\" fill=\"none\" stroke=\"{}\" stroke-width=\"2.5\" \
                 stroke-linejoin=\"round\" stroke-linecap=\"round\"/>",
                SERIES[0]
            );
            for (index, (_, value)) in points.iter().enumerate() {
                let _ = write!(
                    out,
                    "<circle cx=\"{:.1}\" cy=\"{:.1}\" r=\"3.5\" fill=\"{}\"/>",
                    x(index),
                    y(*value),
                    SERIES[0]
                );
            }
        }
        _ => {
            let width = (slot * 0.62).min(72.);
            for (index, (_, value)) in points.iter().enumerate() {
                let (from, to) = (y(value.max(0.)), y(value.min(0.)));
                let _ = write!(
                    out,
                    "<rect x=\"{:.1}\" y=\"{from:.1}\" width=\"{width:.1}\" height=\"{:.1}\" rx=\"3\" fill=\"{}\"/>",
                    x(index) - width / 2.,
                    (to - from).max(1.),
                    SERIES[0]
                );
            }
        }
    }

    // Valores em cima dos pontos e rótulos embaixo, só os que cabem.
    if slot >= 34. {
        for (index, (_, value)) in points.iter().enumerate() {
            let above = kind == Chart::Line || *value >= 0.;
            let at = if above {
                y(*value) - 8.
            } else {
                y(*value) + 16.
            };
            let _ = write!(
                out,
                "<text x=\"{:.1}\" y=\"{at:.1}\" text-anchor=\"middle\" fill=\"{text}\">{}</text>",
                x(index),
                format_number(*value)
            );
        }
    }
    let every = (56. / slot).ceil().max(1.) as usize;
    let fits = (slot * every as f64 / 6.8) as usize;
    for (index, (label, _)) in points.iter().enumerate().step_by(every) {
        let _ = write!(
            out,
            "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" fill=\"{muted}\">{}</text>",
            x(index),
            bottom + 20.,
            shorten(label, fits)
        );
    }
    out
}

fn pie(points: &[(&str, f64)], text: &str, muted: &str) -> String {
    let total: f64 = points.iter().map(|(_, value)| value).sum();
    let (cx, cy, radius, hole) = (190., HEIGHT / 2., 140., 78.);
    let mut out = String::new();
    let mut angle = -TAU / 4.;
    for (index, (label, value)) in points.iter().enumerate() {
        let color = SERIES[index % SERIES.len()];
        let share = value / total;
        // Uma volta completa não é um arco: para um tiquinho antes.
        let end = angle + share.min(0.9999) * TAU;
        let at = |radius: f64, angle: f64| {
            format!(
                "{:.2} {:.2}",
                cx + radius * angle.cos(),
                cy + radius * angle.sin()
            )
        };
        let large = u8::from(share > 0.5);
        let _ = write!(
            out,
            "<path d=\"M{} A{radius} {radius} 0 {large} 1 {} L{} A{hole} {hole} 0 {large} 0 {} Z\" fill=\"{color}\"/>",
            at(radius, angle),
            at(radius, end),
            at(hole, end),
            at(hole, angle)
        );
        angle += share * TAU;

        let y = 28. + index as f64 * 24.;
        let _ = write!(
            out,
            "<rect x=\"390\" y=\"{:.1}\" width=\"11\" height=\"11\" rx=\"3\" fill=\"{color}\"/>\
             <text x=\"410\" y=\"{y:.1}\" fill=\"{text}\">{}</text>\
             <text x=\"{}\" y=\"{y:.1}\" text-anchor=\"end\" fill=\"{muted}\">{} ({}%)</text>",
            y - 10.,
            shorten(label, 24),
            WIDTH - 16.,
            format_number(*value),
            format_number((share * 1000.).round() / 10.)
        );
    }
    let _ = write!(
        out,
        "<text x=\"{cx}\" y=\"{:.1}\" text-anchor=\"middle\" font-size=\"22\" font-weight=\"600\" fill=\"{text}\">{}</text>\
         <text x=\"{cx}\" y=\"{:.1}\" text-anchor=\"middle\" fill=\"{muted}\">total</text>",
        cy + 4.,
        format_number(total),
        cy + 24.
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn points(values: &[f64]) -> Vec<(String, f64)> {
        values
            .iter()
            .enumerate()
            .map(|(index, value)| (format!("<{index}> & cia"), *value))
            .collect()
    }

    #[test]
    fn numbers_are_in_portuguese() {
        assert_eq!(format_number(1234.5), "1.234,5");
        assert_eq!(format_number(-1_000_000.), "-1.000.000");
        assert_eq!(format_number(0.126), "0,13");
        assert_eq!(format_number(-0.001), "0");
        assert_eq!(format_number(100.), "100");
    }

    #[test]
    fn axis_steps_are_round() {
        assert_eq!(step(19.), 5.);
        assert_eq!(step(100.), 50.);
        assert_eq!(step(1.), 0.5);
        assert_eq!(step(4000.), 1000.);
    }

    #[test]
    fn draws_every_kind_with_awkward_data() {
        for kind in [Chart::Bar, Chart::Line, Chart::Pie] {
            for values in [
                &[5.][..],
                &[0., 3.],
                &[-4., 2., 9.],
                &[-4., -2.],
                &[1e9, 2e9],
                &[1.; 90],
            ] {
                let drawn = chart(kind, &points(values), Palette::Light);
                if kind == Chart::Pie && values.iter().all(|value| *value <= 0.) {
                    assert!(drawn.is_none());
                    continue;
                }
                let svg = drawn.unwrap().svg;
                assert!(!svg.contains("NaN") && !svg.contains("inf"), "{svg}");
                assert!(!svg.contains("<0>"), "rótulo sem escapar");
            }
        }
        assert!(chart(Chart::Bar, &[], Palette::Dark).is_none());
        assert!(chart(Chart::Pie, &points(&[0.]), Palette::Dark).is_none());
        assert!(chart(Chart::Bar, &points(&[0.]), Palette::Dark).is_some());
    }
}
