//! What the effects that change a sound's colour are built of in Eclipse,
//! over `eclipse_levels`: the sound across its frequencies as it went in,
//! in grey, and as it comes out over it in light.

use frame::document::proto::{NodeId, TextAlign};
use frame::surface::kit::draw;
use frame::surface::proto::{Axis, Binding, Control, ControlKind, PlotRange, PlotStyle, SlotRole};
use frame::surface::widgets::Builder;

use crate::eclipse::{self, Span, at, set};
use crate::eclipse_deck::hair;
use crate::eclipse_levels::Levels;

/// What such a picture is high, dB.
pub const DEEP: f64 = 84.0;
/// The lines of its scale, dB.
pub const MARKS: [f64; 5] = [0.0, -12.0, -24.0, -36.0, -48.0];

/// The sound between two frequencies, from the scale's 0 dB down.
pub struct Sound<'a> {
    pub levels: &'a Levels,
    /// Its left edge.
    pub from: f64,
    pub low: f64,
    pub high: f64,
}

impl Sound<'_> {
    pub fn size(&self) -> (f64, f64) {
        (self.levels.room.right + 2.0 - self.from, self.levels.tall)
    }

    pub fn across(&self) -> Axis {
        Axis::Log {
            f_min: self.low,
            f_max: self.high,
        }
    }

    pub fn octaves(&self) -> f64 {
        (self.high / self.low).log2()
    }

    /// How far into it `hz` is.
    pub fn x(&self, hz: f64) -> f64 {
        (hz / self.low).log2() / self.octaves() * self.size().0
    }

    /// A part of the picture that cuts off what is in it.
    pub fn window(&self, b: &mut Builder<'_>, root: NodeId, name: &str) -> NodeId {
        let size = self.size();
        let mut window = draw::frame(name, self.from, self.levels.zero, size.0, size.1);
        window.clips_content = true;
        b.add(root, window)
    }

    /// A line down at each of `lines`, Hz, the named ones brighter.
    pub fn lines(&self, b: &mut Builder<'_>, root: NodeId, lines: &[(f64, &str)]) {
        let g = self.levels.room;
        for (hz, says) in lines {
            let alpha = if says.is_empty() { 0.035 } else { 0.09 };
            let x = self.from + self.x(*hz);
            let line = draw::rect("line", x - 0.5, g.head, 1.0, g.bottom - g.head, hair(alpha));
            b.add(root, line);
            if !says.is_empty() {
                let kind = set(10.5, 450.0, eclipse::DIM, TextAlign::Left);
                eclipse::text(b, root, "frequency", says, (x + 5.0, g.head + 12.0), 40.0, kind);
            }
        }
    }

    /// The spectrum `stream`, drawn by `slots` in `holder`.
    fn plot(&self, b: &mut Builder<'_>, holder: NodeId, stream: &str, slots: &[(SlotRole, NodeId)]) {
        let mut control = Control::new(ControlKind::Plot {
            style: PlotStyle::Line,
            x: self.across(),
            y: PlotRange::linear(-self.levels.span, 0.0),
        })
        .bound(Binding::stream(self.levels.address(stream)));
        control.to_edges = true;
        let control = slots.iter().fold(control, |c, (role, id)| c.slot(*role, id.0));
        b.controls.insert(holder, control);
    }

    /// The spectrum `before` in grey, and `after` over it in light.
    pub fn both(&self, b: &mut Builder<'_>, root: NodeId, before: &str, after: &str) {
        let (levels, size) = (self.levels, self.size());
        let window = self.window(b, root, "sound");
        let holder = b.add(window, draw::frame("before", 0.0, 0.0, size.0, size.1));
        let body = eclipse::vertical(&at("#b0b0b0", 0.42), &at("#6e6e6e", 0.08));
        let area = eclipse::trace(b, holder, size, Some(body), None);
        let line = eclipse::trace(b, holder, size, None, Some((draw::solid(&at("#d8d8d8", 0.6)), 1.1)));
        self.plot(b, holder, before, &[(SlotRole::Area, area), (SlotRole::Trace, line)]);
        let holder = b.add(window, draw::frame("after", 0.0, 0.0, size.0, size.1));
        let light = |alpha: f64| at(levels.look.light, alpha);
        let body = eclipse::vertical(&light(0.42), &light(0.06));
        let area = eclipse::trace(b, holder, size, Some(body), None);
        let lit = levels.lit(b, holder, size, (4.8, 3.0, 1.0), 1.5);
        let mut slots = vec![(SlotRole::Area, area)];
        slots.extend(lit.into_iter().map(|id| (SlotRole::Trace, id)));
        self.plot(b, holder, after, &slots);
    }

    /// How loud it comes out, `out`'s two bars and their highest.
    pub fn output(&self, b: &mut Builder<'_>, root: NodeId, out: &str) {
        let levels = self.levels;
        let g = levels.room;
        let span = Span {
            floor: -levels.span,
            zoom: None,
            cut: 12.0,
        };
        let x = g.on.side(54.0);
        let out = levels.address(out);
        for (channel, x) in [(0, x), (1, x + 9.0)] {
            levels.look.level(b, root, &out, channel, (x, levels.zero, levels.tall), &span);
        }
        eclipse::peak(b, root, &out, (x + 4.0, g.head + 8.0), eclipse::TEXT, false);
    }
}
