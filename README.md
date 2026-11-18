# WCAG contrast

A FigCraft plug-in for checking text contrast. Select a text layer and the WCAG contrast panel
shows:

- the text colour and the background colour, as hex;
- the contrast ratio, to two decimals;
- pass or fail for WCAG 2.x AA and AAA, for normal text and for large text;
- which size rule applies to the layer, when its size and weight are known.

With several text layers selected, it shows one result per layer (at most 20). The panel updates
when the selection changes, when the document changes and when you switch pages. A Refresh button
redraws it on demand.

The plug-in only reads your document. It never changes it.

## How it measures

- **Text colour.** The text layer's visible solid fills, with each fill's opacity and the layer's
  opacity applied.
- **Background.** Everything drawn behind the text's box on the page: the frames and shapes it
  sits in, the layers below it, and the page background. If the page background is not reported,
  white is assumed and the panel says so. Layers above the text that cover it (for example a
  half-transparent overlay) are included too, so the numbers match what shows on the page.
- **Transparency.** Partly transparent text and backgrounds are blended (in sRGB, normal blend
  mode) before measuring.
- **Ratio.** WCAG 2.x relative luminance, using the sRGB transfer function (0.04045, 12.92, 2.4),
  and (L1 + 0.05) / (L2 + 0.05). The verdicts use the exact ratio; the displayed value is never
  rounded up past a threshold it misses.
- **Thresholds.** AA: 4.5:1 for normal text, 3:1 for large text. AAA: 7:1 and 4.5:1.
- **Large text.** At least 24 px, or at least 18.66 px and bold (weight 700 or more). The weight
  comes from the font's `wght` variation or from its style name ("Bold", "Black" and so on). When
  the size or weight is unknown, both rows are shown and the panel says why.

## When it says "Can't measure"

It reports the reason instead of guessing when:

- the text fill, or a layer behind the text, is a gradient, an image or uses a blend mode;
- the text sits only partly over a filled layer, so there is more than one colour behind it;
- the shape behind the text is not a rectangle or a whole ellipse (vectors, polygons, stars,
  booleans, rotated layers, partial arcs);
- a mask is involved, the layer or a layer it is in is hidden, or its position is unknown;
- the page is too large to search (more than 20,000 layers or 400 groups to open in one update).

## Limits

- It looks at the text's bounding box, not at each glyph. Rounded corners, clipping, strokes,
  shadows, blurs and other effects are not taken into account.
- Other text layers are never counted as a background.
- When parts of a text layer have their own styles, only the layer's main style is checked.
- WCAG 2.x only. APCA and WCAG 3 are not covered.

## Permissions

| Permission | Why |
|---|---|
| `document.read:selection` | Finds out which layers you selected, so it knows which text to check. |
| `document.read:document` | Reads the colours of the selected text and of the layers and page behind it. FigCraft's `node.get`, `node.children` and `page.list` need this scope. |
| `app.events` | Updates the result when you change the selection, edit the document or switch pages. |

It asks for no edit permission, no windows, no files and no network.

## Build, check and pack

You need Rust with the `wasm32-unknown-unknown` target and the `craft-ext` tool.

```sh
cargo test                                   # unit tests for the colour maths and the layer walk
cargo clippy --all-targets -- -D warnings
cargo build --target wasm32-unknown-unknown --release
cp target/wasm32-unknown-unknown/release/wcag_contrast.wasm .
craft-ext check .
craft-ext pack .
```

`craft-ext build . --release` does the build and copy in one step. To try it in FigCraft, run
`craft-ext dev . --app figcraft` and follow the grant commands it prints.

## Licence

MIT OR Apache-2.0, at your option. See `LICENSE-MIT` and `LICENSE-APACHE`.
