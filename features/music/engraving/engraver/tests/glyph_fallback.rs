//! The engraver draws SMuFL glyphs by outlining them itself, so a
//! codepoint the primary face lacks has nowhere to go but a placeholder
//! rectangle. That is not hypothetical: the primary face carries
//! `noteheadBlack` and none of the slash noteheads, which is every bar of
//! a rhythm chart.
//!
//! SVG export never showed it — it emits the codepoint as text and the
//! browser falls back across the `@font-face` set by itself. Only a
//! renderer that outlines glyphs (the GPU surface) sees the hole.

use engraver::engraver::fonts::ChartFontBundle;
use skrifa::{FontRef, MetadataProvider as _};

/// The slash noteheads, which carry the rhythm on a chart.
const SLASHES: [char; 3] = ['\u{E100}', '\u{E101}', '\u{E102}'];

fn has(bytes: &[u8], cp: char) -> bool {
    FontRef::new(bytes).is_ok_and(|f| f.charmap().map(cp).is_some())
}

#[test]
fn the_music_font_covers_what_the_primary_smufl_face_misses() {
    let fonts = ChartFontBundle::shared().expect("font bundle");

    // The gap this fallback exists for. If the primary face ever gains
    // these, this assert fails and the fallback can be reconsidered —
    // it should not be deleted quietly on the assumption it is unused.
    let primary = fonts.symbol_font_data();
    assert!(
        SLASHES.iter().any(|c| !has(primary, *c)),
        "the primary SMuFL face now has every slash notehead — the \
         `render_glyph` fallback may no longer be needed"
    );

    // `SceneRenderConfig::music_font_family` defaults to Bravura, which
    // is what the fallback reaches for. It must actually have them.
    let bravura = fonts.bravura_font_data();
    for cp in SLASHES {
        assert!(
            has(bravura, cp),
            "Bravura is the music-font fallback but has no U+{:04X} — a \
             rhythm chart would render as rectangles",
            cp as u32
        );
    }
}

/// A page drawn where no music font is installed (an SVG put in a window)
/// outlines every glyph, slash noteheads included, and names no font for
/// them.
#[test]
fn a_page_with_glyph_outlines_needs_no_music_font() {
    use engraver::export::svg::{SvgExportConfig, SvgSerializer};
    use engraver::layout::chart::{ChartLayoutConfig, LayoutMode};
    let fonts = ChartFontBundle::shared().expect("font bundle");
    for cp in SLASHES {
        assert!(fonts.glyph_outline(cp, 20.0).is_some(), "U+{:04X} outlines", cp as u32);
    }
    let style: &'static engraver::style::MStyle = Box::leak(Box::new(engraver::style::MStyle::new()));
    let (chart, _) = keyflow_lang::text::chart::parse_document("S\n120bpm 4/4\n\nVS 2\nG // D //\nC_2 r2\n").expect("reads");
    let layout = fonts.create_layout_engine(style).layout_chart_with_config(
        &chart,
        &LayoutMode::paginated_a4(),
        &ChartLayoutConfig::master_rhythm().with_page_offsets(true),
    );
    let page = &layout.pages[0];
    let config = || SvgExportConfig::for_page(page.x_offset, page.y_offset, page.width, page.height);
    let plain = SvgSerializer::new(config()).serialize(&layout.scene);
    assert!(plain.contains(r#"font-family="Bravura""#), "glyphs are text by default");
    let outlined = SvgSerializer::new(config())
        .with_glyph_outlines(move |cp, size| fonts.glyph_outline(cp, size))
        .serialize(&layout.scene);
    assert!(!outlined.contains(r#"font-family="Bravura""#), "every glyph an outline");
    assert!(outlined.matches("<path").count() > plain.matches("<path").count());
    let whole = SvgSerializer::new(config())
        .with_glyph_outlines(move |cp, size| fonts.glyph_outline(cp, size))
        .with_text_outlines(move |text, family, size, italic| fonts.text_outline(text, family, size, italic))
        .serialize(&layout.scene);
    assert!(!whole.contains("<text"), "no text needs a font");
    let (chord, width) = fonts.text_outline("Cmaj7", "MuseJazz Text", 20.0, false);
    assert!(
        width > 20.0 && !chord.elements().is_empty(),
        "a chord symbol outlines, {width} wide"
    );
}
