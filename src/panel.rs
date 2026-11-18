//! The panel's content, built from the measurements. Pure: no host calls.

use crate::contrast::{self, Rgba, Verdicts};
use crate::scene::{Layer, Measured};
use craft_guest::ui::{self, NodeExt, TextStyle, Tone};

/// The refresh button's widget id.
pub const REFRESH: &str = "refresh";

/// One selected text layer and what was found.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub name: String,
    pub size: Option<f64>,
    pub large: Option<bool>,
    pub result: Result<Measured, String>,
}

impl Row {
    pub fn new(layer: &Layer, result: Result<Measured, String>) -> Self {
        Row {
            name: layer.name.clone(),
            size: layer.font_size,
            large: contrast::is_large(layer.font_size, layer.font_weight),
            result,
        }
    }
}

/// What the panel shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// Nothing is selected.
    Nothing,
    /// The selection has no text layer; a few of its names.
    NoText { names: Vec<String> },
    /// One row per selected text layer (at most 20).
    Rows {
        rows: Vec<Row>,
        selected: usize,
        others: usize,
    },
    /// A permission the plugin needs is turned off.
    Permission(String),
    /// Reading the document failed.
    Failed(String),
}

fn badge(pass: bool) -> ui::Node {
    if pass {
        ui::badge("Pass", Tone::Good)
    } else {
        ui::badge("Fail", Tone::Bad)
    }
}

fn verdict_grid(v: Verdicts) -> ui::Node {
    ui::grid(
        3,
        vec![
            ui::text("", TextStyle::Weak),
            ui::text("AA", TextStyle::Strong),
            ui::text("AAA", TextStyle::Strong),
            ui::label("Normal text"),
            badge(v.aa_normal),
            badge(v.aaa_normal),
            ui::label("Large text"),
            badge(v.aa_large),
            badge(v.aaa_large),
        ],
    )
}

fn size_line(row: &Row, ratio: f64) -> ui::Node {
    let size = row
        .size
        .map(|s| format!("{} px", (s * 100.0).round() / 100.0));
    match (row.large, size) {
        (Some(true), Some(s)) => {
            let ok = ratio >= contrast::AA_LARGE;
            ui::label(format!(
                "Large text ({s}): {} AA.",
                if ok { "passes" } else { "fails" }
            ))
            .tone(if ok { Tone::Good } else { Tone::Bad })
        }
        (Some(false), Some(s)) => {
            let ok = ratio >= contrast::AA_NORMAL;
            ui::label(format!(
                "Normal text ({s}): {} AA.",
                if ok { "passes" } else { "fails" }
            ))
            .tone(if ok { Tone::Good } else { Tone::Bad })
        }
        (_, Some(s)) => ui::text(
            format!("{s}: the font weight is unknown, so both sizes are shown."),
            TextStyle::Weak,
        ),
        (_, None) => ui::text(
            "The text size is unknown, so both sizes are shown.",
            TextStyle::Weak,
        ),
    }
}

fn swatches(text: Rgba, background: Rgba) -> ui::Node {
    let (t, b) = (text.hex(), background.hex());
    let c = |c: Rgba| [c.r as f32, c.g as f32, c.b as f32, 1.0];
    let edge = [0.5, 0.5, 0.5, 1.0];
    ui::canvas(
        "swatch",
        &format!("Text {t} on {b}"),
        96.0,
        28.0,
        vec![
            ui::draw::rect([0.0, 0.0], [96.0, 28.0], c(background), Some(edge)),
            ui::draw::text_aligned(
                [48.0, 14.0],
                "Aa",
                16.0,
                c(text),
                ui::Align::Center,
                ui::VAlign::Center,
            ),
        ],
    )
}

fn row_nodes(row: &Row) -> Vec<ui::Node> {
    let mut out = vec![ui::text(row.name.clone(), TextStyle::Strong)];
    match &row.result {
        Ok(m) => {
            let ratio = contrast::ratio(m.text, m.background);
            out.push(ui::row(vec![
                swatches(m.text, m.background),
                ui::text(
                    format!("{}:1", contrast::format_ratio(ratio)),
                    TextStyle::Heading,
                ),
            ]));
            out.push(ui::text(
                format!(
                    "Text {}  ·  Background {}",
                    m.text.hex(),
                    m.background.hex()
                ),
                TextStyle::Mono,
            ));
            out.push(verdict_grid(contrast::verdicts(ratio)));
            out.push(size_line(row, ratio));
            out.extend(m.notes.iter().map(|n| ui::text(n.clone(), TextStyle::Weak)));
        }
        Err(why) => {
            out.push(ui::notice(
                Some("Can't measure"),
                &format!("{}.", capital(why)),
                Tone::Warn,
            ));
        }
    }
    out
}

