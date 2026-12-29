//! Fixed-size numeric displays. Only the pixels change on a tick, so
//! neither the CSS layout nor the surrounding controls need to move.
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use anyrender::PaintScene as _;
use blitz_dom::{AccessibleBounds, AccessibleChild};
use dioxus::prelude::*;
use dioxus_native_dom::CustomWidgetAttr;
use kurbo::Affine;
use parley::{FontContext, FontFamily, FontWeight, Layout, LayoutContext, PositionedLayoutItem, StyleProperty};
use peniko::{Color, Fill};

#[derive(Default)]
struct Text {
    fonts: FontContext,
    layouts: LayoutContext<()>,
    kept: HashMap<(String, u8, bool), Layout<()>>,
}

impl Text {
    fn label(&mut self, scene: &mut anyrender::Scene, text: &str, size: u8, bold: bool, baseline: f64, right: bool, color: Color) {
        let key = (text.to_owned(), size, bold);
        if self.kept.len() >= 256 {
            self.kept.clear();
        }
        let layout = self.kept.entry(key).or_insert_with(|| {
            let mut b = self.layouts.ranged_builder(&mut self.fonts, text, 1., true);
            b.push_default(StyleProperty::FontFamily(FontFamily::Source("system-ui".into())));
            b.push_default(StyleProperty::FontFeatures(parley::FontFeatures::Source("'tnum'".into())));
            b.push_default(StyleProperty::FontSize(f32::from(size)));
            b.push_default(StyleProperty::FontWeight(FontWeight::new(if bold { 600. } else { 400. })));
            let mut layout = b.build(text);
            layout.break_all_lines(None);
            layout
        });
        let x = if right { 111. - f64::from(layout.width()) } else { 0. };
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
                    &anyrender::Paint::from(color),
                    1.,
                    Affine::translate((x, baseline - f64::from(run.baseline()))),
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

#[derive(Clone, PartialEq)]
pub struct Loudness {
    pub numbers: [String; 4],
    pub colors: [String; 4],
    pub curve: String,
    pub integrated: Option<f64>,
    pub cursor: Option<f64>,
}

#[derive(Clone, PartialEq)]
pub enum Reading {
    Loudness(Loudness),
    Clock { text: String, secondary: bool },
}

fn ink(css: &str) -> Color {
    css.parse().unwrap_or(Color::WHITE)
}

impl Reading {
    fn scene(&self, fonts: &mut Text) -> anyrender::Scene {
        let mut scene = anyrender::Scene::new();
        match self {
            Self::Clock { text, secondary } => {
                let (size, y, color) = if *secondary {
                    (10, 9., ink("#8b9099"))
                } else {
                    (15, 13., ink("#e5e7eb"))
                };
                fonts.label(&mut scene, text, size, !secondary, y, false, color);
            }
            Self::Loudness(data) => {
                let [normal, faint, accent, peak] = data.colors.each_ref().map(|c| ink(c));
                // Nothing heard yet is a dash like the others', not a thick bar.
                let heard = data.integrated.is_some();
                let (size, color) = if heard { (28, normal) } else { (13, faint) };
                fonts.label(&mut scene, &data.numbers[0], size, heard, 27., false, color);
                fonts.label(&mut scene, "LUFS", 11, false, 27., true, faint);
                for (i, label) in ["M", "S", "TP"].into_iter().enumerate() {
                    let y = 52. + 24. * i as f64;
                    fonts.label(&mut scene, label, 13, false, y, false, faint);
                    fonts.label(
                        &mut scene,
                        &data.numbers[i + 1],
                        13,
                        false,
                        y,
                        true,
                        if i == 2 { peak } else { normal },
                    );
                }
                let at = Affine::translate((0., 112.)) * Affine::scale(112. / 120.);
                let thin = kurbo::Stroke::new(0.5);
                if let Some(y) = data.integrated {
                    scene.stroke(&thin, at, faint, None, &kurbo::Line::new((0., y), (120., y)));
                }
                if let Ok(curve) = kurbo::BezPath::from_svg(&data.curve) {
                    scene.stroke(&kurbo::Stroke::new(1.25), at, accent, None, &curve);
                }
                if let Some(x) = data.cursor.filter(|_| !data.curve.is_empty()) {
                    scene.stroke(&thin, at, normal, None, &kurbo::Line::new((x, 0.), (x, 60.)));
                }
            }
        }
        scene
    }
}

#[derive(Clone, Default)]
struct Display {
    reading: Rc<RefCell<Option<Reading>>>,
    bounds: Rc<Cell<AccessibleBounds>>,
    changed: Rc<Cell<bool>>,
}

impl Display {
    fn update(&self, value: Reading) {
        *self.reading.borrow_mut() = Some(value);
        self.changed.set(true);
    }
}

impl blitz_dom::Widget for Display {
    fn accessible_children(&self) -> Vec<AccessibleChild> {
        let reading = self.reading.borrow();
        let label = match reading.as_ref() {
            None => return Vec::new(),
            Some(Reading::Clock { text, .. }) => text.clone(),
            Some(Reading::Loudness(data)) => {
                let [i, m, s, tp] = &data.numbers;
                format!("Integrated {i} LUFS, momentary {m}, short-term {s}, true peak {tp} dBTP")
            }
        };
        vec![AccessibleChild {
            key: 1,
            role: "status",
            label,
            bounds: self.bounds.get(),
            ..Default::default()
        }]
    }

    fn needs_redraw(&self) -> bool {
        self.changed.get()
    }
    fn paint(
        &mut self,
        _: &mut dyn anyrender::RenderContext,
        _: &blitz_dom::node::ComputedStyles,
        width: u32,
        height: u32,
        scale: f64,
    ) -> anyrender::Scene {
        self.changed.set(false);
        let mut scene = anyrender::Scene::new();
        self.bounds.set(AccessibleBounds {
            x: 0.,
            y: 0.,
            width: f64::from(width) / scale,
            height: f64::from(height) / scale,
        });
        if let Some(value) = self.reading.borrow().as_ref() {
            // The transport clock and the loudness panel use the same
            // system font. Share its bounded layout cache on this painter
            // so opening the mixer never rescans the machine's fonts.
            thread_local! {
                static TEXT: RefCell<Text> = RefCell::default();
            }
            let painted = TEXT.with_borrow_mut(|fonts| value.scene(fonts));
            scene.append_scene(painted, Affine::scale(scale));
        }
        scene
    }
}

#[component]
pub fn Readout(value: Reading, style: String) -> Element {
    let display = use_hook(Display::default);
    display.update(value);
    let widget = use_hook(move || CustomWidgetAttr::new(fts_audio_ui::widget::Rasterized::new(display)));
    rsx! {object{data:widget,style:"display:block;pointer-events:none;flex:none;{style}"}}
}

#[cfg(test)]
mod tests {
    use super::*;
    use blitz_dom::Widget as _;
    #[test]
    fn a_tick_invalidates_the_picture_without_replacing_its_widget() {
        let display = Display::default();
        let widget = display.clone();
        assert!(!display.needs_redraw());
        let mut fonts = Text::default();
        let reading = Reading::Loudness(Loudness {
            numbers: ["-14.2", "-15.9", "-13.4", "-1.0"].map(String::from),
            colors: ["#fff", "#888", "#00f", "#f00"].map(String::from),
            curve: "M0,1 L2,3".into(),
            integrated: Some(2.),
            cursor: Some(40.),
        });
        let first = reading.scene(&mut fonts);
        let count = fonts.kept.len();
        assert_eq!(first, reading.scene(&mut fonts));
        assert_eq!(fonts.kept.len(), count);
        let mut next = reading;
        if let Reading::Loudness(data) = &mut next {
            data.cursor = Some(44.);
        }
        let second = next.scene(&mut fonts);
        assert_ne!(first, second);
        display.update(next);
        assert!(widget.accessible_children()[0].label.contains("-14.2 LUFS"));
        assert!(widget.needs_redraw());
    }
}
