//! SVG export for the scene graph.
//!
//! Converts SceneNode trees into SVG documents with semantic `data-*` attributes
//! for editable vector output. Produces LilyPond-style SVGs suitable for
//! post-processing and editing.

use std::fmt::Write;

use kurbo::{Affine, BezPath};

use crate::engraver::scene::id::SemanticId;
use crate::engraver::scene::node::SceneNode;
use crate::engraver::scene::paint::{FontStyle, PaintCommand, TextAnchor};
use crate::engraver::scene::transform::{get_translation, is_identity};

/// Configuration for SVG export.
#[derive(Debug, Clone)]
pub struct SvgExportConfig {
    /// SVG width in points
    pub width: f64,
    /// SVG height in points
    pub height: f64,
    /// Custom viewBox (minX, minY, width, height). If None, uses (0, 0, width, height).
    /// Use this to export a specific region of the scene (e.g., a single page).
    pub view_box: Option<(f64, f64, f64, f64)>,
    /// Whether to include semantic `data-*` attributes
    pub include_semantic_ids: bool,
    /// Whether to embed SMuFL glyph definitions
    pub embed_glyphs: bool,
    /// Decimal precision for coordinates
    pub precision: u8,
    /// Whether to pretty-print the SVG with indentation
    pub pretty_print: bool,
    /// Background color (None for transparent)
    pub background: Option<peniko::Color>,
    /// Default stroke width
    pub default_stroke_width: f64,
    /// Leave out what's drawn wholly outside the view box (a page of a
    /// chart holds its own music, not every other page's too).
    pub only_in_view: bool,
    /// Whether to write each node's metadata as `data-*` attributes.
    pub include_metadata: bool,
    /// Embedded fonts: (font_family_name, font_data_bytes)
    /// These will be embedded as base64 @font-face declarations
    pub embedded_fonts: Vec<(String, Vec<u8>)>,
}

impl Default for SvgExportConfig {
    fn default() -> Self {
        Self {
            width: 612.0,   // US Letter width in points (8.5" × 72)
            height: 792.0,  // US Letter height in points (11" × 72)
            view_box: None, // Default: (0, 0, width, height)
            include_semantic_ids: true,
            embed_glyphs: false,
            precision: 2,
            pretty_print: true,
            background: None,
            default_stroke_width: 0.5,
            only_in_view: false,
            include_metadata: true,
            embedded_fonts: Vec::new(),
        }
    }
}

impl SvgExportConfig {
    /// Create a config for exporting a specific page region.
    ///
    /// # Arguments
    /// * `page_x` - X offset of the page in the scene
    /// * `page_y` - Y offset of the page in the scene
    /// * `page_width` - Width of the page
    /// * `page_height` - Height of the page
    #[must_use]
    pub fn for_page(page_x: f64, page_y: f64, page_width: f64, page_height: f64) -> Self {
        Self {
            width: page_width,
            height: page_height,
            view_box: Some((page_x, page_y, page_width, page_height)),
            include_semantic_ids: true,
            embed_glyphs: false,
            precision: 2,
            pretty_print: false,
            background: Some(peniko::Color::WHITE),
            default_stroke_width: 0.5,
            only_in_view: true,
            include_metadata: true,
            embedded_fonts: Vec::new(),
        }
    }

    /// What is in view, when only that is written.
    fn view(&self) -> Option<(f64, f64, f64, f64)> {
        self.view_box.filter(|_| self.only_in_view)
    }

    /// Only the drawing: no `data-*` attribute says what a node is. For a
    /// view that has the scene itself, whose marks (each one's place in the
    /// text) would make every element after an edit a different one.
    #[must_use]
    pub fn drawing_only(mut self) -> Self {
        self.include_semantic_ids = false;
        self.include_metadata = false;
        self
    }

    /// Add an embedded font to the SVG.
    ///
    /// The font will be included as a base64-encoded @font-face declaration,
    /// ensuring the SVG renders correctly without requiring the font to be installed.
    #[must_use]
    pub fn with_embedded_font(mut self, font_family: &str, font_data: Vec<u8>) -> Self {
        self.embedded_fonts.push((font_family.to_string(), font_data));
        self
    }

    /// The `@font-face` rules for this config's embedded fonts, as standalone
    /// CSS (no `<style>`/CDATA wrapper).
    ///
    /// Embedding the (multi-MB) font bytes in every exported SVG is wasteful
    /// when many SVGs share the same fonts and live in one document — e.g. a
    /// live editor re-engraving on each keystroke. Inject this CSS **once** at
    /// page/document level and serialize the SVGs *without* embedded fonts:
    /// inline `<svg>` text resolves these families by name from the document
    /// stylesheet, so each render carries glyphs only, not megabytes of base64.
    /// Identical bytes to [`Self::with_embedded_font`]'s per-SVG `@font-face`.
    #[must_use]
    pub fn font_face_css(&self) -> String {
        use std::fmt::Write as _;
        let mut css = String::new();
        for (font_family, font_data) in &self.embedded_fonts {
            let (format, mime) = detect_font_format(font_data);
            let base64_data = base64_encode(font_data);
            let _ = write!(
                css,
                "@font-face {{\n  font-family: '{font_family}';\n  src: url('data:{mime};base64,{base64_data}') format('{format}');\n  font-weight: normal;\n  font-style: normal;\n}}\n"
            );
        }
        css
    }
}

/// SVG serializer that converts scene graphs to SVG strings.
pub struct SvgSerializer {
    config: SvgExportConfig,
    output: String,
    indent_level: usize,
    /// How many paint commands were written, and how many left out as
    /// outside the view ([`SvgExportConfig::only_in_view`]).
    written: usize,
    left_out: usize,
    /// Glyphs used in this document (for `<defs>`)
    used_glyphs: std::collections::HashSet<char>,
    /// Draws a glyph as its outline (`<path>`) instead of a character of
    /// a font the reader must have: codepoint and font size in, the
    /// outline (y up) out.
    outline: Option<Box<GlyphOutline>>,
    /// Draws text as its outline: the text, its font family, size and
    /// whether it's italic in; the outline (y up, from its start on the
    /// baseline) and its advance out.
    text_outline: Option<Box<TextOutline>>,
    /// The path data of each outline already written, upright and at the
    /// origin: a page repeats a few glyphs and chord names hundreds of
    /// times, each placed by a `transform` rather than written out again.
    glyph_paths: std::collections::HashMap<(char, u64), Option<String>>,
    text_paths: std::collections::HashMap<(String, String, u64, bool), (String, f64)>,
}

