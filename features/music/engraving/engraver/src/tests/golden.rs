//! Pictures held to a golden PNG under `tests/golden/`. After an intended
//! change run with `KEYFLOW_UPDATE_GOLDEN=1` and look at what it wrote.

use std::path::{Path, PathBuf};

use anyrender::ImageRenderer as _;
use anyrender_vello_cpu::VelloCpuImageRenderer;

use crate::renderer::{ChartView, points_to_px};

/// `(width, height, rgba8)`.
pub(super) type Picture = (u32, u32, Vec<u8>);

/// The top `part` (0..1) of page 1 of `chart`, `scale` pixels a point.
pub(super) fn page_one(view: &mut ChartView, chart: &chord_chart::Chart, key: u64, scale: f64, part: f64) -> Picture {
    page_of(view, chart, 1, key, scale, part)
}

/// The top `part` (0..1) of page `page` (from 1) of `chart`.
pub(super) fn page_of(view: &mut ChartView, chart: &chord_chart::Chart, page: u32, key: u64, scale: f64, part: f64) -> Picture {
    // Lay out (into a throwaway scene) to learn the page box.
    view.paint(&mut anyrender::Scene::new(), chart, key, 816.0, scale, 1.0, (0.0, 0.0), None);
    let (x, y, w, h) = view.page(page).expect("a page");
    let k = points_to_px(scale);
    let (pw, ph) = ((w * k).ceil() as u32, (h * k * part).ceil() as u32);
    let mut buf = Vec::new();
    VelloCpuImageRenderer::new(pw, ph).render_to_vec(
        |scene| {
            view.paint(scene, chart, key, f64::from(pw), scale, 1.0, (x, y), None);
        },
        &mut buf,
    );
    (pw, ph, buf)
}

/// Page `page` (from 0) of `chart` in a phone's column, `width` by `height`
/// points a page, `scale` pixels a point.
pub(super) fn phone_page(chart: &chord_chart::Chart, page: u32, (width, height): (f64, f64), scale: f64) -> Picture {
    use crate::engraver::layout::chart::{ChartLayoutConfig, LayoutMode};
    let fonts = crate::engraver::fonts::ChartFontBundle::shared().expect("fonts");
    let style: &'static crate::engraver::style::MStyle = Box::leak(Box::new(crate::engraver::style::MStyle::new()));
    let config = ChartLayoutConfig::phone_column(Some(height));
    let layout = fonts
        .create_layout_engine(style)
        .layout_chart_with_config(chart, &LayoutMode::ContinuousScroll { width }, &config);
    let (pw, ph) = ((width * scale).ceil() as u32, (height * scale).ceil() as u32);
    let mut buf = Vec::new();
    VelloCpuImageRenderer::new(pw, ph).render_to_vec(
        |scene| {
            let paper = kurbo::Rect::new(0.0, 0.0, f64::from(pw), f64::from(ph));
            anyrender::PaintScene::fill(
                scene,
                peniko::Fill::NonZero,
                kurbo::Affine::IDENTITY,
                peniko::Color::WHITE,
                None,
                &paper,
            );
            let base = crate::engraver::renderer::scene_renderer::SceneRenderBuilder::new()
                .spatium(config.spatium)
                .build();
            let place = kurbo::Affine::scale(scale) * kurbo::Affine::translate((0.0, -f64::from(page) * height));
            fonts.configure_renderer(base).render_with_transform(scene, &layout.scene, place);
        },
        &mut buf,
    );
    (pw, ph, buf)
}

fn write_png(path: &Path, w: u32, h: u32, rgba: &[u8]) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("golden dir");
    let file = std::fs::File::create(path).expect("create golden");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().expect("png header").write_image_data(rgba).expect("png data");
}

fn read_png(path: &Path) -> Picture {
    let file = std::fs::File::open(path).unwrap_or_else(|e| panic!("{}: {e} (run with KEYFLOW_UPDATE_GOLDEN=1)", path.display()));
    let mut reader = png::Decoder::new(std::io::BufReader::new(file)).read_info().expect("png info");
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).expect("png frame");
    buf.truncate(info.buffer_size());
    (info.width, info.height, buf)
}

/// Holds a picture to `tests/golden/<name>.png`, allowing anti-aliasing
/// noise: at most 0.2% of its pixels may differ.
pub(super) fn assert_golden(name: &str, (w, h, rgba): &Picture) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(format!("{name}.png"));
    if std::env::var_os("KEYFLOW_UPDATE_GOLDEN").is_some() {
        write_png(&path, *w, *h, rgba);
        return;
    }
    let (gw, gh, golden) = read_png(&path);
    assert_eq!((gw, gh), (*w, *h), "{name}: size changed");
    let differing = differing(rgba, &golden).count();
    if differing * 500 > (*w * *h) as usize {
        let actual = path.with_extension("actual.png");
        write_png(&actual, *w, *h, rgba);
        panic!("{name}: {differing} pixels differ from the golden; wrote {}", actual.display());
    }
}

/// The indices of the pixels that differ between two pictures: any channel
/// off by more than 8.
pub(super) fn differing<'a>(a: &'a [u8], b: &'a [u8]) -> impl Iterator<Item = usize> + 'a {
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .enumerate()
        .filter(|(_, (a, b))| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 8))
        .map(|(i, _)| i)
}
