//! WCAG contrast: a FigCraft panel that shows the contrast ratio between a selected text layer's
//! colour and the colour behind it, with the WCAG 2.x AA and AAA verdicts for normal and large
//! text. It only reads the document; it never edits it.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]
#![deny(clippy::indexing_slicing)]

pub mod contrast;
pub mod panel;
pub mod scene;

use craft_guest::{CallError, Event, JsonValue as Value, json, session, ui};
use panel::{Outcome, Row};
use scene::{Host, Layer, Scene};

/// The panel id from `craft-plugin.toml`.
pub const PANEL: &str = "contrast";
/// At most this many selected layers are looked at, and this many rows are shown.
const MAX_SELECTED: usize = 50;
const MAX_ROWS: usize = 20;

/// Answers [`Host`] reads with `craft_guest::call`, keeping the kind of failure.
struct App;

fn call(op: &str, args: Value) -> Result<Value, CallError> {
    craft_guest::call(op, args)
}

fn text(e: CallError) -> String {
    e.to_string()
}

impl Host for App {
    fn children(&mut self, id: &Value) -> Result<Vec<Value>, String> {
        match call("node.children", json!({"id": id})).map_err(text)? {
            Value::Array(list) => Ok(list),
            other => Ok(other
                .get("children")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()),
        }
    }
    fn get(&mut self, id: &Value) -> Result<Value, String> {
        call("node.get", json!({"id": id})).map_err(text)
    }
}

/// Reads the selection and measures each selected text layer.
fn collect(host: &mut dyn Host) -> Result<Outcome, CallError> {
    let selection = call("selection.get", json!({}))?;
    let ids: Vec<Value> = selection
        .get("ids")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if ids.is_empty() {
        return Ok(Outcome::Nothing);
    }
    let total = ids.len();
    let mut texts: Vec<Layer> = Vec::new();
    let mut others: Vec<String> = Vec::new();
    for id in ids.iter().take(MAX_SELECTED) {
        let Ok(node) = host.get(id) else { continue };
        match Layer::from_json(&node) {
            Some(layer) if layer.is_text() => {
                if texts.len() < MAX_ROWS {
                    texts.push(layer);
                }
            }
            Some(layer) => others.push(layer.name),
            None => {}
        }
    }
    if texts.is_empty() {
        return Ok(Outcome::NoText {
            names: others.into_iter().take(5).collect(),
        });
    }
    // The pages, the current one first.
    let pages = call("page.list", json!({}))?;
    let mut pages: Vec<Value> = match pages {
        Value::Array(list) => list,
        other => other
            .get("pages")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
    };
    pages.retain(|p| p.get("divider").and_then(Value::as_bool) != Some(true));
    pages.sort_by_key(|p| p.get("current").and_then(Value::as_bool) != Some(true));

    let mut scene = Scene::default();
    let mut walk_error = None;
    for page in pages.iter().take(64) {
        if texts
            .iter()
            .all(|t| scene.index.contains_key(&scene::id_key(&t.id)))
            || scene.truncated
        {
            break;
        }
        let mut page = page.clone();
        if page.get("background").is_none()
            && let Some(id) = page.get("id").cloned()
            && let Ok(full) = host.get(&id)
            && let (Some(bg), Some(obj)) = (full.get("background").cloned(), page.as_object_mut())
        {
            obj.insert("background".into(), bg);
        }
        if let Err(e) = scene.walk_page(host, &page) {
            walk_error = Some(e);
            break;
        }
    }
    let rows = texts
        .into_iter()
        .map(|layer| {
            let result = match scene.index.get(&scene::id_key(&layer.id)) {
                Some(at) => scene::measure(&scene, *at, &layer),
                None if scene.truncated => {
                    Err("the document is too large to search for what is behind this layer".into())
                }
                None => Err(walk_error.clone().map_or_else(
                    || "the layer was not found on any page".into(),
                    |e| format!("the page could not be read: {e}"),
                )),
            };
            Row::new(&layer, result)
        })
        .collect();
    Ok(Outcome::Rows {
        rows,
        selected: total,
        others: others.len(),
    })
}

/// Measures and draws the panel. A refused permission or a failed read becomes a message in the
/// panel, so the panel never goes blank.
fn refresh() -> Result<(), String> {
    let outcome = match collect(&mut App) {
        Ok(o) => o,
        Err(CallError::PermissionNeeded(m)) => Outcome::Permission(m),
        Err(e) => Outcome::Failed(e.to_string()),
    };
    ui::set_panel(PANEL, panel::tree(&outcome)).map_err(|e| e.to_string())?;
    Ok(())
}

fn handle(event: Event) -> Result<(), String> {
    match event {
        Event::Init => refresh(),
        Event::App { name, .. }
            if matches!(
                name.as_str(),
                "selection.changed" | "document.changed" | "page.changed" | "document.opened"
            ) =>
        {
            refresh()
        }
        Event::Ui {
            surface, widget, ..
        } if surface == PANEL && widget == panel::REFRESH => refresh(),
        _ => Ok(()),
    }
}

session!(handle);