/// Text's outline and advance (`ChartFontBundle::text_outline`).
pub type TextOutline = dyn Fn(&str, &str, f64, bool) -> (BezPath, f64);

/// A glyph's outline at a font size, y up (`ChartFontBundle::glyph_outline`).
pub type GlyphOutline = dyn Fn(char, f64) -> Option<BezPath>;

impl SvgSerializer {
    /// Create a new SVG serializer with the given configuration.
    #[must_use]
    pub fn new(config: SvgExportConfig) -> Self {
        Self {
            config,
            output: String::with_capacity(4096),
            indent_level: 0,
            written: 0,
            left_out: 0,
            used_glyphs: std::collections::HashSet::new(),
            outline: None,
            text_outline: None,
            glyph_paths: std::collections::HashMap::new(),
            text_paths: std::collections::HashMap::new(),
        }
    }

    /// Each text written as its outline, so the page draws in its own
    /// fonts wherever it is shown.
    #[must_use]
    pub fn with_text_outlines(mut self, outline: impl Fn(&str, &str, f64, bool) -> (BezPath, f64) + 'static) -> Self {
        self.text_outline = Some(Box::new(outline));
        self
    }

    /// Each music glyph written as its outline, so the SVG draws the same
    /// wherever it is shown, music fonts installed or not.
    #[must_use]
    pub fn with_glyph_outlines(mut self, outline: impl Fn(char, f64) -> Option<BezPath> + 'static) -> Self {
        self.outline = Some(Box::new(outline));
        self
    }

    /// The next of a scene's pages, by its own `config`: the outlines
    /// written for the pages before are kept.
    #[must_use]
    pub fn on_page(&mut self, config: SvgExportConfig) -> &mut Self {
        self.config = config;
        self
    }

    /// Serialize a scene graph to SVG.
    #[must_use]
    pub fn serialize(&mut self, scene: &SceneNode) -> String {
        self.output.clear();
        self.used_glyphs.clear();

        // First pass: collect used glyphs
        self.collect_glyphs(scene);

        // Write SVG header
        self.write_header();

        // Write glyph definitions if enabled
        if self.config.embed_glyphs && !self.used_glyphs.is_empty() {
            self.write_glyph_defs();
        }

        // Write background if set
        if let Some(bg) = self.config.background {
            self.write_background(bg);
        }

        // Write scene content
        self.write_node(scene, Affine::IDENTITY);

        // Close SVG
        self.write_footer();

        std::mem::take(&mut self.output)
    }

    /// The scene's drawing in pieces, one for each of the root's children
    /// that draws in the view, in drawing order: each the inside of an
    /// `<svg>` of the same view box. A view that shows a page piece by piece
    /// replaces only the pieces an edit changed. The background and fonts
    /// are the caller's.
    #[must_use]
    pub fn pieces(&mut self, scene: &SceneNode) -> Vec<String> {
        let config = self.config.clone();
        self.pages(scene, [config]).pop().unwrap_or_default()
    }

    /// [`Self::pieces`] of each of the scene's pages, one for each config.
    /// How far each piece reaches is measured once for them all, so a page
    /// writes only what is on it: a long chart's pages each cost their own.
    #[must_use]
    pub fn pages(&mut self, scene: &SceneNode, configs: impl IntoIterator<Item = SvgExportConfig>) -> Vec<Vec<String>> {
        let reaches: Vec<Reach> = scene.children.iter().map(|child| Reach::of(child, scene.transform)).collect();
        configs
            .into_iter()
            .map(|config| self.on_page(config).page(scene, &reaches))
            .collect()
    }

