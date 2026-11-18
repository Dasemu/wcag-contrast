//! What is behind a text layer: reads FigCraft layer JSON (the shape `node.get`, `node.children`
//! and `page.list` return), walks the page through a [`Host`], and works out the colour of the
//! text and of what shows behind it. Every host value is treated as untrusted: missing or
//! mistyped fields fall back to safe defaults or produce a "can't measure" reason, never a panic.

use crate::contrast::{self, Rgba};
use craft_guest::JsonValue as Value;
use std::collections::HashMap;

/// At most this many `node.children` calls in one event.
pub const MAX_CHILD_CALLS: usize = 400;
/// At most this many layers kept in memory in one event.
pub const MAX_LAYERS: usize = 20_000;
/// Deepest nesting walked or evaluated.
pub const MAX_DEPTH: usize = 64;

/// The reads the walk needs. The plugin answers them with `craft_guest::call`; tests with a map.
pub trait Host {
    /// `node.children {id}`: the direct children, bottom first.
    fn children(&mut self, id: &Value) -> Result<Vec<Value>, String>;
    /// `node.get {id}`: one layer.
    fn get(&mut self, id: &Value) -> Result<Value, String>;
}

/// An axis-aligned box in page units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

const EPS: f64 = 0.01;

impl Rect {
    fn from_json(v: &Value) -> Option<Rect> {
        let n = |k: &str| v.get(k).and_then(Value::as_f64).filter(|f| f.is_finite());
        let r = Rect {
            x: n("x")?,
            y: n("y")?,
            w: n("width")?,
            h: n("height")?,
        };
        (r.w >= 0.0 && r.h >= 0.0).then_some(r)
    }
    fn intersects(&self, o: &Rect) -> bool {
        self.x < o.x + o.w - EPS
            && o.x < self.x + self.w - EPS
            && self.y < o.y + o.h - EPS
            && o.y < self.y + self.h - EPS
    }
    fn contains(&self, o: &Rect) -> bool {
        o.x >= self.x - EPS
            && o.y >= self.y - EPS
            && o.x + o.w <= self.x + self.w + EPS
            && o.y + o.h <= self.y + self.h + EPS
    }
    fn corners(&self) -> [(f64, f64); 4] {
        [
            (self.x, self.y),
            (self.x + self.w, self.y),
            (self.x, self.y + self.h),
            (self.x + self.w, self.y + self.h),
        ]
    }
}

/// One paint of a fill list.
#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    /// A solid colour, its paint opacity already applied.
    Solid(Rgba),
    /// Anything that is not one flat colour (gradient, image, unusual blend), with a description.
    Other(String),
}

/// What the plugin knows about one layer.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub id: Value,
    pub name: String,
    /// Upper-case layer type (`TEXT`, `FRAME`, ...).
    pub kind: String,
    pub visible: bool,
    pub opacity: f64,
    pub bounds: Option<Rect>,
    pub rotated: bool,
    /// Visible paints, bottom first.
    pub fills: Vec<Paint>,
    /// A reason this layer can't be measured through, such as a mask or a blend mode.
    pub blocker: Option<String>,
    /// The ellipse is a partial arc or a ring.
    pub arc: bool,
    /// Children are known to exist (inline or counted).
    pub child_count: usize,
    /// Page background, for pages.
    pub background: Option<Rgba>,
    /// Text size in px, weight, and whether runs have their own styles.
    pub font_size: Option<f64>,
    pub font_weight: Option<f64>,
    pub mixed_styles: bool,
}

/// The key a layer id is indexed by (ids may be numbers or strings).
pub fn id_key(id: &Value) -> String {
    match id {
        Value::String(s) => format!("s:{s}"),
        other => format!("v:{other}"),
    }
}

