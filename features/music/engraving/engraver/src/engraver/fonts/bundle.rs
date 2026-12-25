//! Chart Font Bundle
//!
//! Provides a single source of truth for all fonts needed by the chart layout
//! and rendering pipeline. Both the REAPER extension and web app should use this
//! bundle to guarantee identical font configuration.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::engraver::layout::chart::ChartLayoutEngine;
#[cfg(feature = "paint")]
use crate::engraver::renderer::scene_renderer::VelloSceneRenderer;
use crate::engraver::style::MStyle;

use super::SMuFLFont;

// Embedded fonts — single source of truth for the entire workspace
static LELAND_FONT_BYTES: &[u8] = include_bytes!("../../../fonts/Leland.otf");
static LELAND_METADATA_BYTES: &[u8] = include_bytes!("../../../fonts/leland_metadata.json");
static LELAND_TEXT_FONT_BYTES: &[u8] = include_bytes!("../../../fonts/LelandText.otf");
static BRAVURA_FONT_BYTES: &[u8] = include_bytes!("../../../fonts/Bravura.otf");
pub(crate) static FREESANS_FONT_BYTES: &[u8] = include_bytes!("../../../fonts/FreeSans.ttf");
/// FreeSans Oblique (same FreeFont release as FreeSans) — the lyric lane's
/// italic. Its internal family is `FreeSans`, so `font-family="FreeSans"
/// font-style="italic"` resolves to it wherever it is loaded.
pub(crate) static FREESANS_OBLIQUE_FONT_BYTES: &[u8] = include_bytes!("../../../fonts/FreeSansOblique.ttf");
static MUSEJAZZ_FONT_BYTES: &[u8] = include_bytes!("../../../fonts/MuseJazz.otf");
static MUSEJAZZ_TEXT_FONT_BYTES: &[u8] = include_bytes!("../../../fonts/MuseJazzText.otf");
static CHICAGO_FLF_FONT_BYTES: &[u8] = include_bytes!("../../../fonts/ChicagoFLF.ttf");

/// All fonts needed for chart layout and rendering, bundled together.
///
/// This ensures both the REAPER extension and web app use exactly the same
/// fonts with the same configuration, making it impossible for them to diverge.
///
/// # Font roles
/// - **Text font** (`MuseJazz Text`): chord-symbol letters + numerals
///   (the jazz-style text font that pairs with MuseJazz the music font).
/// - **Symbol font** (`Leland`): SMuFL music notation font for noteheads,
///   rests, accidentals, and other music symbols. (MuseScore 4 default.)
/// - **Aux font** (`ChicagoFLF`): titles, headings, and other "regular
///   document text". A free Chicago revival by Robin Casady (public
///   domain) — matches the look of Tom Brooks-era Mac/Finale charts.
/// - **MuseJazz** (the music font): kept available for places that want
///   SMuFL-style jazz glyphs (cued in via PUA codepoints).
/// - **Leland Text**: kept available as a chord-symbol alternate and as a
///   fallback for SMuFL-text in case a chart references it directly.
pub struct ChartFontBundle {
    smufl_font: SMuFLFont<'static>,
    /// MuseJazz Text — chord symbol measurement + letter rendering.
    text_font_data: Arc<Vec<u8>>,
    /// MuseJazz — companion music font; chord-symbol PUA glyphs.
    musejazz_font_data: Arc<Vec<u8>>,
    /// Leland — SMuFL music notation symbols
    symbol_font_data: Arc<Vec<u8>>,
    /// ChicagoFLF — default document text font (titles / headings).
    aux_font_data: Arc<Vec<u8>>,
    /// Leland Text — alternate text font kept available by name.
    leland_text_font_data: Arc<Vec<u8>>,
    /// Bravura — kept available as a fallback / alternate SMuFL font
    bravura_font_data: Arc<Vec<u8>>,
    /// FreeSans — kept as a generic sans-serif fallback
    freesans_font_data: Arc<Vec<u8>>,
    /// FreeSans Oblique — lyrics (`FreeSans`, italic).
    freesans_oblique_font_data: Arc<Vec<u8>>,
    /// Outlines already drawn, by what asked for them: a page repeats the
    /// same few glyphs and chord names hundreds of times, and each outline
    /// used to be cut from the font again every time (most of the time a
    /// page took to put in a window).
    outlines: Mutex<Outlines>,
}