    /// The pieces of the page this is writing, `reaches` being how far each
    /// of the root's children does.
    fn page(&mut self, scene: &SceneNode, reaches: &[Reach]) -> Vec<String> {
        self.output.clear();
        if !scene.visible {
            return Vec::new();
        }
        let view = self.config.view();
        // The root's own commands are a piece of their own, under its
        // transform as every child is.
        let own = SceneNode {
            transform: scene.transform,
            commands: scene.commands.clone(),
            ..SceneNode::new()
        };
        let mut pieces = Vec::new();
        let on_page = scene
            .children
            .iter()
            .zip(reaches)
            .filter(|(_, reach)| reach.meets(view))
            .map(|(child, _)| (child, false));
        for (node, is_root) in std::iter::once((&own, true)).chain(on_page) {
            let before = self.written;
            if is_root || is_identity(&scene.transform) {
                self.write_node(node, Affine::IDENTITY);
            } else {
                writeln!(self.output, r#"<g transform="{}">"#, transform_to_svg(&scene.transform)).unwrap();
                self.write_node(node, scene.transform);
                writeln!(self.output, "</g>").unwrap();
            }
            let piece = std::mem::take(&mut self.output);
            if self.written > before {
                pieces.push(piece);
            }
        }
        pieces
    }

    /// Whether `command` (placed by `transform`) draws in the view, as near
    /// as can be told without the fonts: what might is kept.
    fn in_view(&self, command: &PaintCommand, transform: Affine) -> bool {
        let view = self.config.view();
        view.is_none() || reach(command, transform).is_none_or(|bounds| Reach::Within(bounds).meets(view))
    }

    /// Collect all glyphs used in the scene.
    fn collect_glyphs(&mut self, node: &SceneNode) {
        for cmd in &node.commands {
            if let PaintCommand::Glyph { codepoint, .. } = cmd {
                self.used_glyphs.insert(*codepoint);
            }
        }
        for child in &node.children {
            self.collect_glyphs(child);
        }
    }

    /// Write the SVG header.
    fn write_header(&mut self) {
        let width = self.format_coord(self.config.width);
        let height = self.format_coord(self.config.height);

        // Use custom viewBox if specified, otherwise default to (0, 0, width, height)
        let (vb_x, vb_y, vb_w, vb_h) = self.config.view_box.unwrap_or((0.0, 0.0, self.config.width, self.config.height));
        let vb_x = self.format_coord(vb_x);
        let vb_y = self.format_coord(vb_y);
        let vb_w = self.format_coord(vb_w);
        let vb_h = self.format_coord(vb_h);

        writeln!(self.output, r#"<?xml version="1.0" encoding="UTF-8"?>"#).unwrap();

        // Add overflow="hidden" to clip content outside the viewBox (important for per-page export)
        writeln!(
            self.output,
            r#"<svg xmlns="http://www.w3.org/2000/svg" version="1.1" width="{width}" height="{height}" viewBox="{vb_x} {vb_y} {vb_w} {vb_h}" overflow="hidden">"#
        )
        .unwrap();

        self.indent_level += 1;

        // Embed fonts if provided
        if !self.config.embedded_fonts.is_empty() {
            self.write_embedded_fonts();
        }
    }

    /// Write embedded fonts as @font-face declarations.
    fn write_embedded_fonts(&mut self) {
        self.write_indent();
        writeln!(self.output, "<defs>").unwrap();
        self.indent_level += 1;

        self.write_indent();
        writeln!(self.output, "<style type=\"text/css\">").unwrap();
        writeln!(self.output, "<![CDATA[").unwrap();

        for (font_family, font_data) in &self.config.embedded_fonts {
            // Determine font format from data (check for WOFF2/WOFF/OTF/TTF magic bytes)
            let (format, mime) = detect_font_format(font_data);

            // Encode font as base64
            let base64_data = base64_encode(font_data);

            writeln!(
                self.output,
                r#"@font-face {{
  font-family: '{font_family}';
  src: url('data:{mime};base64,{base64_data}') format('{format}');
  font-weight: normal;
  font-style: normal;
}}"#
            )
            .unwrap();
        }

        writeln!(self.output, "]]>").unwrap();
        self.write_indent();
        writeln!(self.output, "</style>").unwrap();

        self.indent_level -= 1;
        self.write_indent();
        writeln!(self.output, "</defs>").unwrap();
    }

    /// Write the SVG footer.
    fn write_footer(&mut self) {
        self.indent_level -= 1;
        writeln!(self.output, "</svg>").unwrap();
    }