/// Keeps the first `max` characters of a name, on character boundaries.
pub fn short(text: &str, max: usize) -> String {
    let mut chars = text.chars();
    let mut out: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

fn describe_paint(p: &Value) -> String {
    let text = p.to_string().to_ascii_lowercase();
    if text.contains("gradient") {
        "a gradient".into()
    } else if text.contains("image") {
        "an image".into()
    } else if text.contains("video") {
        "a video".into()
    } else {
        "a paint that is not a solid colour".into()
    }
}

fn parse_paint(p: &Value) -> Option<Paint> {
    if p.get("visible").and_then(Value::as_bool) == Some(false) {
        return None;
    }
    let opacity = p.get("opacity").and_then(Value::as_f64).unwrap_or(1.0);
    if opacity.is_finite() && opacity <= 0.0 {
        return None;
    }
    let solid = p
        .get("type")
        .and_then(Value::as_str)
        .is_some_and(|t| t.eq_ignore_ascii_case("solid"));
    if !solid {
        return Some(Paint::Other(describe_paint(p)));
    }
    let blend = p.get("blend").and_then(Value::as_str).unwrap_or("normal");
    if !blend.eq_ignore_ascii_case("normal") {
        return Some(Paint::Other(format!(
            "a fill with the \"{}\" blend mode",
            short(blend, 32)
        )));
    }
    match p
        .get("color")
        .and_then(Value::as_str)
        .and_then(Rgba::from_hex)
    {
        Some(c) => Some(Paint::Solid(c.fade(opacity))),
        None => Some(Paint::Other(
            "a fill colour the plugin could not read".into(),
        )),
    }
}

impl Layer {
    /// Reads a layer from its JSON. Only `id` is required.
    pub fn from_json(v: &Value) -> Option<Layer> {
        let id = v
            .get("id")
            .filter(|i| i.is_string() || i.is_number())?
            .clone();
        let kind = v
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_uppercase();
        let opacity = v
            .get("opacity")
            .and_then(Value::as_f64)
            .filter(|f| f.is_finite())
            .unwrap_or(1.0)
            .clamp(0.0, 1.0);
        let fills = match v.get("fills") {
            Some(Value::Array(list)) => list.iter().take(256).filter_map(parse_paint).collect(),
            Some(Value::Null) | None => Vec::new(),
            Some(_) => vec![Paint::Other("fills the plugin could not read".into())],
        };
        let mut blocker = None;
        if v.get("isMask").and_then(Value::as_bool) == Some(true) {
            blocker = Some("a mask".to_string());
        }
        if let Some(blend) = v.get("blend").and_then(Value::as_str)
            && !blend.eq_ignore_ascii_case("normal")
            && !blend.eq_ignore_ascii_case("pass_through")
            && !blend.eq_ignore_ascii_case("passthrough")
        {
            blocker = Some(format!("the \"{}\" blend mode", short(blend, 32)));
        }
        let inline = v.get("children").and_then(Value::as_array).map(Vec::len);
        let counted = v
            .get("childCount")
            .or_else(|| v.get("children"))
            .and_then(Value::as_u64)
            .and_then(|n| usize::try_from(n).ok());
        let font_weight = v
            .get("fontVariations")
            .and_then(|f| f.get("wght"))
            .and_then(Value::as_f64)
            .filter(|w| w.is_finite())
            .or_else(|| {
                v.get("fontWeight")
                    .and_then(Value::as_f64)
                    .filter(|w| w.is_finite())
            })
            .or_else(|| {
                v.get("fontStyle")
                    .and_then(Value::as_str)
                    .and_then(contrast::weight_from_style)
            });
        Some(Layer {
            id,
            name: short(
                v.get("name").and_then(Value::as_str).unwrap_or("Untitled"),
                60,
            ),
            kind,
            visible: v.get("visible").and_then(Value::as_bool) != Some(false),
            opacity,
            bounds: v.get("absoluteBounds").and_then(Rect::from_json),
            rotated: v
                .get("rotation")
                .and_then(Value::as_f64)
                .is_some_and(|r| r.is_finite() && r.abs() > 1e-6),
            fills,
            blocker,
            arc: v.get("arc").is_some_and(|a| !a.is_null()),
            child_count: inline.or(counted).unwrap_or(0),
            background: v
                .get("background")
                .and_then(Value::as_str)
                .and_then(Rgba::from_hex),
            font_size: v
                .get("fontSize")
                .and_then(Value::as_f64)
                .filter(|f| f.is_finite() && *f > 0.0),
            font_weight,
            mixed_styles: v
                .get("styledRuns")
                .and_then(Value::as_array)
                .is_some_and(|r| !r.is_empty()),
        })
    }

    pub fn is_text(&self) -> bool {
        self.kind == "TEXT"
    }

    fn is_page(&self) -> bool {
        self.kind == "PAGE"
    }

    /// Whether this layer's own fills cover the whole of `area` with one colour.
    fn fills_cover(&self, area: &Rect) -> bool {
        let Some(b) = self.bounds else { return false };
        if self.rotated || !b.contains(area) {
            return false;
        }
        match self.kind.as_str() {
            "FRAME" | "RECTANGLE" | "COMPONENT" | "COMPONENT_SET" | "INSTANCE" | "SECTION" => true,
            "ELLIPSE" if !self.arc && b.w > 0.0 && b.h > 0.0 => {
                let (cx, cy, rx, ry) = (b.x + b.w / 2.0, b.y + b.h / 2.0, b.w / 2.0, b.h / 2.0);
                area.corners()
                    .iter()
                    .all(|(x, y)| ((x - cx) / rx).powi(2) + ((y - cy) / ry).powi(2) <= 1.0 + 1e-9)
            }
            _ => false,
        }
    }
}

/// Composites a fill list (bottom first). `Err` names the first paint that is not solid.
pub fn composite_fills(fills: &[Paint]) -> Result<Rgba, String> {
    let mut out = Rgba::TRANSPARENT;
    for p in fills {
        match p {
            Paint::Solid(c) => out = contrast::over(*c, out),
            Paint::Other(what) => return Err(what.clone()),
        }
    }
    Ok(out)
}

/// The layers of the walked pages, with their parents and children.
#[derive(Default)]
pub struct Scene {
    pub layers: Vec<Layer>,
    pub parent: Vec<Option<usize>>,
    pub children: Vec<Vec<usize>>,
    pub index: HashMap<String, usize>,
    pub child_calls: usize,
    /// The walk stopped early at a limit.
    pub truncated: bool,
}

impl Scene {
    fn push(&mut self, layer: Layer, parent: Option<usize>) -> Option<usize> {
        if self.layers.len() >= MAX_LAYERS {
            self.truncated = true;
            return None;
        }
        let i = self.layers.len();
        self.index.entry(id_key(&layer.id)).or_insert(i);
        self.layers.push(layer);
        self.parent.push(parent);
        self.children.push(Vec::new());
        if let Some(p) = parent
            && let Some(list) = self.children.get_mut(p)
        {
            list.push(i);
        }
        Some(i)
    }

    /// Adds a page and every layer under it, asking the host for children it was not given.
    /// Inline `children` arrays are used as they are.
    pub fn walk_page(
        &mut self,
        host: &mut dyn Host,
        page: &Value,
    ) -> Result<Option<usize>, String> {
        let Some(mut layer) = Layer::from_json(page) else {
            return Ok(None);
        };
        layer.kind = "PAGE".into();
        let Some(root) = self.push(layer, None) else {
            return Ok(None);
        };
        // (layer index, its JSON when inline children are given, depth)
        let mut stack: Vec<(usize, Option<Value>, usize)> = vec![(
            root,
            page.get("children").filter(|c| c.is_array()).cloned(),
            0,
        )];
        while let Some((at, inline, depth)) = stack.pop() {
            if depth >= MAX_DEPTH {
                self.truncated = true;
                continue;
            }
            let kids: Vec<Value> = match inline {
                Some(Value::Array(list)) => list,
                _ => {
                    let Some(layer) = self.layers.get(at) else {
                        continue;
                    };
                    if layer.child_count == 0 && !layer.is_page() {
                        continue;
                    }
                    if self.child_calls >= MAX_CHILD_CALLS {
                        self.truncated = true;
                        continue;
                    }
                    self.child_calls += 1;
                    let id = layer.id.clone();
                    host.children(&id)?
                }
            };
            for kid in kids.iter().take(4096) {
                let Some(layer) = Layer::from_json(kid) else {
                    continue;
                };
                let Some(i) = self.push(layer, Some(at)) else {
                    return Ok(Some(root));
                };
                let inline = kid.get("children").filter(|c| c.is_array()).cloned();
                if inline.is_some() || self.layers.get(i).is_some_and(|l| l.child_count > 0) {
                    stack.push((i, inline, depth + 1));
                }
            }
        }
        Ok(Some(root))
    }

    fn ancestors(&self, at: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut cur = self.parent.get(at).copied().flatten();
        while let Some(p) = cur {
            if out.len() > MAX_DEPTH * 2 || out.contains(&p) {
                break;
            }
            out.push(p);
            cur = self.parent.get(p).copied().flatten();
        }
        out
    }
}

/// The colour of a text layer and of what shows behind it, both opaque, as they appear on the page.
#[derive(Clone, Debug, PartialEq)]
pub struct Measured {
    pub text: Rgba,
    pub background: Rgba,
    /// Things worth saying next to the numbers.
    pub notes: Vec<String>,
}

/// Works out the text and background colours for `text`, a layer of `scene` whose own JSON (from
/// `node.get`) is `own`. `Err` is the reason it can't be measured.
pub fn measure(scene: &Scene, text: usize, own: &Layer) -> Result<Measured, String> {
    let mut notes = Vec::new();
    let path = scene.ancestors(text);
    let Some(page_i) = path.last().copied() else {
        return Err("the plugin could not find which page the layer is on".into());
    };
    let page = scene
        .layers
        .get(page_i)
        .ok_or("the page could not be read")?;
    if !own.visible
        || path
            .iter()
            .filter_map(|i| scene.layers.get(*i))
            .any(|l| !l.visible && !l.is_page())
    {
        return Err("the layer or a layer it is in is hidden".into());
    }
    let area = own
        .bounds
        .or_else(|| scene.layers.get(text).and_then(|l| l.bounds))
        .ok_or("the layer's position on the page is unknown")?;
    if area.w <= 0.0 || area.h <= 0.0 {
        return Err("the layer has no size".into());
    }
    let fill = composite_fills(&own.fills).map_err(|what| format!("the text fill is {what}"))?;
    if fill.a <= 0.0 {
        return Err("the text has no visible solid fill".into());
    }
    let text_colour = fill.fade(own.opacity);
    if text_colour.a < 1.0 {
        notes.push(
            "The text is partly transparent; it is measured as it shows over the background."
                .into(),
        );
    }
    if own.mixed_styles {
        notes.push(
            "Parts of this text have their own styles; the layer's main style was checked.".into(),
        );
    }
    let base = match page.background {
        Some(bg) => contrast::flatten(bg, Rgba::WHITE),
        None => {
            notes.push("The page background was not reported; white was assumed.".into());
            Rgba::WHITE
        }
    };
    let ctx = Ctx {
        scene,
        text,
        text_colour,
        area,
    };
    let shown = |with_text: bool| -> Result<Rgba, String> {
        let mut out = base;
        for kid in scene.children.get(page_i).map(Vec::as_slice).unwrap_or(&[]) {
            if let Some(c) = ctx.eval(*kid, with_text, 0)? {
                out = contrast::over(c, out);
            }
        }
        Ok(contrast::flatten(out, Rgba::WHITE))
    };
    let background = shown(false)?;
    let text = shown(true)?;
    Ok(Measured {
        text,
        background,
        notes,
    })
}

struct Ctx<'a> {
    scene: &'a Scene,
    text: usize,
    text_colour: Rgba,
    area: Rect,
}