/// What [`ChartFontBundle::glyph_outline`] and [`ChartFontBundle::text_outline`] answered.
#[derive(Default)]
struct Outlines {
    glyphs: HashMap<(char, u64), Option<kurbo::BezPath>>,
    texts: HashMap<(String, String, u64, bool), (kurbo::BezPath, f64)>,
    /// Each glyph's ink in staff spaces ([`ChartFontBundle::glyph_ink`]).
    inks: HashMap<char, Option<kurbo::Rect>>,
}

impl ChartFontBundle {
    /// Create a new font bundle with all embedded fonts loaded.
    ///
    /// # Errors
    /// Returns an error if the embedded Bravura font or metadata cannot be parsed.
    pub fn new() -> Result<Self, String> {
        let smufl_font = SMuFLFont::from_reader(LELAND_FONT_BYTES, std::io::Cursor::new(LELAND_METADATA_BYTES))
            .map_err(|e| format!("Failed to load Leland font: {e}"))?;

        Ok(Self {
            smufl_font,
            text_font_data: Arc::new(MUSEJAZZ_TEXT_FONT_BYTES.to_vec()),
            musejazz_font_data: Arc::new(MUSEJAZZ_FONT_BYTES.to_vec()),
            symbol_font_data: Arc::new(LELAND_FONT_BYTES.to_vec()),
            aux_font_data: Arc::new(CHICAGO_FLF_FONT_BYTES.to_vec()),
            leland_text_font_data: Arc::new(LELAND_TEXT_FONT_BYTES.to_vec()),
            bravura_font_data: Arc::new(BRAVURA_FONT_BYTES.to_vec()),
            freesans_font_data: Arc::new(FREESANS_FONT_BYTES.to_vec()),
            freesans_oblique_font_data: Arc::new(FREESANS_OBLIQUE_FONT_BYTES.to_vec()),
            outlines: Mutex::new(Outlines::default()),
        })
    }

