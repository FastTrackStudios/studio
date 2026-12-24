//! The faces' gallery: `docs/signal/faces/<kind>.png`, one picture per
//! block kind: every algorithm's face (a row each; algorithms sharing a
//! face share its row) as the FX row draws it in each window Signal is
//! made for (a column each, the sizes of the pages' gallery,
//! `docs/signal/pages`).
//!
//! `just signal-faces-gallery` draws them again; draw them whenever a face,
//! its binding or the FX row's box changes.
//!
//! Each face is opened from its generated `.frame` file with
//! `frame::live::LiveSurface`, given the block's default values through
//! `signal_live_view::face_choice` as the FX row gives them, and painted by
//! the painter the app uses (`paint_vectors_at`) into the box the FX row
//! gives it at that window's width, on the CPU. A kind with no face gets a
//! picture saying so.

use std::path::Path;
use std::sync::Arc;

use anyrender::{ImageRenderer as _, PaintScene};
use block_faces::binding;
use block_faces::choice::{self, Tier};
use kurbo::{Affine, Rect, RoundedRect, Stroke};
use parley::{FontContext, FontFamily, FontWeight, LayoutContext, PositionedLayoutItem, StyleProperty};
use serde_json::Value;
use signal_live_view::face_choice;
use vello::peniko::{Color, Fill};

use super::Variant;

/// The windows Signal is made for, pt: the pages' gallery's sizes.
const WINDOWS: &[(&str, f64, f64)] = &[
    ("Laptop", 1440.0, 900.0),
    ("Desktop", 1920.0, 1080.0),
    ("iPad landscape", 1194.0, 834.0),
    ("iPad Pro landscape", 1366.0, 1024.0),
    ("iPad portrait", 834.0, 1194.0),
    ("iPhone landscape", 844.0, 390.0),
    ("iPhone portrait", 390.0, 844.0),
];

/// The sidebar's width, pt (`shell::SIDEBAR_W`), and the main area a
/// window keeps it out for: under it, it is drawn hidden.
const SIDEBAR: f64 = 360.0;
const MAIN_WITH_SIDEBAR: f64 = 480.0;

/// The main area of a window `width` wide, and whether the sidebar is out.
fn main_area(width: f64) -> (f64, bool) {
    if width - SIDEBAR >= MAIN_WITH_SIDEBAR {
        (width - SIDEBAR, true)
    } else {
        (width, false)
    }
}

/// The box the FX row gives a face in a window `width × height`
/// (`fx_row::face_box` of its main area; upright, the tall row #1384 makes:
/// the window taller than the main area is wide and at least 700 tall, the
/// row `clamp(0.6 × height, 420, 620)` less its 46-point header, its rule
/// and the face's padding).
fn face_box_in(width: f64, height: f64) -> (f64, f64) {
    let (main, _) = main_area(width);
    let (w, h) = face_choice::face_box(main);
    if height > main && height >= 700.0 {
        let row = (0.6 * height).round().clamp(420.0, 620.0);
        return ((main - 16.0).max(1.0), row - 1.0 - 46.0 - 16.0);
    }
    (w.max(1.0), h)
}

/// The box in a window `width` wide, flat.
fn face_box(width: f64) -> (f64, f64) {
    face_box_in(width, 0.0)
}

/// Pixels per point on the sheet: half size keeps a kind's picture a few MB.
const SCALE: f64 = 0.5;

// The sheet's measures, pt.
const MARGIN: f64 = 32.0;
const GAP: f64 = 36.0;
const TITLE: f64 = 84.0;
const HEADER: f64 = 52.0;
const LABEL: f64 = 52.0;
/// A column is at least this wide, for its header (a phone's face is narrower).
const COLUMN: f64 = 560.0;

/// A window's column on the sheet: its face's box, or the header's room.
fn column(width: f64, height: f64) -> f64 {
    face_box_in(width, height).0.max(COLUMN)
}

const PAGE: Color = Color::from_rgb8(0x16, 0x17, 0x1a);
const WELL: Color = Color::from_rgb8(0x22, 0x24, 0x28);
const RULE: Color = Color::from_rgb8(0x3a, 0x3d, 0x44);
const INK: Color = Color::from_rgb8(0xf1, 0xf2, 0xf4);
const INK_2: Color = Color::from_rgb8(0xa8, 0xad, 0xb7);
const WARN: Color = Color::from_rgb8(0xf0, 0xa0, 0x4b);

/// One row of a sheet: a face and the variants that wear it.
struct Row<'a> {
    face: String,
    namespace: String,
    /// Its versions, one drawn per box ([`choice::best_tier`]).
    tiers: Vec<Tier>,
    /// The variants wearing it, the first the one whose defaults it shows.
    variants: Vec<&'a Variant>,
}

