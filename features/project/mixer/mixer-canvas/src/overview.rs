//! The whole bank at a glance. Resolve the theme's cells when the bank
//! changes. Each frame reads the same camera and meters as the strips.
use super::*;

pub const PAGE: &str = "mcp.overview";

struct CellArt {
    ground: peniko::Color,
    level: peniko::Color,
    foot: peniko::Color,
    mark: peniko::Color,
    selected: bool,
    folder: bool,
}

fn art(pages: &Pages, values: &Values) -> CellArt {
    let slots = pages.places(PAGE, (100., 44.), values);
    let ink = |name: &str| {
        let [r, g, b, a] = slots
            .slots
            .iter()
            .find(|s| s.0 == name)
            .and_then(|s| s.2)
            .map_or([160, 160, 160, 255], |c| c.to_rgba8());
        peniko::Color::from_rgba8(r, g, b, a)
    };
    CellArt {
        ground: ink("wash"),
        level: ink("level"),
        foot: ink("rail"),
        mark: ink("focus"),
        selected: values.flag_of("track.selected"),
        folder: values.flag_of("track.folder"),
    }
}

#[derive(Default)]
pub(super) struct Overview {
    bank: Option<Rc<Strips>>,
    cells: Vec<CellArt>,
}

impl Overview {
    pub(super) fn draw(
        &mut self,
        strips: &Rc<Strips>,
        meters: &Meters,
        camera: Camera,
        (width, height, scale): (f64, f64, f64),
    ) -> anyrender::Scene {
        let mut out = anyrender::Scene::new();
        if strips.strips.is_empty() {
            return out;
        }
        if !self.bank.as_ref().is_some_and(|bank| Rc::ptr_eq(bank, strips)) {
            // A finger scroll also republishes the hit targets. Reuse the
            // themed cells when only the camera changed.
            let unchanged = self.bank.as_ref().is_some_and(|old| {
                old.pages == strips.pages
                    && old.strips.len() == strips.strips.len()
                    && old.strips.iter().zip(&strips.strips).all(|(a, b)| a.key == b.key)
            });
            if !unchanged {
                self.cells = strips.strips.iter().map(|strip| art(&strips.pages, &strip.values)).collect();
            }
            self.bank = Some(strips.clone());
        }
        let mut fill = |x, y, r, b, color: peniko::Color| {
            out.fill(peniko::Fill::NonZero, Affine::scale(scale), color, None, &Rect::new(x, y, r, b));
        };
        let cell = width / self.cells.len() as f64;
        let gap = if cell >= 4. { 1. } else { 0. };
        for (i, (strip, art)) in strips.strips.iter().zip(&self.cells).enumerate() {
            let left = i as f64 * cell;
            let right = left + (cell - gap).max(1.);
            let peak = meters.get(&strip.guid);
            let level = peak.left.max(peak.right).clamp(0., 1.);
            fill(left, 2., right, height - 2., art.ground);
            let inset = ((right - left - 1.) * 0.32).max(0.);
            if level > 0. {
                fill(
                    left + inset,
                    height - 6. - (height - 11.) * level,
                    right - inset,
                    height - 6.,
                    art.level,
                );
            }
            fill(left, height - if art.folder { 7. } else { 4. }, right, height - 2., art.foot);
            if art.selected {
                fill(left, 2., right, 6., art.mark);
            }
        }
        let x = width * camera.scroll / strips.length();
        let end = (x + width * camera.width / strips.length()).min(width);
        let ink = self.cells[0].mark;
        for (l, t, r, b) in [
            (x, 0., end, 2.),
            (x, height - 2., end, height),
            (x, 2., x + 2., height - 2.),
            (end - 2., 2., end, height - 2.),
        ] {
            fill(l, t, r, b, ink);
        }
        out
    }
}

struct Band {
    overview: Overview,
    strips: Shown,
    aim: Aim,
    meters: Meters,
    painted: Option<(u64, Camera)>,
}

impl blitz_dom::Widget for Band {
    fn needs_redraw(&self) -> bool {
        self.painted != Some((self.meters.changes(), self.aim.get().unwrap_or_default()))
            || self
                .strips
                .0
                .borrow()
                .as_ref()
                .is_some_and(|s| self.overview.bank.as_ref().is_none_or(|old| !Rc::ptr_eq(old, s)))
    }
    fn paint(
        &mut self,
        _: &mut dyn anyrender::RenderContext,
        _: &blitz_dom::node::ComputedStyles,
        width: u32,
        height: u32,
        scale: f64,
    ) -> anyrender::Scene {
        let camera = self.aim.get().unwrap_or_default();
        self.painted = Some((self.meters.changes(), camera));
        let Some(bank) = self.strips.0.borrow().clone() else {
            return anyrender::Scene::new();
        };
        self.overview.draw(
            &bank,
            &self.meters,
            camera,
            (f64::from(width) / scale, f64::from(height) / scale, scale),
        )
    }
}

#[component]
pub fn Map(strips: Shown, aim: Aim, meters: Meters) -> Element {
    let make = move || Band {
        overview: Overview::default(),
        strips,
        aim,
        meters,
        painted: None,
    };
    let style = "display:block; width:100%; height:100%; pointer-events:none;";
    #[cfg(target_arch = "wasm32")]
    {
        let widget = use_hook(|| web_canvas::Hosted::new(make()));
        rsx! {web_canvas::WidgetCanvas{widget,style:"{style}"}}
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let widget = use_hook(|| CustomWidgetAttr::new(fts_audio_ui::widget::Rasterized::new(make())));
        rsx! {object{data:widget,style:"{style}"}}
    }
}