    /// Get the loaded SMuFL font (Bravura).
    #[must_use]
    pub fn smufl_font(&self) -> &SMuFLFont<'static> {
        &self.smufl_font
    }

    /// The outline of SMuFL glyph `codepoint` at `font_size` (points, y up
    /// as fonts are): from the primary SMuFL face, else from Bravura (the
    /// primary face lacks the slash noteheads every bar of a rhythm chart
    /// draws), as the paint tier finds it. For drawing a page where the
    /// music fonts aren't installed (an SVG put in a window).
    #[must_use]
    pub fn glyph_outline(&self, codepoint: char, font_size: f64) -> Option<kurbo::BezPath> {
        let key = (codepoint, font_size.to_bits());
        let known = self.outlines.lock().ok().and_then(|outlines| outlines.glyphs.get(&key).cloned());
        if let Some(known) = known {
            return known;
        }
        let outline = self.cut_glyph(codepoint, font_size);
        if let Ok(mut outlines) = self.outlines.lock() {
            outlines.glyphs.insert(key, outline.clone());
        }
        outline
    }

    /// The ink of SMuFL glyph `codepoint` in staff spaces about its origin, y
    /// down as pages are: what a layout keeps other marks clear of.
    #[must_use]
    pub fn glyph_ink(&self, codepoint: char) -> Option<kurbo::Rect> {
        use kurbo::Shape as _;
        // A music font's em is four staff spaces.
        const EM_SPACES: f64 = 4.0;
        if let Some(known) = self
            .outlines
            .lock()
            .ok()
            .and_then(|outlines| outlines.inks.get(&codepoint).copied())
        {
            return known;
        }
        let ink = self.cut_glyph(codepoint, EM_SPACES).map(|path| {
            let up = path.bounding_box();
            kurbo::Rect::new(up.x0, -up.y1, up.x1, -up.y0)
        });
        if let Ok(mut outlines) = self.outlines.lock() {
            outlines.inks.insert(codepoint, ink);
        }
        ink
    }

    fn cut_glyph(&self, codepoint: char, font_size: f64) -> Option<kurbo::BezPath> {
        self.smufl_font.get_glyph_path(codepoint, font_size).or_else(|| {
            let font = skrifa::FontRef::new(self.bravura_font_data.as_slice()).ok()?;
            SMuFLFont::outline_of(&font, codepoint, font_size)
        })
    }

    /// `text` in `family` at `font_size` points as one outline (y up, from
    /// its start on the baseline) and its advance: glyph by glyph, the
    /// family's face found as the SVG export names them
    /// ([`Self::embeddable_fonts`]; a family list's first known name;
    /// FreeSans, its oblique when `italic`, for any other), a character the
    /// face lacks from FreeSans. No kerning or shaping: the chart's text is
    /// short Latin with music symbols. For drawing a page where these
    /// fonts aren't installed.
    #[must_use]
    pub fn text_outline(&self, text: &str, family: &str, font_size: f64, italic: bool) -> (kurbo::BezPath, f64) {
        let key = (text.to_owned(), family.to_owned(), font_size.to_bits(), italic);
        let known = self.outlines.lock().ok().and_then(|outlines| outlines.texts.get(&key).cloned());
        if let Some(known) = known {
            return known;
        }
        let outline = self.cut_text(text, family, font_size, italic);
        if let Ok(mut outlines) = self.outlines.lock() {
            outlines.texts.insert(key, outline.clone());
        }
        outline
    }

    fn cut_text(&self, text: &str, family: &str, font_size: f64, italic: bool) -> (kurbo::BezPath, f64) {
        use skrifa::MetadataProvider as _;
        let fonts = self.embeddable_fonts();
        let named = family
            .split(',')
            .map(|name| name.trim().trim_matches(['"', '\'']))
            .find_map(|name| fonts.iter().find(|(known, _)| *known == name).map(|(_, data)| data.clone()));
        let sans = if italic {
            self.freesans_oblique_font_data.clone()
        } else {
            self.freesans_font_data.clone()
        };
        let face = named.unwrap_or_else(|| sans.clone());
        let (Ok(face), Ok(sans)) = (skrifa::FontRef::new(face.as_slice()), skrifa::FontRef::new(sans.as_slice())) else {
            return (kurbo::BezPath::new(), 0.0);
        };
        let size = skrifa::instance::Size::new(font_size as f32);
        let mut out = kurbo::BezPath::new();
        let mut x = 0.0;
        for c in in_drawn_order(text).chars() {
            let font = if face.charmap().map(c).is_some() { &face } else { &sans };
            let Some(glyph) = font.charmap().map(c) else {
                // No face has it: an empty box, so a word isn't missing
                // letters with nothing to say so.
                if !takes_no_room(c) {
                    let left = x + font_size * 0.08;
                    let edge = kurbo::Rect::new(left, -font_size * 0.7, left + font_size * 0.44, 0.0);
                    out.extend(kurbo::Shape::path_elements(&edge, 0.1));
                    // Wound the other way, so it is a hole.
                    let hole = edge.inset(-font_size * 0.05);
                    out.extend(kurbo::Shape::to_path(&hole, 0.1).reverse_subpaths());
                    x += font_size * 0.6;
                }
                continue;
            };
            if let Some(path) = SMuFLFont::outline_of(font, c, font_size) {
                out.extend(kurbo::Affine::translate((x, 0.0)) * path);
            }
            x += f64::from(
                font.glyph_metrics(size, skrifa::prelude::LocationRef::default())
                    .advance_width(glyph)
                    .unwrap_or(0.0),
            );
        }
        (out, x)
    }

    /// Get the text/chord font data (MuseJazzText).
    #[must_use]
    pub fn text_font_data(&self) -> &Arc<Vec<u8>> {
        &self.text_font_data
    }

    /// Get the symbol font data (Bravura).
    #[must_use]
    pub fn symbol_font_data(&self) -> &Arc<Vec<u8>> {
        &self.symbol_font_data
    }

    /// Get the auxiliary font data (Leland Text) for titles, section notes, etc.
    #[must_use]
    pub fn aux_font_data(&self) -> &Arc<Vec<u8>> {
        &self.aux_font_data
    }

    /// Get MuseJazz font data (the music-symbol companion to MuseJazz Text).
    #[must_use]
    pub fn musejazz_font_data(&self) -> &Arc<Vec<u8>> {
        &self.musejazz_font_data
    }

    /// Get Leland Text font data.
    #[must_use]
    pub fn leland_text_font_data(&self) -> &Arc<Vec<u8>> {
        &self.leland_text_font_data
    }

    /// Get ChicagoFLF (the default document text font) — same bytes as
    /// `aux_font_data` but named after its purpose.
    #[must_use]
    pub fn chicago_font_data(&self) -> &Arc<Vec<u8>> {
        &self.aux_font_data
    }

    /// Get Bravura font data (alternate SMuFL font kept for compatibility/fallback).
    #[must_use]
    pub fn bravura_font_data(&self) -> &Arc<Vec<u8>> {
        &self.bravura_font_data
    }

    /// Get FreeSans font data (generic sans-serif fallback).
    #[must_use]
    pub fn freesans_font_data(&self) -> &Arc<Vec<u8>> {
        &self.freesans_font_data
    }

    /// Get FreeSans Oblique font data (the lyric lane's italic).
    #[must_use]
    pub fn freesans_oblique_font_data(&self) -> &Arc<Vec<u8>> {
        &self.freesans_oblique_font_data
    }

    /// Create a correctly-wired `ChartLayoutEngine`.
    ///
    /// Uses MuseJazz for text metrics (chord width measurement) and Bravura for
    /// symbol font, matching the web app's configuration exactly.
    #[must_use]
    pub fn create_layout_engine(&self, style: &'static MStyle) -> ChartLayoutEngine {
        ChartLayoutEngine::new(
            style,
            self.text_font_data.clone(),   // MuseJazz — chord measurement
            self.symbol_font_data.clone(), // Bravura — symbols
        )
    }

    /// [`Self::create_layout_engine`] over a shared style, which a theme
    /// can replace at runtime without leaking the old one.
    #[must_use]
    pub fn create_layout_engine_shared(&self, style: Arc<MStyle>) -> ChartLayoutEngine {
        ChartLayoutEngine::new_shared(style, self.text_font_data.clone(), self.symbol_font_data.clone())
    }

    /// Configure a `VelloSceneRenderer` with all required named fonts.
    ///
    /// Registers the SMuFL font, text font, and all named font aliases so that
    /// `PaintCommand::Text` references resolve correctly. This is the canonical
    /// font configuration — both REAPER and web should use this method.
    ///
    /// Only available with the `wgpu` (GPU renderer) feature.
    /// Every `(font-family, bytes)` pair a rendered scene can reference.
    ///
    /// The GPU renderer registers these as named fonts; SVG and PDF export
    /// need the same list to emit `@font-face` rules, and the two MUST
    /// agree — a scene node asks for a family by name, and a name the
    /// output does not declare silently falls back to a system font.
    ///
    /// That drift is not hypothetical. Export used to declare `Bravura`,
    /// `MuseJazzText` and `FreeSans` by hand, which was wrong three ways:
    /// the chord font is emitted as `MuseJazz Text` *with a space* (it
    /// matches the font's internal name — see `tlayout::harmony`), so
    /// chord symbols never resolved and every `maj7` triangle rendered
    /// blank; and the bytes filed under `Bravura` and `FreeSans` were
    /// actually Leland and ChicagoFLF. The GPU path was unaffected only
    /// because it registers both spellings as aliases.
    ///
    /// Hence one list, here, used by both.
    #[must_use]
    pub fn embeddable_fonts(&self) -> Vec<(&'static str, Arc<Vec<u8>>)> {
        vec![
            // Chord symbols. BOTH spellings: the scene emits the spaced
            // form, older style defaults the unspaced one.
            ("MuseJazz Text", self.text_font_data.clone()),
            ("MuseJazzText", self.text_font_data.clone()),
            ("MuseJazz", self.musejazz_font_data.clone()),
            // SMuFL.
            ("Leland", self.symbol_font_data.clone()),
            ("Leland Text", self.leland_text_font_data.clone()),
            ("LelandText", self.leland_text_font_data.clone()),
            ("Edwin", self.leland_text_font_data.clone()),
            ("Bravura", self.bravura_font_data.clone()),
            // Document text.
            ("Chicago", self.aux_font_data.clone()),
            ("ChicagoFLF", self.aux_font_data.clone()),
            ("FreeSans", self.freesans_font_data.clone()),
            ("section-note", self.aux_font_data.clone()),
            // The note printed under a section card — `SectionComment`
            // in `scene::paint` emits this name, and nothing declared it,
            // so every one of them fell back to a system serif.
            ("section-comment", self.aux_font_data.clone()),
            ("title-bold", self.aux_font_data.clone()),
            ("part-name-bold", self.aux_font_data.clone()),
        ]
    }

    /// The shared font bundle. Built once per process.
    ///
    /// [`Self::new`] copies seven baked-in font blobs — FreeSans alone is
    /// 1.5 MB — and parses the SMuFL metadata. Nothing cached it, so
    /// every consumer that wanted a layout engine paid for all of that
    /// again: a guide page with four charts, four times, on the main
    /// thread, on every render.
    ///
    /// Sharing it is safe and cheap. The bundle is `Send + Sync`, the
    /// font bytes are already behind `Arc`, and
    /// [`Self::create_layout_engine`] only clones two of those `Arc`s —
    /// so a caller that needs its own *style* still gets its own engine
    /// for almost nothing, over these same bytes.
    ///
    /// # Errors
    ///
    /// Returns the load error if the bundle cannot be built. The failure
    /// is cached too: the bytes are baked into the binary, so a failure
    /// here is deterministic.
    pub fn shared() -> Result<&'static Self, String> {
        // layout:allow(static) the embedded fonts, parsed once on first use and never changed
        static SHARED: std::sync::OnceLock<Result<ChartFontBundle, String>> = std::sync::OnceLock::new();
        SHARED.get_or_init(Self::new).as_ref().map_err(Clone::clone)
    }

    /// [`Self::embeddable_fonts`] plus a concrete face for the generic
    /// `sans-serif` family.
    ///
    /// Use this for **rasterising and PDF**, not for browser CSS.
    ///
    /// The scene emits `font-family="sans-serif"` for a few incidental
    /// runs. A browser resolves that itself, and declaring an
    /// `@font-face` for it would override the reader's own default — so
    /// the web path must NOT include it. resvg and usvg have no such
    /// default: an unresolved generic there renders as nothing, or as
    /// whatever the host system happens to have, which is how a PNG and
    /// its PDF came out with different text.
    ///
    /// Two lists, then, because the two targets genuinely differ — not
    /// because anyone forgot to sync them.
    #[must_use]
    pub fn embeddable_fonts_for_raster(&self) -> Vec<(&'static str, Arc<Vec<u8>>)> {
        let mut fonts = self.embeddable_fonts();
        // The generic families the scene emits. A browser resolves these
        // itself; a rasteriser has no idea what they mean and will draw
        // nothing, so both need a concrete face here.
        fonts.push(("sans-serif", self.aux_font_data.clone()));
        fonts.push(("serif", self.aux_font_data.clone()));
        // `FreeSans` in italic (lyrics). A rasteriser picks faces by the
        // font's own family and style, so this face answers it whatever it
        // is filed under. Filed under its own label because the SVG
        // `@font-face` rules built from this list are declared upright: as
        // `FreeSans` it would replace the upright face in a browser. A
        // browser slants FreeSans itself.
        fonts.push(("FreeSans Oblique", self.freesans_oblique_font_data.clone()));
        fonts
    }

    #[cfg(feature = "paint")]
    #[must_use]
    pub fn configure_renderer<'a>(&'a self, renderer: VelloSceneRenderer<'a>) -> VelloSceneRenderer<'a> {
        renderer
            .with_font(&self.smufl_font)
            // ChicagoFLF as the default text fallback — matches the Mac/Finale
            // chart aesthetic that titles/headings expect.
            .with_text_font_arc(self.aux_font_data.clone())
            // Chord-symbol jazz text font.
            .with_named_font_arc("MuseJazz Text", self.text_font_data.clone())
            .with_named_font_arc("MuseJazzText", self.text_font_data.clone())
            // MuseJazz (the music font) — distinct from MuseJazz Text.
            .with_named_font_arc("MuseJazz", self.musejazz_font_data.clone())
            // Leland (SMuFL) + Leland Text (text companion).
            .with_named_font_arc("Leland", self.symbol_font_data.clone())
            .with_named_font_arc("Leland Text", self.leland_text_font_data.clone())
            .with_named_font_arc("LelandText", self.leland_text_font_data.clone())
            // Style defaults reference "Edwin"; alias to Leland Text until/unless Edwin ships.
            .with_named_font_arc("Edwin", self.leland_text_font_data.clone())
            // Chicago — document text.
            .with_named_font_arc("Chicago", self.aux_font_data.clone())
            .with_named_font_arc("ChicagoFLF", self.aux_font_data.clone())
            .with_named_font_arc("Bravura", self.bravura_font_data.clone())
            .with_named_font_arc("FreeSans", self.freesans_font_data.clone())
            // The comment under a section-label capsule
            // (`PaintCommand::section_comment`, `layout_margin_label`'s
            // "BRIDGE" under "INST", "DOWN" under "CH 4") is the SAME
            // sans family as the capsule's own label and the header —
            // not Chicago, which is what these two used to point at (the
            // "section-comment" family name predates the "sans-serif"
            // fix above and has the identical bug: it was never actually
            // FreeSans, just closer to it than the Chicago default so
            // nobody had noticed until the label capsule sat right next
            // to it in the same colour and weight). "section-note" has
            // no current caller; aligned anyway so it does not repeat
            // this the day something does use it.
            .with_named_font_arc("section-note", self.freesans_font_data.clone())
            .with_named_font_arc("section-comment", self.freesans_font_data.clone())
            .with_named_font_arc("title-bold", self.aux_font_data.clone())
            .with_named_font_arc("part-name-bold", self.aux_font_data.clone())
            // The header (artist/composer, version, tempo, subtitle,
            // footer) and every section-label capsule
            // (`layout_margin_label`) are written with the CSS-style
            // generic name "sans-serif" — meant to pair with the
            // title/part-name's bold "FreeSans" as its regular weight,
            // which is exactly what a browser resolves it to for the
            // SVG/wasm chart panes. This renderer has no generic-name
            // resolution of its own (`render_text` falls back to the
            // default TEXT font — Chicago — for anything unregistered), so
            // without this a native/GPU chart's header and section labels
            // render in Chicago while the title stays FreeSans: two
            // unrelated typefaces side by side where the SVG path shows
            // one family in two weights. Alias it to the same embedded
            // FreeSans.
            .with_named_font_arc("sans-serif", self.freesans_font_data.clone())
    }
}
/// `text`'s characters from left to right as they are drawn: Hebrew and
/// Arabic run the other way, the numbers and Latin in them don't.
pub(crate) fn in_drawn_order(text: &str) -> std::borrow::Cow<'_, str> {
    if text.is_ascii() {
        return text.into();
    }
    let bidi = unicode_bidi::BidiInfo::new(text, None);
    if !bidi.has_rtl() {
        return text.into();
    }
    let lines = bidi.paragraphs.iter().map(|line| bidi.reorder_line(line, line.range.clone()));
    lines.collect::<String>().into()
}

/// A character that is never drawn: a control, a joiner, a direction mark,
/// a variation selector.
fn takes_no_room(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}')
}