/// A kind's rows, in its variants' order.
fn rows<'a>(doc: &Value, kind: &str, variants: &'a [Variant]) -> Vec<Row<'a>> {
    let mut rows: Vec<Row<'a>> = Vec::new();
    for variant in variants {
        let Some(face) = choice::editor_face_in(doc, kind, variant.pick()) else {
            continue;
        };
        match rows.iter_mut().find(|row| row.face == face.face) {
            Some(row) => row.variants.push(variant),
            None => rows.push(Row {
                face: face.face,
                namespace: face.namespace,
                tiers: face.tiers,
                variants: vec![variant],
            }),
        }
    }
    rows
}

/// The values the FX row gives a face on a block of these parameters set
/// up as `variant`: each bound leaf at its parameter's default.
fn values(parameters: &[parameters::Parameter], algorithm: Option<&str>, variant: &Variant, namespace: &str) -> Vec<(String, f64)> {
    let held: Vec<(String, f64)> = parameters
        .iter()
        .map(|p| {
            let key = signal::parameter_key(&p.id);
            let value = match variant.index {
                Some(index) if Some(key.as_str()) == algorithm => index as f64,
                _ => p.default,
            };
            (key, value)
        })
        .collect();
    binding::leaves(namespace, &held)
        .into_iter()
        .chain([(String::from("on"), 1.0)])
        .map(|(leaf, value)| (format!("{namespace}/{leaf}"), value))
        .collect()
}

/// Text on the sheet: parley's layout of the computer's sans, else frame's Inter.
struct Writer {
    fonts: FontContext,
    layouts: LayoutContext<()>,
}

impl Writer {
    fn new() -> Self {
        let mut fonts = FontContext::new();
        if fonts.collection.family_names().next().is_none() {
            let blob = parley::fontique::Blob::new(Arc::new(frame::render::font_book::INTER));
            let ids: Vec<_> = fonts.collection.register_fonts(blob, None).into_iter().map(|(id, _)| id).collect();
            for generic in [
                parley::fontique::GenericFamily::SystemUi,
                parley::fontique::GenericFamily::SansSerif,
            ] {
                fonts.collection.append_generic_families(generic, ids.iter().copied());
            }
        }
        Self {
            fonts,
            layouts: LayoutContext::new(),
        }
    }

    /// `text` with its top left at `at` (`size` pt), placed by `sheet`.
    fn write(&mut self, scene: &mut impl PaintScene, sheet: Affine, text: &str, at: (f64, f64), size: f32, weight: f32, colour: Color) {
        let mut builder = self.layouts.ranged_builder(&mut self.fonts, text, 1.0, true);
        builder.push_default(StyleProperty::FontFamily(FontFamily::Source("system-ui".into())));
        builder.push_default(StyleProperty::FontSize(size));
        builder.push_default(StyleProperty::FontWeight(FontWeight::new(weight)));
        let mut layout: parley::Layout<()> = builder.build(text);
        layout.break_all_lines(None);
        for line in layout.lines() {
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(run) = item else { continue };
                let r = run.run();
                scene.draw_glyphs(
                    r.font(),
                    r.font_size(),
                    false,
                    bytemuck::cast_slice(r.normalized_coords()),
                    kurbo::Vec2::ZERO,
                    Fill::NonZero,
                    &anyrender::Paint::from(colour),
                    1.0,
                    sheet * Affine::translate(at),
                    None,
                    run.positioned_glyphs().map(|g| anyrender::Glyph {
                        id: g.id as _,
                        x: g.x,
                        y: g.y,
                    }),
                );
            }
        }
    }
}

fn row_height() -> f64 {
    let tallest = WINDOWS.iter().map(|(_, w, h)| face_box_in(*w, *h).1).fold(0.0, f64::max);
    LABEL + tallest + GAP
}

/// The sheet's size for `rows` rows, pt.
fn sheet_size(rows: usize) -> (f64, f64) {
    let width = 2.0 * MARGIN + WINDOWS.iter().map(|(_, w, h)| column(*w, *h)).sum::<f64>() + GAP * (WINDOWS.len() - 1) as f64;
    let height = 2.0 * MARGIN + TITLE + HEADER + row_height() * rows.max(1) as f64;
    (width, height)
}

/// Opens face `name` from `dir` (the generated `rig-faces` folder).
fn open(dir: &Path, name: &str) -> frame::live::LiveSurface {
    let (markup, catalog) = frame::live::face_paths(dir, name);
    let mut live = frame::live::LiveSurface::open(&markup, catalog).unwrap_or_else(|why| panic!("{name}: {why}"));
    live.set_animate(false);
    live
}

/// What a sheet shows: a kind and its rows.
struct Sheet<'a> {
    kind: &'a str,
    parameters: &'a [parameters::Parameter],
    /// The kind's algorithm parameter.
    algorithm: Option<&'a str>,
    variants: &'a [Variant],
    rows: &'a [Row<'a>],
}

/// The sheet's title: the kind and its counts.
fn title(sheet: &Sheet<'_>) -> String {
    let plural = |n: usize, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
    let faced: usize = sheet.rows.iter().map(|r| r.variants.len()).sum();
    format!(
        "{}  ·  {}  ·  {faced} with a face  ·  {}",
        sheet.kind,
        plural(sheet.variants.len(), "set-up"),
        plural(sheet.rows.len(), "face")
    )
}