impl Ctx<'_> {
    /// What `at` and its children add over `area`: `None` for nothing, else one straight-alpha
    /// colour that covers the whole area.
    fn eval(&self, at: usize, with_text: bool, depth: usize) -> Result<Option<Rgba>, String> {
        if depth > MAX_DEPTH {
            return Err("the layers are nested too deeply".into());
        }
        if at == self.text {
            return Ok(with_text.then_some(self.text_colour));
        }
        let Some(layer) = self.scene.layers.get(at) else {
            return Ok(None);
        };
        if !layer.visible || layer.opacity <= 0.0 {
            return Ok(None);
        }
        // Other text layers paint only their glyphs; they are not counted as a background.
        if layer.is_text() {
            return Ok(None);
        }
        let Some(bounds) = layer.bounds else {
            return Err(format!("the position of \"{}\" is unknown", layer.name));
        };
        if !bounds.intersects(&self.area) {
            return Ok(None);
        }
        if let Some(why) = &layer.blocker {
            return Err(format!("\"{}\" uses {why}", layer.name));
        }
        let mut out = Rgba::TRANSPARENT;
        if !layer.fills.is_empty() {
            let own = composite_fills(&layer.fills)
                .map_err(|what| format!("the background \"{}\" is {what}", layer.name))?;
            if own.a > 0.0 {
                if !layer.fills_cover(&self.area) {
                    return Err(format!(
                        "the text is only partly over \"{}\", so it has more than one colour behind it",
                        layer.name
                    ));
                }
                out = own;
            }
        }
        for kid in self
            .scene
            .children
            .get(at)
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            if let Some(c) = self.eval(*kid, with_text, depth + 1)? {
                out = contrast::over(c, out);
            }
        }
        let out = out.fade(layer.opacity);
        Ok((out.a > 0.0).then_some(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use craft_guest::json;

    /// Children by parent id, and `node.get` answers by id.
    #[derive(Default)]
    struct Fake {
        kids: HashMap<String, Vec<Value>>,
        nodes: HashMap<String, Value>,
        calls: usize,
    }
    impl Host for Fake {
        fn children(&mut self, id: &Value) -> Result<Vec<Value>, String> {
            self.calls += 1;
            Ok(self.kids.get(&id_key(id)).cloned().unwrap_or_default())
        }
        fn get(&mut self, id: &Value) -> Result<Value, String> {
            self.nodes
                .get(&id_key(id))
                .cloned()
                .ok_or_else(|| "not found".into())
        }
    }

    fn bounds(x: f64, y: f64, w: f64, h: f64) -> Value {
        json!({"x": x, "y": y, "width": w, "height": h})
    }

    /// A text layer shaped like FigCraft's `node.get` reply.
    fn text_json(id: u64, fill: Value) -> Value {
        json!({
            "id": id, "name": "Heading", "type": "TEXT", "x": 20.0, "y": 20.0, "width": 200.0, "height": 30.0,
            "absoluteBounds": bounds(120.0, 120.0, 200.0, 30.0),
            "fills": [fill], "characters": "Hello", "fontFamily": "Inter", "fontStyle": "Bold",
            "fontSize": 20.0, "lineHeight": "Auto", "letterSpacing": "0%", "textAlign": "LEFT",
            "textAutoResize": "WIDTH_AND_HEIGHT", "sizing": {"horizontal": "HUG", "vertical": "HUG"}
        })
    }

    fn frame_json(id: u64, fills: Value, children: usize) -> Value {
        json!({"id": id, "name": "Card", "type": "FRAME", "x": 100.0, "y": 100.0, "width": 400.0, "height": 300.0,
               "absoluteBounds": bounds(100.0, 100.0, 400.0, 300.0), "fills": fills, "clip": true, "childCount": children})
    }

    fn setup(
        page_bg: &str,
        frame_fills: Value,
        text_fill: Value,
        extra_above: Option<Value>,
    ) -> (Scene, usize, Layer) {
        let mut host = Fake::default();
        let page = json!({"id": 1, "name": "Page 1", "type": "PAGE", "background": page_bg, "current": true, "children": 1});
        host.kids.insert(
            id_key(&json!(1)),
            vec![frame_json(
                2,
                frame_fills,
                if extra_above.is_some() { 2 } else { 1 },
            )],
        );
        let mut in_frame = vec![text_json(3, text_fill)];
        if let Some(x) = extra_above {
            in_frame.push(x);
        }
        host.kids.insert(id_key(&json!(2)), in_frame);
        let mut scene = Scene::default();
        scene.walk_page(&mut host, &page).unwrap();
        let t = *scene.index.get(&id_key(&json!(3))).unwrap();
        let own = scene.layers[t].clone();
        (scene, t, own)
    }

    #[test]
    fn parses_a_text_layer_like_node_get() {
        let l = Layer::from_json(&text_json(
            7,
            json!({"type": "solid", "color": "#336699", "opacity": 0.5}),
        ))
        .unwrap();
        assert!(l.is_text());
        assert_eq!(l.id, json!(7));
        assert_eq!(l.font_size, Some(20.0));
        assert_eq!(l.font_weight, Some(700.0));
        assert_eq!(
            l.bounds,
            Some(Rect {
                x: 120.0,
                y: 120.0,
                w: 200.0,
                h: 30.0
            })
        );
        assert_eq!(
            l.fills,
            vec![Paint::Solid(Rgba::from_hex("#336699").unwrap().fade(0.5))]
        );
        assert_eq!(contrast::is_large(l.font_size, l.font_weight), Some(true));
    }

    #[test]
    fn hostile_layer_json_does_not_panic() {
        for v in [
            json!(null),
            json!([]),
            json!({}),
            json!({"id": {"x": 1}}),
            json!({"id": 1, "fills": "red", "opacity": "x", "absoluteBounds": {"x": "a"}, "fontSize": -4}),
            json!({"id": "a", "fills": [null, 3, {"type": "solid"}, {"type": "solid", "color": "#zzz"}], "opacity": 1e308}),
            json!({"id": 2, "absoluteBounds": {"x": 0, "y": 0, "width": -5, "height": 3}, "children": "many"}),
        ] {
            let _ = Layer::from_json(&v);
        }
        let l = Layer::from_json(
            &json!({"id": "a", "fills": [{"type": "solid", "color": "#zzz"}], "opacity": 7}),
        )
        .unwrap();
        assert_eq!(l.opacity, 1.0);
        assert!(matches!(l.fills.as_slice(), [Paint::Other(_)]));
        assert!(
            Layer::from_json(
                &json!({"id": 2, "absoluteBounds": {"x": 0, "y": 0, "width": -5, "height": 3}})
            )
            .unwrap()
            .bounds
            .is_none()
        );
    }

    #[test]
    fn dark_text_on_a_white_card() {
        let (scene, t, own) = setup(
            "#F5F5F5",
            json!([{"type": "solid", "color": "#FFFFFF"}]),
            json!({"type": "solid", "color": "#222222"}),
            None,
        );
        let m = measure(&scene, t, &own).unwrap();
        assert_eq!(m.text.hex(), "#222222");
        assert_eq!(m.background.hex(), "#FFFFFF");
        assert_eq!(
            contrast::format_ratio(contrast::ratio(m.text, m.background)),
            "15.91"
        );
    }

    #[test]
    fn falls_back_to_the_page_background() {
        let (scene, t, own) = setup(
            "#000000",
            json!([]),
            json!({"type": "solid", "color": "#FFFFFF"}),
            None,
        );
        let m = measure(&scene, t, &own).unwrap();
        assert_eq!(m.background.hex(), "#000000");
        assert_eq!(
            contrast::format_ratio(contrast::ratio(m.text, m.background)),
            "21.00"
        );
    }

    #[test]
    fn hidden_frame_fill_and_paint_opacity_are_respected() {
        let fills = json!([{"type": "solid", "color": "#000000", "visible": false}, {"type": "solid", "color": "#000000", "opacity": 0.5}]);
        let (scene, t, own) = setup(
            "#FFFFFF",
            fills,
            json!({"type": "solid", "color": "#FFFFFF"}),
            None,
        );
        let m = measure(&scene, t, &own).unwrap();
        assert_eq!(m.background.hex(), "#808080");
    }

    #[test]
    fn transparent_text_is_composited_before_measuring() {
        let (scene, t, own) = setup(
            "#FFFFFF",
            json!([]),
            json!({"type": "solid", "color": "#000000", "opacity": 0.5}),
            None,
        );
        let m = measure(&scene, t, &own).unwrap();
        assert_eq!(m.text.hex(), "#808080");
        assert_eq!(m.background.hex(), "#FFFFFF");
        assert!(!m.notes.is_empty());
    }

    #[test]
    fn gradients_and_partial_overlaps_cannot_be_measured() {
        let grad =
            json!([{"type": "GradientLinear", "stops": [{"color": "#000"}, {"color": "#fff"}]}]);
        let (scene, t, own) = setup(
            "#FFFFFF",
            grad,
            json!({"type": "solid", "color": "#000000"}),
            None,
        );
        assert!(measure(&scene, t, &own).unwrap_err().contains("gradient"));

        let (scene, t, own) = setup(
            "#FFFFFF",
            json!([]),
            json!({"kind": {"Image": {"hash": "x"}}}),
            None,
        );
        assert!(measure(&scene, t, &own).unwrap_err().contains("text fill"));

        // A small badge over half of the text, above it.
        let badge = json!({"id": 9, "name": "Badge", "type": "RECTANGLE", "absoluteBounds": bounds(200.0, 110.0, 50.0, 50.0),
                           "fills": [{"type": "solid", "color": "#FF0000"}]});
        let (scene, t, own) = setup(
            "#FFFFFF",
            json!([]),
            json!({"type": "solid", "color": "#000000"}),
            Some(badge),
        );
        assert!(measure(&scene, t, &own).unwrap_err().contains("Badge"));
    }

    #[test]
    fn a_full_overlay_above_the_text_changes_both_colours() {
        let veil = json!({"id": 9, "name": "Veil", "type": "RECTANGLE", "absoluteBounds": bounds(100.0, 100.0, 400.0, 300.0),
                          "fills": [{"type": "solid", "color": "#FFFFFF"}], "opacity": 0.5});
        let (scene, t, own) = setup(
            "#FFFFFF",
            json!([{"type": "solid", "color": "#000000"}]),
            json!({"type": "solid", "color": "#FFFFFF"}),
            Some(veil),
        );
        let m = measure(&scene, t, &own).unwrap();
        assert_eq!(m.text.hex(), "#FFFFFF");
        assert_eq!(m.background.hex(), "#808080");
    }

    #[test]
    fn page_without_background_assumes_white_and_hidden_text_is_reported() {
        let mut host = Fake::default();
        let page = json!({"id": "p", "name": "Page", "children": [text_json(3, json!({"type": "solid", "color": "#000"}))]});
        let mut scene = Scene::default();
        scene.walk_page(&mut host, &page).unwrap();
        assert_eq!(host.calls, 0, "inline children need no calls");
        let t = *scene.index.get(&id_key(&json!(3))).unwrap();
        let mut own = scene.layers[t].clone();
        let m = measure(&scene, t, &own).unwrap();
        assert_eq!(m.background.hex(), "#FFFFFF");
        assert!(m.notes.iter().any(|n| n.contains("assumed")));
        own.visible = false;
        assert!(measure(&scene, t, &own).unwrap_err().contains("hidden"));
    }

    #[test]
    fn the_walk_is_bounded() {
        struct Endless(u64);
        impl Host for Endless {
            fn children(&mut self, _: &Value) -> Result<Vec<Value>, String> {
                self.0 += 1;
                Ok((0..50)
                    .map(|i| json!({"id": self.0 * 1000 + i, "type": "GROUP", "childCount": 50}))
                    .collect())
            }
            fn get(&mut self, _: &Value) -> Result<Value, String> {
                Err("no".into())
            }
        }
        let mut host = Endless(0);
        let mut scene = Scene::default();
        scene
            .walk_page(&mut host, &json!({"id": 0, "type": "PAGE", "children": 50}))
            .unwrap();
        assert!(scene.truncated);
        assert!(scene.layers.len() <= MAX_LAYERS);
        assert!(host.0 as usize <= MAX_CHILD_CALLS);
    }
}