    /// Write background rectangle.
    ///
    /// When a custom viewBox is set (e.g., for per-page export), the background
    /// is positioned at the viewBox origin so it fills the visible area.
    fn write_background(&mut self, color: peniko::Color) {
        self.write_indent();
        let width = self.format_coord(self.config.width);
        let height = self.format_coord(self.config.height);
        let color_str = color_to_svg(color);

        // When using a custom viewBox, position the background at the viewBox origin
        if let Some((vb_x, vb_y, _, _)) = self.config.view_box {
            let x = self.format_coord(vb_x);
            let y = self.format_coord(vb_y);
            writeln!(
                self.output,
                r#"<rect x="{x}" y="{y}" width="{width}" height="{height}" fill="{color_str}"/>"#
            )
            .unwrap();
        } else {
            writeln!(self.output, r#"<rect width="{width}" height="{height}" fill="{color_str}"/>"#).unwrap();
        }
    }

    /// Write glyph definitions for SMuFL characters.
    fn write_glyph_defs(&mut self) {
        self.write_indent();
        writeln!(self.output, "<defs>").unwrap();
        self.indent_level += 1;

        // Clone glyphs to avoid borrow issue
        let glyphs: Vec<char> = self.used_glyphs.iter().copied().collect();

        // For each used glyph, create a symbol definition
        // In a full implementation, these would be actual glyph paths
        for codepoint in glyphs {
            self.write_indent();
            let id = format!("glyph-{:04X}", codepoint as u32);
            writeln!(self.output, r#"<symbol id="{id}"><text>{}</text></symbol>"#, codepoint).unwrap();
        }

        self.indent_level -= 1;
        self.write_indent();
        writeln!(self.output, "</defs>").unwrap();
    }

    /// Write a scene node and its children.
    fn write_node(&mut self, node: &SceneNode, parent_transform: Affine) {
        if !node.visible {
            return;
        }

        let combined_transform = parent_transform * node.transform;
        let has_transform = !is_identity(&node.transform);
        let has_id = self.config.include_semantic_ids && node.id.is_some();
        let has_metadata = self.config.include_metadata && !node.metadata.is_empty();
        let (start, written, left_out) = (self.output.len(), self.written, self.left_out);

        // Determine if we need a group element
        let needs_group = has_transform || has_id || has_metadata || !node.children.is_empty();

        if needs_group {
            self.write_group_start(node);
        }

        // Write paint commands
        for cmd in &node.commands {
            if self.in_view(cmd, combined_transform) {
                self.written += 1;
                self.write_paint_command(cmd, combined_transform);
            } else {
                self.left_out += 1;
            }
        }

        // Write children
        for child in &node.children {
            self.write_node(child, combined_transform);
        }

        if needs_group {
            self.write_group_end();
        }
        // All of it outside the view: not even its group.
        if self.written == written && self.left_out > left_out {
            self.output.truncate(start);
        }
    }

    /// Write the opening tag of a group element.
    fn write_group_start(&mut self, node: &SceneNode) {
        self.write_indent();
        write!(self.output, "<g").unwrap();

        // Add semantic ID attributes
        if self.config.include_semantic_ids
            && let Some(id) = &node.id
        {
            self.write_semantic_attrs(id);
        }

        // Add metadata attributes (escape values for XML safety), in key
        // order: the metadata is a hash map, and the same scene must write
        // the same SVG (a snapshot of it changed from run to run).
        if self.config.include_metadata {
            let mut metadata: Vec<(&String, &String)> = node.metadata.iter().collect();
            metadata.sort_unstable();
            for (key, value) in metadata {
                let escaped_value = escape_xml(value);
                write!(self.output, r#" data-{key}="{escaped_value}""#).unwrap();
            }
        }

        // Add transform if non-identity
        if !is_identity(&node.transform) {
            let transform_str = transform_to_svg(&node.transform);
            if !transform_str.is_empty() {
                write!(self.output, r#" transform="{transform_str}""#).unwrap();
            }
        }

        writeln!(self.output, ">").unwrap();
        self.indent_level += 1;
    }

    /// Write the closing tag of a group element.
    fn write_group_end(&mut self) {
        self.indent_level -= 1;
        self.write_indent();
        writeln!(self.output, "</g>").unwrap();
    }

    /// Write semantic ID as data attributes.
    fn write_semantic_attrs(&mut self, id: &SemanticId) {
        for (attr, value) in id.to_svg_attributes() {
            let escaped_value = escape_xml(&value);
            write!(self.output, r#" {attr}="{escaped_value}""#).unwrap();
        }
    }

    /// Write a paint command as SVG.
    fn write_paint_command(&mut self, cmd: &PaintCommand, _transform: Affine) {
        self.write_indent();

        match cmd {
            PaintCommand::Fill { path, color, .. } => {
                let d = path_to_svg_d(path, self.config.precision);
                let fill = color_to_svg(*color);
                writeln!(self.output, r#"<path d="{d}" fill="{fill}"/>"#).unwrap();
            }

            PaintCommand::Stroke { path, color, width, .. } => {
                let d = path_to_svg_d(path, self.config.precision);
                let stroke = color_to_svg(*color);
                let w = self.format_coord(*width);
                writeln!(self.output, r#"<path d="{d}" fill="none" stroke="{stroke}" stroke-width="{w}"/>"#).unwrap();
            }

            PaintCommand::Glyph {
                codepoint,
                position,
                size,
                color,
            } => {
                // As its outline when asked: font outlines are y up.
                if let Some(outline) = &self.outline {
                    let precision = self.config.precision;
                    let d = self.glyph_paths.entry((*codepoint, (*size * 4.0).to_bits())).or_insert_with(|| {
                        outline(*codepoint, *size * 4.0)
                            .map(|path| path_to_svg_d(&(Affine::scale_non_uniform(1.0, -1.0) * path), precision))
                    });
                    if let Some(d) = d {
                        let (x, y) = (fixed(position.x, precision), fixed(position.y, precision));
                        writeln!(
                            self.output,
                            r#"<path d="{d}" transform="translate({x},{y})" fill="{}"/>"#,
                            color_to_svg(*color)
                        )
                        .unwrap();
                        return;
                    }
                }
                let x = self.format_coord(position.x);
                let y = self.format_coord(position.y);
                // SMuFL: 1 em = 4 staff spaces, so font_size = spatium * 4
                let font_size = self.format_coord(*size * 4.0);
                let fill = color_to_svg(*color);
                writeln!(
                    self.output,
                    r#"<text x="{x}" y="{y}" font-size="{font_size}" fill="{fill}" font-family="Bravura">{}</text>"#,
                    codepoint
                )
                .unwrap();
            }

            PaintCommand::Text {
                text,
                font_family,
                font_size,
                position,
                color,
                anchor,
                weight,
                style,
            } => {
                // As its outline when asked, placed by its anchor.
                if let Some(outline) = &self.text_outline {
                    let italic = matches!(style, FontStyle::Italic);
                    let precision = self.config.precision;
                    let (d, width) = self
                        .text_paths
                        .entry((text.clone(), font_family.clone(), font_size.to_bits(), italic))
                        .or_insert_with(|| {
                            let (path, width) = outline(text, font_family, *font_size, italic);
                            (path_to_svg_d(&(Affine::scale_non_uniform(1.0, -1.0) * path), precision), width)
                        });
                    let shift = match anchor {
                        TextAnchor::Start => 0.0,
                        TextAnchor::Middle => -*width / 2.0,
                        TextAnchor::End => -*width,
                    };
                    let (x, y) = (fixed(position.x + shift, precision), fixed(position.y, precision));
                    writeln!(
                        self.output,
                        r#"<path d="{d}" transform="translate({x},{y})" fill="{}"/>"#,
                        color_to_svg(*color)
                    )
                    .unwrap();
                    return;
                }
                let x = self.format_coord(position.x);
                let y = self.format_coord(position.y);
                let size = self.format_coord(*font_size);
                let fill = color_to_svg(*color);
                let anchor_str = text_anchor_to_svg(*anchor);
                let weight_str = font_weight_to_svg(*weight);
                let style_str = font_style_to_svg(*style);

                let escaped_font = escape_xml(font_family);
                write!(
                    self.output,
                    r#"<text x="{x}" y="{y}" font-size="{size}" font-family="{escaped_font}""#
                )
                .unwrap();
                write!(self.output, r#" fill="{fill}""#).unwrap();

                if anchor_str != "start" {
                    write!(self.output, r#" text-anchor="{anchor_str}""#).unwrap();
                }
                if weight_str != "normal" {
                    write!(self.output, r#" font-weight="{weight_str}""#).unwrap();
                }
                if style_str != "normal" {
                    write!(self.output, r#" font-style="{style_str}""#).unwrap();
                }

                writeln!(self.output, ">{}</text>", escape_xml(text)).unwrap();
            }

            PaintCommand::Line {
                start, end, width, color, ..
            } => {
                let x1 = self.format_coord(start.x);
                let y1 = self.format_coord(start.y);
                let x2 = self.format_coord(end.x);
                let y2 = self.format_coord(end.y);
                let w = self.format_coord(*width);
                let stroke = color_to_svg(*color);
                writeln!(
                    self.output,
                    r#"<line x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}" stroke="{stroke}" stroke-width="{w}"/>"#
                )
                .unwrap();
            }

            PaintCommand::Rect {
                rect,
                fill,
                stroke,
                stroke_width,
                corner_radius,
            } => {
                let x = self.format_coord(rect.x0);
                let y = self.format_coord(rect.y0);
                let w = self.format_coord(rect.width());
                let h = self.format_coord(rect.height());

                let fill_str = fill.map_or("none".to_string(), color_to_svg);
                let mut attrs = format!(r#"x="{x}" y="{y}" width="{w}" height="{h}" fill="{fill_str}""#);

                if let Some(stroke_color) = stroke {
                    let stroke_str = color_to_svg(*stroke_color);
                    let sw = self.format_coord(*stroke_width);
                    write!(attrs, r#" stroke="{stroke_str}" stroke-width="{sw}""#).unwrap();
                }

                if let Some(radius) = corner_radius {
                    let r = self.format_coord(*radius);
                    write!(attrs, r#" rx="{r}""#).unwrap();
                }

                writeln!(self.output, r#"<rect {attrs}/>"#).unwrap();
            }

            PaintCommand::Circle {
                center,
                radius,
                fill,
                stroke,
                stroke_width,
            } => {
                let cx = self.format_coord(center.x);
                let cy = self.format_coord(center.y);
                let r = self.format_coord(*radius);

                let fill_str = fill.map_or("none".to_string(), color_to_svg);
                let mut attrs = format!(r#"cx="{cx}" cy="{cy}" r="{r}" fill="{fill_str}""#);

                if let Some(stroke_color) = stroke {
                    let stroke_str = color_to_svg(*stroke_color);
                    let sw = self.format_coord(*stroke_width);
                    write!(attrs, r#" stroke="{stroke_str}" stroke-width="{sw}""#).unwrap();
                }

                writeln!(self.output, r#"<circle {attrs}/>"#).unwrap();
            }

            PaintCommand::Ellipse {
                center,
                radius_x,
                radius_y,
                fill,
                stroke,
                stroke_width,
            } => {
                let cx = self.format_coord(center.x);
                let cy = self.format_coord(center.y);
                let rx = self.format_coord(*radius_x);
                let ry = self.format_coord(*radius_y);

                let fill_str = fill.map_or("none".to_string(), color_to_svg);
                let mut attrs = format!(r#"cx="{cx}" cy="{cy}" rx="{rx}" ry="{ry}" fill="{fill_str}""#);

                if let Some(stroke_color) = stroke {
                    let stroke_str = color_to_svg(*stroke_color);
                    let sw = self.format_coord(*stroke_width);
                    write!(attrs, r#" stroke="{stroke_str}" stroke-width="{sw}""#).unwrap();
                }

                writeln!(self.output, r#"<ellipse {attrs}/>"#).unwrap();
            }
        }
    }

    /// Write indentation.
    fn write_indent(&mut self) {
        if self.config.pretty_print {
            for _ in 0..self.indent_level {
                self.output.push_str("  ");
            }
        }
    }

    /// Format a coordinate with the configured precision.
    fn format_coord(&self, value: f64) -> String {
        fixed(value, self.config.precision)
    }
}

/// `x` with `digits` after the point.
fn fixed(x: f64, digits: u8) -> String {
    let mut out = String::with_capacity(10);
    push_fixed(&mut out, x, digits);
    out
}

/// Where a piece of a scene draws, as near as can be told without the fonts.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Reach {
    /// Nothing is drawn.
    Nothing,
    /// All of it is in here.
    Within(kurbo::Rect),
    /// Something in it can't be told: anywhere.
    Anywhere,
}

impl Reach {
    /// All `node` draws, under `parent`.
    fn of(node: &SceneNode, parent: Affine) -> Self {
        if !node.visible {
            return Self::Nothing;
        }
        let transform = parent * node.transform;
        let commands = node
            .commands
            .iter()
            .map(|command| reach(command, transform).map_or(Self::Anywhere, Self::Within));
        commands
            .chain(node.children.iter().map(|child| Self::of(child, transform)))
            .fold(Self::Nothing, Self::and)
    }

    fn and(self, other: Self) -> Self {
        match (self, other) {
            (Self::Nothing, reach) | (reach, Self::Nothing) => reach,
            (Self::Within(a), Self::Within(b)) => Self::Within(a.union(b)),
            _ => Self::Anywhere,
        }
    }

    /// Whether some of it may draw in `view` (none: everything is in view).
    fn meets(self, view: Option<(f64, f64, f64, f64)>) -> bool {
        match (self, view) {
            (Self::Nothing, _) => false,
            (Self::Anywhere, _) | (_, None) => true,
            (Self::Within(bounds), Some((x, y, w, h))) => bounds.x0 <= x + w && bounds.x1 >= x && bounds.y0 <= y + h && bounds.y1 >= y,
        }
    }
}

/// How far `command` (placed by `transform`) reaches, from its size alone and
/// so well over: a wide name, a tall clef. Pages are far apart beside it.
/// None when it can't be told.
fn reach(command: &PaintCommand, transform: Affine) -> Option<kurbo::Rect> {
    let bounds = command.estimated_bounds()?;
    let over = match command {
        PaintCommand::Text { font_size, .. } => (bounds.width() / 2.0 + font_size, *font_size),
        PaintCommand::Glyph { size, .. } => (size * 4.0, size * 4.0),
        _ => (4.0, 4.0),
    };
    Some(transform.transform_rect_bbox(bounds.inflate(over.0, over.1)))
}

/// Convert a Color to SVG color string.
fn color_to_svg(color: peniko::Color) -> String {
    let rgba = color.to_rgba8();
    if rgba.a == 255 {
        format!("#{:02x}{:02x}{:02x}", rgba.r, rgba.g, rgba.b)
    } else {
        format!("rgba({},{},{},{:.2})", rgba.r, rgba.g, rgba.b, rgba.a as f64 / 255.0)
    }
}

/// Convert an affine transform to SVG transform string.
fn transform_to_svg(transform: &Affine) -> String {
    let [a, b, c, d, e, f] = transform.as_coeffs();

    // Check for simple translation
    let translation = get_translation(transform);
    let tx = translation.x;
    let ty = translation.y;

    if (tx.abs() > 0.001 || ty.abs() > 0.001) && (a - 1.0).abs() < 0.001 && (d - 1.0).abs() < 0.001 && b.abs() < 0.001 && c.abs() < 0.001 {
        let mut out = String::with_capacity(28);
        out.push_str("translate(");
        push_fixed(&mut out, tx, 2);
        out.push(',');
        push_fixed(&mut out, ty, 2);
        out.push(')');
        return out;
    }

    // General matrix
    let mut out = String::with_capacity(56);
    out.push_str("matrix(");
    for (n, (value, digits)) in [(a, 4), (b, 4), (c, 4), (d, 4), (e, 2), (f, 2)].into_iter().enumerate() {
        if n > 0 {
            out.push(',');
        }
        push_fixed(&mut out, value, digits);
    }
    out.push(')');
    out
}

/// Convert a BezPath to SVG path data.
fn path_to_svg_d(path: &kurbo::BezPath, precision: u8) -> String {
    use kurbo::PathEl;

    let prec = precision;
    let mut d = String::with_capacity(path.elements().len() * 12);
    let mut pair = |d: &mut String, p: kurbo::Point| {
        push_fixed(d, p.x, prec);
        d.push(',');
        push_fixed(d, p.y, prec);
    };

    for el in path.elements() {
        match el {
            PathEl::MoveTo(p) => {
                d.push('M');
                pair(&mut d, *p);
            }
            PathEl::LineTo(p) => {
                d.push('L');
                pair(&mut d, *p);
            }
            PathEl::QuadTo(p1, p2) => {
                d.push('Q');
                pair(&mut d, *p1);
                d.push(',');
                pair(&mut d, *p2);
            }
            PathEl::CurveTo(p1, p2, p3) => {
                d.push('C');
                pair(&mut d, *p1);
                d.push(',');
                pair(&mut d, *p2);
                d.push(',');
                pair(&mut d, *p3);
            }
            PathEl::ClosePath => {
                d.push('Z');
            }
        }
    }

    d
}

/// `x` written with `prec` decimals, as `{:.prec$}` writes it, but as integer
/// arithmetic: formatting a float to exact decimals is the slowest thing a
/// page's SVG does (tens of thousands of numbers), and a number that isn't
/// huge needs none of that. Only a value exactly between two roundings can
/// differ from the standard formatter, by the last digit.
fn push_fixed(d: &mut String, x: f64, prec: u8) {
    use std::fmt::Write as _;
    const POWERS: [f64; 7] = [1.0, 10.0, 100.0, 1e3, 1e4, 1e5, 1e6];
    let Some(&scale) = POWERS.get(usize::from(prec)) else {
        write!(d, "{x:.prec$}", prec = usize::from(prec)).unwrap();
        return;
    };
    let scaled = x.abs() * scale;
    if !scaled.is_finite() || scaled >= 9.0e15 {
        write!(d, "{x:.prec$}", prec = usize::from(prec)).unwrap();
        return;
    }
    if x.is_sign_negative() {
        d.push('-');
    }
    let whole_scaled = scaled.round() as u64;
    let per = scale as u64;
    push_digits(d, whole_scaled / per, 1);
    if prec > 0 {
        d.push('.');
        push_digits(d, whole_scaled % per, usize::from(prec));
    }
}

/// `n` in decimal, padded with zeros to at least `width` digits.
fn push_digits(d: &mut String, mut n: u64, width: usize) {
    let mut digits = [b'0'; 20];
    let mut at = digits.len();
    while n > 0 {
        at -= 1;
        digits[at] = b'0' + (n % 10) as u8;
        n /= 10;
    }
    at = at.min(digits.len() - width.min(digits.len()));
    d.push_str(std::str::from_utf8(&digits[at..]).unwrap_or("0"));
}

/// Convert text anchor to SVG attribute value.
fn text_anchor_to_svg(anchor: crate::engraver::scene::paint::TextAnchor) -> &'static str {
    use crate::engraver::scene::paint::TextAnchor;
    match anchor {
        TextAnchor::Start => "start",
        TextAnchor::Middle => "middle",
        TextAnchor::End => "end",
    }
}

/// Convert font weight to SVG attribute value.
fn font_weight_to_svg(weight: crate::engraver::scene::paint::FontWeight) -> String {
    use crate::engraver::scene::paint::FontWeight;
    match weight {
        FontWeight::Normal => "normal".to_string(),
        FontWeight::Bold => "bold".to_string(),
        FontWeight::Light => "300".to_string(),
        FontWeight::Custom(w) => w.to_string(),
    }
}

/// Convert font style to SVG attribute value.
fn font_style_to_svg(style: crate::engraver::scene::paint::FontStyle) -> &'static str {
    use crate::engraver::scene::paint::FontStyle;
    match style {
        FontStyle::Normal => "normal",
        FontStyle::Italic => "italic",
        FontStyle::Oblique => "oblique",
    }
}

/// Escape XML special characters.
fn escape_xml(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '&' => escaped.push_str("&amp;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            // No XML has these, escaped or not: a page with one can't be read.
            '\u{0}'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => {}
            _ => escaped.push(c),
        }
    }
    escaped
}

/// Detect font format from magic bytes.
/// Returns (format_name, mime_type).
fn detect_font_format(data: &[u8]) -> (&'static str, &'static str) {
    if data.len() < 4 {
        return ("opentype", "font/otf");
    }

    match &data[0..4] {
        // WOFF2
        [0x77, 0x4F, 0x46, 0x32] => ("woff2", "font/woff2"),
        // WOFF
        [0x77, 0x4F, 0x46, 0x46] => ("woff", "font/woff"),
        // OTF/CFF
        [0x4F, 0x54, 0x54, 0x4F] => ("opentype", "font/otf"),
        // TTF
        [0x00, 0x01, 0x00, 0x00] => ("truetype", "font/ttf"),
        // TTF (also common)
        [0x74, 0x72, 0x75, 0x65] => ("truetype", "font/ttf"),
        _ => ("opentype", "font/otf"),
    }
}

/// Encode bytes as base64 string.
fn base64_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    let mut result = String::with_capacity(data.len().div_ceil(3) * 4);

    for chunk in data.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = chunk.get(1).copied().unwrap_or(0) as usize;
        let b2 = chunk.get(2).copied().unwrap_or(0) as usize;

        result.push(ALPHABET[b0 >> 2] as char);
        result.push(ALPHABET[((b0 & 0x03) << 4) | (b1 >> 4)] as char);

        if chunk.len() > 1 {
            result.push(ALPHABET[((b1 & 0x0F) << 2) | (b2 >> 6)] as char);
        } else {
            result.push('=');
        }

        if chunk.len() > 2 {
            result.push(ALPHABET[b2 & 0x3F] as char);
        } else {
            result.push('=');
        }
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engraver::scene::id::ElementType;
    use kurbo::{Point, Rect};
    use peniko::Color;

    /// Two pages side by side, a mark on each and one across the gap.
    fn two_pages() -> SceneNode {
        let mark = |name: &str, x: f64| {
            let mut node = SceneNode::group(SemanticId::measure(1)).with_transform(Affine::translate((x, 10.0)));
            node.metadata.insert("name".into(), name.into());
            node.commands
                .push(PaintCommand::filled_rect(Rect::new(0.0, 0.0, 20.0, 5.0), Color::BLACK));
            node
        };
        let mut scene = SceneNode::new();
        for (name, x) in [("one", 10.0), ("two", 310.0), ("across", 95.0)] {
            scene.add_child(mark(name, x));
        }
        scene
    }

    #[test]
    fn a_page_holds_what_draws_on_it_and_nothing_of_another() {
        let svg = |x: f64| SvgSerializer::new(SvgExportConfig::for_page(x, 0.0, 100.0, 100.0)).serialize(&two_pages());
        let (one, two) = (svg(0.0), svg(300.0));
        assert!(one.contains("one") && one.contains("across") && !one.contains("two"), "{one}");
        assert!(two.contains("two") && !two.contains("one") && !two.contains("across"), "{two}");
        assert_eq!(
            one.matches("<g").count(),
            one.matches("</g>").count(),
            "what's left out leaves no half of a group"
        );
    }

    #[test]
    fn a_page_in_pieces_is_one_for_each_element_on_it() {
        let mut writer = SvgSerializer::new(SvgExportConfig::default());
        let on = |x: f64| SvgExportConfig::for_page(x, 0.0, 100.0, 100.0).drawing_only();
        let pieces = writer.on_page(on(0.0)).pieces(&two_pages());
        assert_eq!(pieces.len(), 2, "{pieces:?}");
        assert!(pieces.iter().all(|piece| !piece.contains("data-")), "the drawing alone: {pieces:?}");
        assert_eq!(writer.on_page(on(300.0)).pieces(&two_pages()).len(), 1);
        let moved = two_pages().with_transform(Affine::translate((300.0, 0.0)));
        assert_eq!(
            writer.on_page(on(300.0)).pieces(&moved).len(),
            2,
            "placed by the scene's own transform"
        );
        assert_eq!(writer.on_page(on(0.0)).pieces(&moved).len(), 0);
    }

    #[test]
    fn test_empty_scene() {
        let config = SvgExportConfig::default();
        let mut serializer = SvgSerializer::new(config);

        let scene = SceneNode::group(SemanticId::page(1));
        let svg = serializer.serialize(&scene);

        assert!(svg.contains(r#"<svg xmlns="http://www.w3.org/2000/svg""#));
        assert!(svg.contains("</svg>"));
        assert!(svg.contains(r#"data-type="page""#));
    }

    #[test]
    fn test_semantic_ids() {
        let config = SvgExportConfig {
            include_semantic_ids: true,
            ..Default::default()
        };
        let mut serializer = SvgSerializer::new(config);

        let mut scene = SceneNode::group(SemanticId::measure(1));
        scene.add_child(SceneNode::leaf(
            SemanticId::new(ElementType::Note, 42).with_attribute("pitch", "C4"),
            vec![],
        ));

        let svg = serializer.serialize(&scene);

        assert!(svg.contains(r#"data-type="measure""#));
        assert!(svg.contains(r#"data-measure="1""#));
        assert!(svg.contains(r#"data-type="note""#));
        assert!(svg.contains(r#"data-pitch="C4""#));
    }

    #[test]
    fn test_line_command() {
        let config = SvgExportConfig::default();
        let mut serializer = SvgSerializer::new(config);

        let scene = SceneNode::anonymous_leaf(vec![PaintCommand::line(
            Point::new(0.0, 0.0),
            Point::new(100.0, 0.0),
            Color::BLACK,
            1.0,
        )]);

        let svg = serializer.serialize(&scene);

        assert!(svg.contains(r#"<line"#));
        assert!(svg.contains(r#"x1="0.00""#));
        assert!(svg.contains(r#"x2="100.00""#));
        assert!(svg.contains("stroke=\"#000000\""));
    }

    #[test]
    fn test_rect_command() {
        let config = SvgExportConfig::default();
        let mut serializer = SvgSerializer::new(config);

        let scene = SceneNode::anonymous_leaf(vec![PaintCommand::filled_rect(Rect::new(10.0, 20.0, 50.0, 40.0), Color::BLACK)]);

        let svg = serializer.serialize(&scene);

        assert!(svg.contains(r#"<rect"#));
        assert!(svg.contains(r#"x="10.00""#));
        assert!(svg.contains(r#"y="20.00""#));
        assert!(svg.contains(r#"width="40.00""#));
        assert!(svg.contains(r#"height="20.00""#));
    }

    #[test]
    fn test_text_command() {
        let config = SvgExportConfig::default();
        let mut serializer = SvgSerializer::new(config);

        let scene = SceneNode::anonymous_leaf(vec![PaintCommand::text(
            "Hello",
            "Arial",
            12.0,
            Point::new(10.0, 20.0),
            Color::BLACK,
        )]);

        let svg = serializer.serialize(&scene);

        assert!(svg.contains(r#"<text"#));
        assert!(svg.contains(r#"font-family="Arial""#));
        assert!(svg.contains(">Hello</text>"));
    }

    #[test]
    fn test_glyph_command() {
        let config = SvgExportConfig::default();
        let mut serializer = SvgSerializer::new(config);

        let scene = SceneNode::anonymous_leaf(vec![PaintCommand::glyph(
            '\u{E0A4}', // SMuFL black notehead
            Point::new(50.0, 100.0),
            20.0,
            Color::BLACK,
        )]);

        let svg = serializer.serialize(&scene);

        assert!(svg.contains(r#"<text"#));
        assert!(svg.contains(r#"font-family="Bravura""#));
    }

    #[test]
    fn test_transform() {
        let config = SvgExportConfig::default();
        let mut serializer = SvgSerializer::new(config);

        let mut scene = SceneNode::group(SemanticId::page(1));
        scene.transform = Affine::translate((100.0, 50.0));

        let svg = serializer.serialize(&scene);

        assert!(svg.contains(r#"transform="translate(100.00,50.00)""#));
    }

    #[test]
    fn test_invisible_node_excluded() {
        let config = SvgExportConfig::default();
        let mut serializer = SvgSerializer::new(config);

        let mut scene = SceneNode::group(SemanticId::page(1));
        let mut invisible = SceneNode::leaf(
            SemanticId::new(ElementType::Note, 1),
            vec![PaintCommand::filled_rect(Rect::new(0.0, 0.0, 10.0, 10.0), Color::BLACK)],
        );
        invisible.visible = false;
        scene.add_child(invisible);

        let svg = serializer.serialize(&scene);

        // Should not contain the note element
        assert!(!svg.contains(r#"data-type="note""#));
    }

    #[test]
    fn test_escape_xml() {
        assert_eq!(escape_xml("a < b"), "a &lt; b");
        assert_eq!(escape_xml("a\u{b}b\u{1}\tc"), "ab\tc");
        assert_eq!(escape_xml("a > b"), "a &gt; b");
        assert_eq!(escape_xml("a & b"), "a &amp; b");
        assert_eq!(escape_xml(r#"a "b""#), "a &quot;b&quot;");
    }

    #[test]
    fn test_color_to_svg() {
        assert_eq!(color_to_svg(Color::BLACK), "#000000");
        assert_eq!(color_to_svg(Color::WHITE), "#ffffff");
        assert_eq!(color_to_svg(Color::from_rgba8(255, 0, 0, 128)), "rgba(255,0,0,0.50)");
    }

    #[test]
    fn the_same_scene_writes_the_same_svg_its_metadata_in_key_order() {
        let scene = SceneNode::leaf(SemanticId::new(ElementType::Clef, 1), vec![])
            .with_metadata("page", "1")
            .with_metadata("clef-type", "Bass")
            .with_metadata("measure", "3");
        let svg = SvgSerializer::new(SvgExportConfig::default()).serialize(&scene);
        let (clef, measure, page) = (
            svg.find("data-clef-type").unwrap(),
            svg.find("data-measure").unwrap(),
            svg.find("data-page").unwrap(),
        );
        assert!(clef < measure && measure < page, "{svg}");
    }

    #[test]
    fn test_metadata_attributes() {
        let config = SvgExportConfig::default();
        let mut serializer = SvgSerializer::new(config);

        let scene = SceneNode::leaf(SemanticId::new(ElementType::Clef, 1), vec![]).with_metadata("clef-type", "Treble");

        let svg = serializer.serialize(&scene);

        assert!(svg.contains(r#"data-clef-type="Treble""#));
    }

    #[test]
    fn a_number_is_written_as_the_standard_formatter_writes_it() {
        let mut worst = 0.0_f64;
        for n in -3000..3000 {
            // Values off the exact halves, where the two roundings may part by a digit.
            let x = f64::from(n) * 0.0173 + 0.00031;
            for prec in 0..=4_u8 {
                let mut mine = String::new();
                push_fixed(&mut mine, x, prec);
                let theirs = format!("{x:.p$}", p = usize::from(prec));
                assert_eq!(mine, theirs, "{x} at {prec}");
                worst = worst.max((mine.parse::<f64>().unwrap() - x).abs());
            }
        }
        assert!(worst < 0.5);
        for (x, want) in [
            (0.0, "0.00"),
            (-0.0, "-0.00"),
            (-0.001, "-0.00"),
            (1234567.891, "1234567.89"),
            (f64::NAN, "NaN"),
            (1e300, format!("{:.2}", 1e300).as_str()),
        ] {
            let mut out = String::new();
            push_fixed(&mut out, x, 2);
            assert_eq!(out, want, "{x}");
        }
    }

    #[test]
    fn a_repeated_outline_is_written_once_and_placed_by_a_transform() {
        use crate::engraver::scene::paint::PaintCommand;
        let square = |size: f64| {
            let mut path = BezPath::new();
            path.move_to((0.0, 0.0));
            path.line_to((size, 0.0));
            path.line_to((size, size));
            path.close_path();
            Some(path)
        };
        let glyph = |at: f64| PaintCommand::Glyph {
            codepoint: 'x',
            position: kurbo::Point::new(at, 20.0),
            size: 2.0,
            color: Color::BLACK,
        };
        let scene = SceneNode::anonymous_leaf(vec![glyph(10.0), glyph(30.0)]);
        let svg = SvgSerializer::new(SvgExportConfig::default())
            .with_glyph_outlines(move |_, size| square(size))
            .serialize(&scene);
        let paths: Vec<&str> = svg.lines().map(str::trim).filter(|line| line.starts_with("<path")).collect();
        assert_eq!(paths.len(), 2, "{svg}");
        assert!(
            paths[0].contains(r#"transform="translate(10.00,20.00)""#) && paths[1].contains(r#"transform="translate(30.00,20.00)""#),
            "{svg}"
        );
        let data = |line: &str| line.split("d=\"").nth(1).and_then(|rest| rest.split('"').next()).map(str::to_owned);
        assert_eq!(data(paths[0]), data(paths[1]), "the same outline");
        assert!(
            data(paths[0]).is_some_and(|d| d.contains("L8.00,-8.00")),
            "y up, as outlines are: {svg}"
        );
    }
}