fn capital(s: &str) -> String {
    let s = s.trim_end_matches('.');
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// The whole panel.
pub fn tree(outcome: &Outcome) -> ui::Node {
    let mut children = Vec::new();
    match outcome {
        Outcome::Nothing => children.push(ui::text(
            "Select a text layer to check its contrast.",
            TextStyle::Weak,
        )),
        Outcome::NoText { names } => {
            let which = if names.is_empty() {
                "The selection".to_string()
            } else {
                format!("\"{}\"", names.join("\", \""))
            };
            children.push(ui::notice(
                None,
                &format!("{which} is not a text layer. Select a text layer to check its contrast."),
                Tone::Info,
            ));
        }
        Outcome::Rows {
            rows,
            selected,
            others,
        } => {
            let shown = rows.len();
            if *selected > shown + others {
                children.push(ui::text(
                    format!("Showing {shown} of {selected} selected layers."),
                    TextStyle::Weak,
                ));
            } else if *others > 0 {
                children.push(ui::text(
                    format!("{others} selected layer(s) are not text and are skipped."),
                    TextStyle::Weak,
                ));
            }
            for (i, row) in rows.iter().enumerate() {
                if i > 0 {
                    children.push(ui::separator());
                }
                children.extend(row_nodes(row));
            }
        }
        Outcome::Permission(m) => children.push(ui::notice(
            Some("Permission needed"),
            &format!(
                "{}. Turn on the plugin's permissions in Plugins settings.",
                capital(m)
            ),
            Tone::Warn,
        )),
        Outcome::Failed(m) => children.push(ui::notice(
            Some("Could not read the document"),
            &capital(m),
            Tone::Bad,
        )),
    }
    children.push(ui::separator());
    children.push(ui::button(REFRESH, "Refresh").icon("refresh"));
    children.push(ui::text(
        "WCAG 2.x: AA needs 4.5:1 (large text 3:1); AAA needs 7:1 (large text 4.5:1).",
        TextStyle::Small,
    ));
    ui::scroll(children)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok_row(text: &str, bg: &str, size: Option<f64>, large: Option<bool>) -> Row {
        let m = Measured {
            text: Rgba::from_hex(text).unwrap(),
            background: Rgba::from_hex(bg).unwrap(),
            notes: vec!["A note.".into()],
        };
        Row {
            name: "Title".into(),
            size,
            large,
            result: Ok(m),
        }
    }

    #[test]
    fn every_state_is_a_valid_tree() {
        let many: Vec<Row> = (0..20)
            .map(|_| ok_row("#777777", "#FFFFFF", Some(16.0), Some(false)))
            .collect();
        for outcome in [
            Outcome::Nothing,
            Outcome::NoText { names: vec![] },
            Outcome::NoText {
                names: vec!["Rectangle".into(), "Frame".into()],
            },
            Outcome::Rows {
                rows: vec![ok_row("#000", "#fff", None, None)],
                selected: 1,
                others: 0,
            },
            Outcome::Rows {
                rows: vec![
                    ok_row("#000", "#fff", Some(20.0), None),
                    ok_row("#777", "#fff", Some(30.0), Some(true)),
                ],
                selected: 3,
                others: 1,
            },
            Outcome::Rows {
                rows: many,
                selected: 120,
                others: 0,
            },
            Outcome::Rows {
                rows: vec![Row {
                    name: "X".into(),
                    size: None,
                    large: None,
                    result: Err("the background \"Hero\" is a gradient".into()),
                }],
                selected: 1,
                others: 0,
            },
            Outcome::Permission("permission needed".into()),
            Outcome::Failed("internal".into()),
        ] {
            let t = tree(&outcome);
            ui::check(&t).unwrap_or_else(|e| panic!("{outcome:?}: {e}"));
            assert!(ui::level(&t).is_ok());
        }
    }

    #[test]
    fn rows_show_hex_ratio_and_verdicts() {
        let t = tree(&Outcome::Rows {
            rows: vec![ok_row("#777777", "#FFFFFF", Some(16.0), Some(false))],
            selected: 1,
            others: 0,
        });
        let s = t.to_string();
        assert!(s.contains("4.48:1"), "{s}");
        assert!(s.contains("#777777") && s.contains("#FFFFFF"));
        assert!(s.contains("Normal text (16 px): fails AA."));
        assert_eq!(s.matches("\"Fail\"").count(), 3);
        assert_eq!(s.matches("\"Pass\"").count(), 1);
    }

    #[test]
    fn errors_say_why() {
        let row = Row {
            name: "X".into(),
            size: None,
            large: None,
            result: Err("the text fill is a gradient".into()),
        };
        let s = tree(&Outcome::Rows {
            rows: vec![row],
            selected: 1,
            others: 0,
        })
        .to_string();
        assert!(s.contains("Can't measure") && s.contains("The text fill is a gradient."));
    }
}
