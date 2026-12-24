use engraver::layout::chart::{ChartLayoutConfig, LayoutMode};
use engraver::style::MStyle;
use frame::render::canvas::Canvas;
use kurbo::{Affine, BezPath, Rect, Shape, Stroke};
use peniko::{Brush, Fill};

use super::*;

/// What was drawn: each fill's box on the canvas, the strokes, the clips
/// opened and how deep the layers are now.
#[derive(Default)]
struct Counted {
    fills: Vec<Rect>,
    strokes: usize,
    clips: Vec<Rect>,
    depth: i32,
}

impl Canvas for Counted {
    fn fill(&mut self, transform: Affine, _: Fill, _: &Brush, _: Option<Affine>, shape: &BezPath) {
        self.fills.push((transform * shape.clone()).bounding_box());
    }
    fn stroke(&mut self, _: Affine, _: &Stroke, _: &Brush, _: &BezPath) {
        self.strokes += 1;
    }
    fn push_clip(&mut self, transform: Affine, shape: &BezPath) {
        self.clips.push((transform * shape.clone()).bounding_box());
        self.depth += 1;
    }
    fn push_opacity(&mut self, _: Affine, _: f32, _: &BezPath) {
        self.depth += 1;
    }
    fn pop(&mut self) {
        self.depth -= 1;
    }
}

/// A made-up chart laid out on A4 pages, its first page's box.
fn laid_out() -> (engraver::layout::chart::ChartLayoutResult, Rect) {
    let text =
        "Lantern Light\n120bpm 4/4 #G\n\nVS 4\nG // D/F# //\nEm7\nCmaj7_2 r2\nG_1 \\fermata\n[lyrics lrc]\n@1 Light the @2 lan- @3 tern\n";
    let (chart, _) = keyflow_lang::text::chart::parse_document(text).expect("reads");
    let style: &'static MStyle = Box::leak(Box::new(MStyle::new()));
    let engine = ChartFontBundle::shared().expect("fonts").create_layout_engine(style);
    let layout = engine.layout_chart_with_config(
        &chart,
        &LayoutMode::paginated_a4(),
        &ChartLayoutConfig::master_rhythm().with_page_offsets(true),
    );
    let page = &layout.pages[0];
    let rect = Rect::new(
        page.x_offset,
        page.y_offset,
        page.x_offset + page.width,
        page.y_offset + page.height,
    );
    (layout, rect)
}

#[test]
fn a_page_recorded_and_replayed_draws_its_music_glyph_runs_as_outlines() {
    let (layout, _) = laid_out();
    let scene = record(&layout.scene, None).expect("recorded");
    let glyph_runs = scene
        .flattened()
        .iter()
        .filter(|c| matches!(c, anyrender::recording::RenderCommand::GlyphRun(_)))
        .count();
    assert!(glyph_runs > 0, "the chord symbols and words are glyph runs");
    let mut canvas = Counted::default();
    replay(&scene, &mut canvas, Affine::IDENTITY);
    assert!(canvas.strokes > 0, "staff lines and barlines");
    assert!(
        canvas.fills.len() > glyph_runs,
        "glyphs, slashes and every glyph of every run filled"
    );
    assert_eq!(canvas.depth, 0, "every layer it opens it closes");
}

#[test]
fn a_page_painted_in_a_slot_is_clipped_to_it_and_fills_it() {
    let (layout, page) = laid_out();
    let scene = record(&layout.scene, None).expect("recorded");
    let slot = Rect::new(20.0, 30.0, 20.0 + 397.0, 30.0 + 561.0);
    let at = Affine::translate((100.0, 50.0));
    let mut canvas = Counted::default();
    paint_in(&scene, page, &mut canvas, slot, at);
    let placed = at.transform_rect_bbox(slot);
    assert_eq!(canvas.clips.first().copied(), Some(placed), "the slot's clip first");
    assert_eq!(canvas.depth, 0);
    let inside = canvas.fills.iter().filter(|r| placed.inflate(1.0, 1.0).contains_rect(**r)).count();
    assert!(
        inside * 10 >= canvas.fills.len() * 9,
        "the first page's music lands in the slot: {inside} of {}",
        canvas.fills.len()
    );
}