/// One sheet, as RGBA pixels and its size.
fn draw(dir: &Path, writer: &mut Writer, sheet: &Sheet<'_>) -> (Vec<u8>, u32, u32) {
    let (width, height) = sheet_size(sheet.rows.len());
    let (px_w, px_h) = ((width * SCALE).ceil() as u32, (height * SCALE).ceil() as u32);
    let at = Affine::scale(SCALE);
    let mut renderer = anyrender_vello_cpu::VelloCpuImageRenderer::new(px_w, px_h);
    let mut rgba = Vec::new();
    renderer.render_to_vec(
        |scene| {
            scene.fill(
                Fill::NonZero,
                at,
                &anyrender::Paint::from(PAGE),
                None,
                &Rect::new(0.0, 0.0, width, height),
            );
            writer.write(scene, at, &title(sheet), (MARGIN, MARGIN), 40.0, 750.0, INK);
            let top = MARGIN + TITLE;
            let mut x = MARGIN;
            for (label, w, h) in WINDOWS {
                let (bw, bh) = face_box_in(*w, *h);
                let sidebar = if main_area(*w).1 { "" } else { "  ·  sidebar hidden" };
                writer.write(
                    scene,
                    at,
                    &format!("{label}  {w}×{h}{sidebar}  ·  face {bw}×{bh}"),
                    (x, top),
                    22.0,
                    650.0,
                    INK_2,
                );
                x += column(*w, *h) + GAP;
            }
            if sheet.rows.is_empty() {
                let words = format!("No face: the FX row edits it with its {} parameter cards.", sheet.parameters.len());
                writer.write(scene, at, &words, (MARGIN, top + HEADER + 8.0), 30.0, 600.0, WARN);
            }
            for (index, row) in sheet.rows.iter().enumerate() {
                let y = top + HEADER + index as f64 * row_height();
                let names: Vec<&str> = row.variants.iter().map(|v| v.name.as_str()).collect();
                writer.write(
                    scene,
                    at,
                    &format!("{}   —   {}", names.join(" · "), row.face),
                    (MARGIN, y),
                    26.0,
                    700.0,
                    INK,
                );
                let mut x = MARGIN;
                for (_, w, h) in WINDOWS {
                    let (bw, bh) = face_box_in(*w, *h);
                    let cell = RoundedRect::from_rect(Rect::new(x, y + LABEL, x + bw, y + LABEL + bh), 6.0);
                    scene.fill(Fill::NonZero, at, &anyrender::Paint::from(WELL), None, &cell);
                    let drawn = choice::best_tier(&row.tiers, (bw, bh)).map_or(row.face.as_str(), |tier| tier.face.as_str());
                    let mut live = open(dir, drawn);
                    live.apply_real(values(sheet.parameters, sheet.algorithm, row.variants[0], &row.namespace));
                    live.paint_vectors_at(scene, bw, bh, (at * Affine::translate((x, y + LABEL))).as_coeffs());
                    scene.stroke(&Stroke::new(1.0), at, &anyrender::Paint::from(RULE), None, &cell);
                    writer.write(scene, at, drawn, (x, y + LABEL + bh + 4.0), 16.0, 500.0, INK_2);
                    x += column(*w, *h) + GAP;
                }
            }
        },
        &mut rgba,
    );
    (rgba, px_w, px_h)
}

fn write_png(path: &Path, rgba: &[u8], width: u32, height: u32) {
    let file = std::fs::File::create(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Best);
    encoder
        .write_header()
        .and_then(|mut w| w.write_image_data(rgba))
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
}

#[test]
#[ignore = "draws docs/signal/faces: `just signal-faces-gallery`"]
fn draw_the_gallery() {
    let generated = std::env::temp_dir().join(format!("signal-faces-gallery-{}", std::process::id()));
    plugin_faces::write_all(&generated);
    let dir = generated.join(plugin_faces::rig_faces::PLUGIN);
    let doc: Value = serde_json::from_str(&plugin_faces::rig_faces::manifest()).expect("the manifest");
    let out = super::root().join("docs/signal/faces");
    std::fs::create_dir_all(&out).expect("docs/signal/faces");
    let mut writer = Writer::new();
    for kind in super::kinds() {
        let parameters = (kind.parameters)();
        let variants = super::variants(kind, &parameters, &doc);
        let rows = rows(&doc, kind.id, &variants);
        let sheet = Sheet {
            kind: kind.id,
            parameters: &parameters,
            algorithm: kind.algorithm,
            variants: &variants,
            rows: &rows,
        };
        let (rgba, width, height) = draw(&dir, &mut writer, &sheet);
        write_png(&out.join(format!("{}.png", kind.id)), &rgba, width, height);
    }
    let _ = std::fs::remove_dir_all(&generated);
}

#[test]
fn a_window_too_narrow_for_the_sidebar_draws_it_hidden() {
    assert_eq!(main_area(1194.0), (834.0, true));
    assert_eq!(main_area(390.0), (390.0, false));
    assert_eq!(face_box(1194.0), face_choice::face_box(834.0));
}
