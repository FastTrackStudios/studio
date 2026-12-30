//! Eclipse's small drawings and its menus: icons drawn from what they
//! mean (a filter's shape is that filter's response, a wave is what it
//! does to a sine), the menu, and the button that opens one.

use std::fmt::Write as _;

use frame::document::proto::{Node, NodeId, TextAlign};
use frame::feed::proto::ValueFormat;
use frame::surface::kit::draw;
use frame::surface::proto::{Binding, ButtonMode, Command, Condition, Control, ControlKind, Interact, MenuItem, ParamAddr, SlotRole};
use frame::surface::widgets::Builder;

use effect_face::host::{self, Ask};

use crate::eclipse::{
    BRIGHT, DIM, FAINT, GLOW, HAIR, NAME, RIM, SCALE, Screen, TEXT, Theme, Type, WHITE, at, falloff, outline, round, set, soft_dot, text,
    titled, vertical,
};

/// The pen of every icon.
const PEN: f64 = 1.35;
/// An icon stands in a box this wide, its middle in the box's.
const BOX: f64 = 24.0;

/// A small drawing.
#[derive(Clone, Copy, Debug)]
pub enum Icon {
    /// A line an effect draws itself: its height over the icon, `u` from -1
    /// to 1 across it, about 5 up and down.
    Line(fn(f64) -> f64),
    /// A filter's response, by the EQ contract's shape.
    Shape(usize),
    /// Which part of the stereo image: both, left, right, middle, sides.
    Place(usize),
    /// A sine after a character: clean, then what bends it.
    Wave(Wave),
    Left,
    Right,
    Close,
    Listen,
    Dynamic,
    /// The same, lit.
    DynamicOn,
    Difference,
    More,
    Undo,
    Redo,
    /// Lines of the effect's own, 24 across.
    Drawn(&'static str),
}

/// What a character does to a sine.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wave {
    Rounded,
    Uneven,
    Square,
    Bright,
    /// Rounded off by its own cube.
    Cubic,
    Clipped,
    /// Pushed to one side.
    Leaning,
}

/// A response in dB-like units over `u` (−1 to 1 across the icon).
fn response(shape: usize, u: f64) -> f64 {
    let step = |k: f64| 1.0 / (1.0 + (-k * u).exp());
    match shape {
        0 => 11.0 * (-(u / 0.24).powi(2)).exp() - 4.5,
        1 | 11 => 9.5 * step(-9.0) - 4.7,
        2 => 9.5 * step(9.0) - 4.7,
        3 => -3.5 + 7.0 * (1.0 - ((-u - 0.15).max(0.0) * 1.9).powf(1.5)).max(-1.4),
        4 => -3.5 + 7.0 * (1.0 - ((u - 0.15).max(0.0) * 1.9).powf(1.5)).max(-1.4),
        5 => 3.5 - 11.0 * (-(u / 0.13).powi(2)).exp(),
        6 | 12 => 10.0 * (-(u / 0.34).powi(2)).exp() - 6.0,
        7 => 9.0 * step(5.0) - 4.5,
        8 => 5.0 * u,
        9 => 4.0 * (std::f64::consts::PI * u).sin(),
        _ => 9.5 * step(-9.0) * step(12.0) - 4.7,
    }
}

fn shaped(wave: Wave, p: f64) -> f64 {
    let x = p.sin();
    match wave {
        Wave::Rounded => (x * 1.7).tanh() / 0.94,
        Wave::Uneven => {
            if x > 0.0 {
                (x * 2.4).tanh()
            } else {
                x * 0.72
            }
        }
        Wave::Square => x.signum() * x.abs().powf(0.42),
        Wave::Bright => x * 0.8 + 0.24 * (p * 5.0).sin(),
        Wave::Cubic => (x - x * x * x / 3.0) * 1.5,
        Wave::Leaning => x * 0.72 + 0.34 * x * x - 0.1,
        Wave::Clipped => (x * 1.9).clamp(-0.86, 0.86),
    }
}

/// Points as one path, `over(u)` from the middle up, `u` from −1 to 1.
fn drawn(over: impl Fn(f64) -> f64) -> String {
    let mut d = String::new();
    for i in 0..=32 {
        let u = f64::from(i) / 16.0 - 1.0;
        let y = (BOX / 2.0 - over(u)).clamp(BOX / 2.0 - 6.5, BOX / 2.0 + 6.5);
        let _ = write!(d, "{} {:.2} {y:.2} ", if i == 0 { "M" } else { "L" }, BOX / 2.0 + u * 9.6);
    }
    d
}

/// `icon` with its middle at `(x, y)`; every node that carries its colour.
pub fn icon(b: &mut Builder<'_>, parent: NodeId, icon: Icon, (x, y): (f64, f64), colour: &str) -> Vec<NodeId> {
    let c = BOX / 2.0;
    let holder = b.add(parent, draw::frame("icon", x - c, y - c, BOX, BOX));
    let mut nodes = Vec::new();
    let mut line = |b: &mut Builder<'_>, d: String| {
        nodes.push(b.add(
            holder,
            outline(
                draw::path("line", 0.0, 0.0, BOX, BOX, d, draw::solid(colour)),
                draw::solid(colour),
                PEN,
            ),
        ));
    };
    let disc = |b: &mut Builder<'_>, d: String| b.add(holder, draw::path("body", 0.0, 0.0, BOX, BOX, d, draw::solid(colour)));
    let mut bodies = Vec::new();
    match icon {
        // A dot is written `h.01`; a pen without round ends needs a ring.
        Icon::Drawn(lines) => line(b, lines.replace("h.01", "m-.6 0 a.6 .6 0 1 0 1.2 0 a.6 .6 0 1 0 -1.2 0")),
        Icon::Line(height) => line(b, drawn(height)),
        Icon::Shape(shape) => line(b, drawn(|u| response(shape, u))),
        Icon::Wave(wave) => line(b, drawn(|u| 6.0 * shaped(wave, (u + 1.0) * std::f64::consts::PI))),
        Icon::Left => line(b, format!("M {} {} L {} {c} L {} {}", c + 1.9, c - 4.4, c - 2.2, c + 1.9, c + 4.4)),
        Icon::Right => line(b, format!("M {} {} L {} {c} L {} {}", c - 1.9, c - 4.4, c + 2.2, c - 1.9, c + 4.4)),
        Icon::Close => line(b, format!("M {0} {0} L {1} {1} M {1} {0} L {0} {1}", c - 4.0, c + 4.0)),
        Icon::More => line(b, format!("M 6 {} H 18 M 6 {c} H 14 M 6 {} H 18", c - 4.5, c + 4.5)),
        Icon::Undo | Icon::Redo => {
            // An arrow back over its own turn; redo is its mirror image.
            let (way, sweep) = if matches!(icon, Icon::Undo) { (1.0, 1) } else { (-1.0, 0) };
            let at = |x: f64, y: f64| format!("{:.2} {:.2}", c + way * x, c + y);
            line(
                b,
                format!(
                    "M {} L {} A 3.5 3.5 0 0 {sweep} {} L {}",
                    at(-6.0, -1.5),
                    at(2.0, -1.5),
                    at(2.0, 5.5),
                    at(-2.0, 5.5)
                ),
            );
            line(b, format!("M {} L {} L {}", at(-2.6, -5.2), at(-6.3, -1.5), at(-2.6, 2.2)));
        }
        Icon::Listen => {
            let from = c - 5.0;
            for r in [5.2, 9.0] {
                let ((x0, y0), (x1, y1)) = (draw::polar(from, c, r, 41.3), draw::polar(from, c, r, 138.7));
                line(b, format!("M {x0:.2} {y0:.2} A {r} {r} 0 0 1 {x1:.2} {y1:.2}"));
            }
            bodies.push(b.add(holder, draw::circle("body", from, c, 1.9, draw::solid(colour))));
        }
        Icon::Dynamic | Icon::DynamicOn => {
            line(b, format!("M {0} {2} H {1} M {0} {3} H {1}", c - 4.5, c + 4.5, c - 6.4, c + 6.4));
            bodies.push(disc(
                b,
                format!("M {c} {} L {} {c} L {c} {} L {} {c} Z", c - 3.6, c + 3.1, c + 3.6, c - 3.1),
            ));
        }
        Icon::Difference => {
            line(
                b,
                format!("M {c} {0} A 6.2 6.2 0 1 0 {c} {1} A 6.2 6.2 0 1 0 {c} {0} Z", c - 6.2, c + 6.2),
            );
            bodies.push(disc(b, draw::sector(c, c, 0.0, 6.2, 0.0, 180.0)));
        }
        Icon::Place(place) => {
            let r = 6.4;
            let half = |right: bool| {
                let (at, sweep) = if right { (c + 1.0, 1) } else { (c - 1.0, 0) };
                format!("M {at} {} A {r} {r} 0 0 {sweep} {at} {} Z", c - r, c + r)
            };
            let (lens, sides) = {
                let q = 3.2;
                let t = (r * r - q * q).sqrt();
                (
                    format!(
                        "M {0} {1} A {r} {r} 0 0 1 {2} {1} L {2} {3} A {r} {r} 0 0 1 {0} {3} Z",
                        c - q,
                        c - t,
                        c + q,
                        c + t
                    ),
                    format!(
                        "M {0} {1} A {r} {r} 0 0 0 {0} {2} Z M {3} {1} A {r} {r} 0 0 1 {3} {2} Z",
                        c - q - 1.4,
                        c - t + 0.8,
                        c + t - 0.8,
                        c + q + 1.4,
                    ),
                )
            };
            let (full, open): (Vec<String>, Vec<String>) = match place {
                0 => (vec![half(false), half(true)], vec![]),
                1 => (vec![half(false)], vec![half(true)]),
                2 => (vec![half(true)], vec![half(false)]),
                3 => (vec![lens], vec![sides]),
                _ => (vec![sides], vec![lens]),
            };
            for d in open {
                line(b, d);
            }
            for d in full {
                bodies.push(disc(b, d));
            }
        }
    }
    nodes.extend(bodies);
    nodes
}

impl Theme {
    /// A menu, closed until a control opens it; `item` is the repeated thing it
    /// is about, if it is about one.
    pub fn menu(&self, b: &mut Builder<'_>, above: Above, name: &str, w: f64, rows: Vec<Row>, item: Option<NodeId>) -> NodeId {
        // A long list's rows stand closer, as far as a hand still hits them.
        let fits = ((above.on.h - 12.0) / rows.len() as f64).floor();
        let tall = above.on.pick(fits.clamp(28.0, 30.0), fits.clamp(36.0, 40.0));
        let root = self.menu_ground(b, above, name, (w, rows.len() as f64 * tall + 12.0));
        let hover = b.add(root, passed_over((6.0, 6.0, w - 12.0, tall), 0.13));
        let items = rows
            .into_iter()
            .enumerate()
            .map(|(i, row)| self.menu_row(b, root, row, (0.0, 6.0 + i as f64 * tall, w, tall)).1)
            .collect();
        let menu = Control::new(ControlKind::Menu {
            items,
            context: item.map(|id| id.0),
        })
        .slot(SlotRole::Highlight, hover.0);
        b.controls.insert(root, menu);
        root
    }

    /// A menu of many things in `columns`, each families under their names.
    /// Every row has its own light under the pointer: a menu's one highlight
    /// knows how far down it is and not in which column.
    pub fn menu_in_columns(&self, b: &mut Builder<'_>, above: Above, name: &str, col: f64, columns: Vec<Vec<Family>>) -> NodeId {
        let tall = above.on.pick(30.0, 40.0);
        let (head, gap) = (28.0, 2.0);
        let height = |families: &[Family]| -> f64 { families.iter().map(|f| head + f.rows.len() as f64 * tall + gap).sum() };
        let h = columns.iter().map(|c| height(c)).fold(0.0, f64::max) + 16.0;
        let w = columns.len() as f64 * col + 20.0;
        let root = self.menu_ground(b, above, name, (w, h));
        let band = b.add(root, passed_over((6.0, 6.0, w - 12.0, tall), 0.035));
        let mut items = Vec::new();
        for (c, families) in columns.into_iter().enumerate() {
            let x = 10.0 + c as f64 * col;
            let mut y = 6.0;
            for family in families {
                text(
                    b,
                    root,
                    family.name,
                    family.name,
                    (x + 12.0, y + 15.0),
                    col - 16.0,
                    set(12.0, 450.0, FAINT, TextAlign::Left),
                );
                y += head;
                for row in family.rows {
                    let there = row.there.clone();
                    let (line, item) = self.menu_row(b, root, row, (x, y, col, tall));
                    let over = b.add(line, passed_over((0.0, 0.0, col - 6.0, tall), 0.13));
                    let mut under = Control::new(ControlKind::Button { mode: ButtonMode::Trigger });
                    under.show_if = there;
                    b.controls.insert(line, under.slot(SlotRole::Hovered, over.0));
                    items.push(item);
                    y += tall;
                }
                y += gap;
            }
        }
        let menu = Control::new(ControlKind::Menu { items, context: None }).slot(SlotRole::Highlight, band.0);
        b.controls.insert(root, menu);
        root
    }

    /// What a menu's rows stand on. An open menu is moved until it is inside
    /// its panel, so one larger than the panel would lose its last rows.
    fn menu_ground(&self, b: &mut Builder<'_>, above: Above, name: &str, (w, h): (f64, f64)) -> NodeId {
        let room = b.scene.node(above.root).expect("menus have a layer").size;
        assert!(
            w <= room.width && h <= room.height,
            "the menu \"{name}\" is {w} by {h}, its panel {} by {}: use fewer rows or `menu_in_columns`",
            room.width,
            room.height
        );
        let root = b.add(above.root, draw::frame(name, 0.0, 0.0, w, h));
        for i in 0..6 {
            let by = 22.0 - f64::from(i) * 4.0;
            let shade = draw::rect("shadow", -by, 10.0 - by, w + 2.0 * by, h + 2.0 * by, draw::solid("#0000001f"));
            b.add(root, round(shade, 16.0 + by));
        }
        b.add(
            root,
            round(draw::rect("body", 0.0, 0.0, w, h, draw::linear(180.0, &self.ground.menu)), 16.0),
        );
        let edge = round(draw::frame("rim", 0.5, 0.5, w - 1.0, h - 1.0), 15.5);
        b.add(root, outline(edge, vertical(&at(RIM, 0.32), &at(RIM, 0.08)), 1.0));
        root
    }

    /// One row of a menu, `(x, y, w, tall)` in it.
    fn menu_row(&self, b: &mut Builder<'_>, root: NodeId, row: Row, (x, y, w, tall): (f64, f64, f64, f64)) -> (NodeId, MenuItem) {
        let line = b.add(root, draw::frame(&row.label, x, y, w, tall));
        let mid = tall / 2.0;
        let left = if row.icon.is_some() { 44.0 } else { 34.0 };
        if let Some(sign) = row.icon {
            icon(b, line, sign, (24.0, mid), SCALE);
        }
        let label = |b: &mut Builder<'_>, into: NodeId, colour: &str| {
            let into = match &row.said {
                Some(_) => b.add(into, draw::frame("said", 0.0, 0.0, w, tall)),
                None => into,
            };
            let kind = set(13.0, 450.0, colour, TextAlign::Left);
            let words = text(b, into, "label", &row.label, (left, mid), w - left - 8.0, kind);
            if let Some(address) = &row.said {
                let says = Control::new(ControlKind::Readout).bound(Binding::param(&**address));
                b.controls.insert(into, says.slot(SlotRole::Value, words.0));
            }
        };
        label(b, line, NAME);
        let mut item = MenuItem::action(line.0, row.commands);
        if let Some(checked) = row.checked {
            let on = b.add(line, draw::frame("on", 0.0, 0.0, w, tall));
            if let Some(sign) = row.icon {
                b.add(on, soft_dot("light", (24.0, mid), 9.0, 3.0, self.light, 0.75));
                icon(b, on, sign, (24.0, mid), WHITE);
            } else {
                b.add(on, soft_dot("light", (20.0, mid), 5.0, 3.0, self.light, 0.75));
                b.add(on, draw::circle("bead", 20.0, mid, 2.6, draw::solid(WHITE)));
            }
            label(b, on, WHITE);
            item.check = Some(on.0);
            item.checked = Some(checked);
        }
        (line, item)
    }

    /// A choice: its value, a mark, and the menu it opens. `icons` stand before
    /// the value, each while its option is picked; `names` are said instead of
    /// the parameter's own. Gives back what takes the accent's colour.
    #[allow(clippy::too_many_arguments, reason = "a choice is its place, its face and what it opens")]
    pub fn choice(
        &self,
        b: &mut Builder<'_>,
        parent: NodeId,
        name: &str,
        address: &str,
        (x, y, w, h): (f64, f64, f64, f64),
        face: Face,
        icons: &[Icon],
        (opens, names): (NodeId, &[&str]),
    ) -> (NodeId, Vec<NodeId>) {
        let mut tinted = Vec::new();
        if face == Face::Main {
            // The light of its own lower half, blurred.
            let tall = h * 0.5;
            for (far, alpha) in falloff(tall, 4.5, 0.32 * GLOW, 1.2) {
                let by = far - tall / 2.0;
                let glow = draw::rect(
                    "light",
                    x + 8.0 - by,
                    y + h * 0.55 - by,
                    w - 16.0 + 2.0 * by,
                    tall + 2.0 * by,
                    draw::solid(&at(self.light, alpha)),
                );
                b.add(parent, round(glow, far.min(16.0 + by.max(-8.0))));
            }
        }
        let root = b.add(parent, round(draw::frame(name, x, y, w, h), (h / 2.0).min(16.0)));
        if face != Face::Soft {
            self.raised(b, root, (w, h));
        }
        let mid = h / 2.0;
        let (size, colour) = match face {
            Face::Main => (14.5, TEXT),
            Face::Raised => (13.0, TEXT),
            Face::Soft => (12.0, NAME),
        };
        let strong = if face == Face::Main { 600.0 } else { 500.0 };
        let mut opener = None;
        let value = if icons.is_empty() {
            let main = face == Face::Main;
            let (at, box_w) = (w / 2.0 - if main { 0.0 } else { 4.0 }, w - 30.0);
            let value = text(b, root, "value", "", (at, mid), box_w, set(size, strong, colour, TextAlign::Center));
            opener = Some(mark(b, root, (at - box_w / 2.0 + if main { 10.0 } else { 6.0 }, mid), DIM));
            value
        } else {
            for (i, sign) in icons.iter().enumerate() {
                let holder = b.add(root, draw::frame("sign", 8.0, mid - 12.0, 24.0, 24.0));
                tinted.extend(icon(
                    b,
                    holder,
                    *sign,
                    (12.0, 12.0),
                    if face == Face::Soft { NAME } else { self.light },
                ));
                let mut shown = Control::new(ControlKind::Readout).bound(Binding::param(address));
                shown.show_if = Some(Condition::any_of(address, &[i as f64]));
                b.controls.insert(holder, shown);
            }
            let size = if w < 116.0 { 12.0 } else { size };
            let value = text(
                b,
                root,
                "value",
                "",
                (37.0, mid),
                w - 37.0 - if w < 104.0 { 4.0 } else { 20.0 },
                set(size, 500.0, colour, TextAlign::Left),
            );
            if w >= 104.0 {
                mark(b, root, (w - 12.0, mid), DIM);
            }
            value
        };
        let control = Control::new(ControlKind::Button { mode: ButtonMode::Cycle })
            .bound(Binding::param(address))
            .interacting(Interact {
                opens: Some(opens.0),
                ..Interact::default()
            })
            .slot(SlotRole::Value, value.0);
        let control = opener.into_iter().fold(control, |control, id| control.slot(SlotRole::After, id.0));
        let control = if names.is_empty() {
            control
        } else {
            control.formatted(ValueFormat::labels(names))
        };
        b.controls.insert(root, control);
        (root, tinted)
    }

    /// A switch that is only its icon, lit from behind while on. Gives back
    /// what takes the accent's colour.
    pub fn switch(
        &self,
        b: &mut Builder<'_>,
        parent: NodeId,
        name: &str,
        sign: Icon,
        address: &str,
        (x, y): (f64, f64),
    ) -> (NodeId, NodeId) {
        let root = b.add(parent, draw::frame(name, x - 15.0, y - 13.0, 30.0, 26.0));
        let off = b.add(root, draw::frame("off", 0.0, 0.0, 30.0, 26.0));
        icon(b, off, sign, (15.0, 13.0), DIM);
        let on = b.add(root, draw::frame("on", 0.0, 0.0, 30.0, 26.0));
        let light = b.add(on, soft_dot("light", (15.0, 13.0), 8.0, 3.5, self.light, 0.6));
        icon(b, on, sign, (15.0, 13.0), WHITE);
        let control = Control::new(ControlKind::Button { mode: ButtonMode::Toggle })
            .bound(Binding::param(address))
            .slot(SlotRole::On, on.0)
            .slot(SlotRole::Off, off.0);
        b.controls.insert(root, control);
        (root, light)
    }

    /// A small word that is on or off ("Auto" beside a knob), lit while on.
    pub fn word(&self, b: &mut Builder<'_>, parent: NodeId, label: &str, address: &str, (x, y, w, h): (f64, f64, f64, f64)) -> NodeId {
        let root = b.add(parent, draw::frame(label, x, y, w, h));
        let t = |colour| Type {
            track: 0.0,
            size: if h < 24.0 { 10.5 } else { 12.0 },
            weight: 500.0,
            colour,
            align: TextAlign::Center,
        };
        let off = b.add(root, draw::frame("off", 0.0, 0.0, w, h));
        text(
            b,
            off,
            "label",
            label,
            (w / 2.0, h / 2.0),
            w,
            t(if h < 24.0 { FAINT } else { NAME }),
        );
        let on = b.add(root, draw::frame("on", 0.0, 0.0, w, h));
        b.add(
            on,
            round(
                draw::rect("ground", 0.0, 0.0, w, h, draw::solid(&at(self.light, 0.17))),
                (h / 2.0).min(14.0),
            ),
        );
        text(
            b,
            on,
            "label",
            label,
            (w / 2.0, h / 2.0),
            w,
            t(if h < 24.0 { self.pale } else { WHITE }),
        );
        let control = Control::new(ControlKind::Button { mode: ButtonMode::Toggle })
            .bound(Binding::param(address))
            .slot(SlotRole::On, on.0)
            .slot(SlotRole::Off, off.0);
        b.controls.insert(root, control);
        root
    }

    /// One of a few that are picked between, or that opens something: `lit` as
    /// it stands while it is the one. The caller says when each is there.
    pub fn tab(
        &self,
        b: &mut Builder<'_>,
        parent: NodeId,
        label: &str,
        (x, y, w, h): (f64, f64, f64, f64),
        (size, lit): (f64, bool),
        commands: Vec<Command>,
    ) -> NodeId {
        let root = b.add(parent, draw::frame(label, x, y, w, h));
        let ground = if lit { at(self.light, 0.16) } else { at(HAIR, 0.0) };
        b.add(
            root,
            round(draw::rect("ground", 0.0, 0.0, w, h, draw::solid(&ground)), (h / 2.0).min(14.0)),
        );
        text(
            b,
            root,
            "label",
            label,
            (w / 2.0, h / 2.0),
            w,
            set(size, 500.0, if lit { WHITE } else { NAME }, TextAlign::Center),
        );
        let control = Control::new(ControlKind::Button { mode: ButtonMode::Trigger }).interacting(Interact {
            press: commands,
            ..Interact::default()
        });
        b.controls.insert(root, control);
        root
    }

    /// What the window has of an effect, along the header after its `title`: the track it's on, its preset, undo, and the two settings compared.
    /// Not there where no window answers (a plug-in's editor).
    pub fn window(&self, b: &mut Builder<'_>, root: NodeId, on: Screen, title: &str) -> NodeId {
        let (w, h, k) = (on.w, on.head, on.apart());
        let after = 54.0 * k + titled(title) + 12.0;
        let here = b.add(root, draw::frame("window", 0.0, 0.0, w, h));
        let mut shown = Control::new(ControlKind::Readout);
        shown.show_if = Some(Condition::any_of(host::HERE, &[1.0]));
        b.controls.insert(here, shown);
        let mid = h / 2.0;

        let readout = |b: &mut Builder<'_>, into: NodeId, value: NodeId, address: &str| {
            let control = Control::new(ControlKind::Readout)
                .bound(Binding::param(address))
                .slot(SlotRole::Value, value.0);
            b.controls.insert(into, control);
        };
        // Stack the two steps beside the title. On a tablet they sit side
        // by side so that each has room for a finger.
        let (width, height) = if on.touch { (44.0, 44.0) } else { (30.0, h / 2.0) };
        for (ask, available, shape, i) in [
            (Ask::EffectBefore, host::HAS_BEFORE, "M7 14 L12 9 L17 14", 0.0),
            (Ask::EffectAfter, host::HAS_AFTER, "M7 10 L12 15 L17 10", 1.0),
        ] {
            let (x, y) = if on.touch {
                (after + i * width, mid - height / 2.0)
            } else {
                (after, i * height)
            };
            let centre = (width / 2.0, height / 2.0);
            let sign = Icon::Drawn(shape);
            let off = b.add(here, draw::frame("End of chain", x, y, width, height));
            icon(b, off, sign, centre, FAINT);
            let mut dim = Control::new(ControlKind::Readout);
            dim.show_if = Some(Condition::any_of(available, &[0.0]));
            b.controls.insert(off, dim);
            let button = b.add(here, draw::frame(ask.name(), x, y, width, height));
            let over = under_the_hand(b, button, (width, height));
            icon(b, button, sign, centre, SCALE);
            let mut step = asking(ask).slot(SlotRole::Hovered, over.0);
            step.show_if = Some(Condition::any_of(available, &[1.0]));
            b.controls.insert(button, step);
        }
        let after = after + if on.touch { 2.0 * width } else { width } + 4.0;
        let (track_w, preset_w) = (w / 2.0 - 126.0 * k - after, 180.0 * k);
        let mut label = draw::frame("Track", after, 0.0, track_w, h);
        label.clips_content = true;
        let track = b.add(here, label);
        let value = text(
            b,
            track,
            "value",
            "",
            (0.0, mid + 1.5),
            track_w,
            set(13.0, 400.0, DIM, TextAlign::Left),
        );
        readout(b, track, value, host::TRACK);

        ask(b, here, Ask::PresetBefore, Icon::Left, (w / 2.0 - 106.0 * k, mid));
        ask(b, here, Ask::PresetAfter, Icon::Right, (w / 2.0 + 106.0 * k, mid));
        // Pressed, it shows the presets there are. Its name is written in a box of its own: a readout isn't pressed.
        let preset = b.add(here, draw::frame("Presets", w / 2.0 - preset_w / 2.0, mid - 15.0, preset_w, 30.0));
        let over = under_the_hand(b, preset, (preset_w, 30.0));
        let name = b.add(preset, draw::frame("Preset", 0.0, 0.0, preset_w, 30.0));
        let value = text(
            b,
            name,
            "value",
            "",
            (preset_w / 2.0, 15.0),
            preset_w,
            set(13.0, 600.0, BRIGHT, TextAlign::Center),
        );
        readout(b, name, value, host::PRESET);
        b.controls.insert(preset, asking(Ask::Presets).slot(SlotRole::Hovered, over.0));

        let x = w - on.pick(206.0, 230.0);
        ask(b, here, Ask::Undo, Icon::Undo, (x + 15.0 * k, mid));
        ask(b, here, Ask::Redo, Icon::Redo, (x + 47.0 * k, mid));
        for (i, (letter, what)) in [("A", Ask::CompareA), ("B", Ask::CompareB)].into_iter().enumerate() {
            let side = b.add(
                here,
                draw::frame(letter, x + (91.0 + 30.0 * i as f64) * k - 15.0, mid - 14.0, 30.0, 28.0),
            );
            b.controls.insert(side, asking(what));
            let face = |b: &mut Builder<'_>, lit: bool| {
                let face = b.add(side, draw::frame(if lit { "heard" } else { "kept" }, 0.0, 0.0, 30.0, 28.0));
                if lit {
                    b.add(face, soft_dot("light", (15.0, 14.0), 10.0, 3.0, self.light, 0.45));
                    let disc = draw::circle("disc", 15.0, 14.0, 12.5, draw::solid(self.ground.raised[0].1));
                    b.add(face, outline(disc, draw::solid(&at(self.pale, 0.7)), 1.2));
                }
                text(
                    b,
                    face,
                    "letter",
                    letter,
                    (15.0, 14.0),
                    30.0,
                    set(13.0, 500.0, if lit { WHITE } else { DIM }, TextAlign::Center),
                );
                let mut shown = Control::new(ControlKind::Readout);
                let there = Condition::any_of(host::ON_B, &[i as f64]);
                shown.show_if = Some(if lit { there } else { there.negated() });
                b.controls.insert(face, shown);
            };
            face(b, false);
            face(b, true);
        }
        here
    }

    /// The header's sign that shows the window's own bar: the effect's other
    /// views, where its key comes from, its routing, keeping the window open.
    /// It goes in what [`Theme::window`] made. An effect whose sign opens a
    /// drawer has [`window_bar`] in that instead.
    pub fn rest(&self, b: &mut Builder<'_>, window: NodeId, on: Screen) {
        ask(b, window, Ask::More, Icon::More, (on.w - 29.0 * on.apart(), on.head / 2.0));
    }
}

/// The small mark of something that opens a menu.
pub fn mark(b: &mut Builder<'_>, parent: NodeId, (x, y): (f64, f64), colour: &str) -> NodeId {
    b.add(
        parent,
        draw::path(
            "opens",
            x - 4.0,
            y - 3.0,
            8.0,
            6.0,
            "M 0.4 1.2 L 7.6 1.2 L 4 5.4 Z".into(),
            draw::solid(colour),
        ),
    )
}

/// One line of a menu.
pub struct Row {
    pub label: String,
    /// The address of the text it says instead, where that is only known
    /// when it is open.
    pub said: Option<String>,
    /// When it is there; always, without one.
    pub there: Option<Condition>,
    pub icon: Option<Icon>,
    pub commands: Vec<Command>,
    pub checked: Option<Condition>,
}

impl Row {
    /// Picks option `value` of `address`.
    pub fn option(label: &str, address: &str, value: f64) -> Self {
        Self {
            label: label.into(),
            said: None,
            there: None,
            icon: None,
            commands: vec![Command::Set {
                addr: ParamAddr::new(address),
                value,
            }],
            checked: Some(Condition::any_of(address, &[value])),
        }
    }

    pub const fn with(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn said_by(mut self, address: String) -> Self {
        self.said = Some(address);
        self
    }

    pub fn while_there(mut self, there: Condition) -> Self {
        self.there = Some(there);
        self
    }

    pub fn also(mut self, more: Vec<Command>) -> Self {
        self.commands.extend(more);
        self
    }
}

/// Rows that belong together, under their name.
pub struct Family {
    pub name: &'static str,
    pub rows: Vec<Row>,
}

/// The light on a menu's row that the pointer is on.
fn passed_over((x, y, w, h): (f64, f64, f64, f64), much: f64) -> Node {
    round(draw::rect("under the pointer", x, y, w, h, draw::solid(&at(HAIR, much))), 11.0)
}

/// Where menus and drawers are: over everything, for the screen they are on.
#[derive(Clone, Copy)]
pub struct Above {
    pub root: NodeId,
    pub on: Screen,
}

/// How a button that opens a menu looks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Face {
    /// Raised, the value set large with a light under it: the one choice
    /// an effect is about.
    Main,
    /// Raised.
    Raised,
    /// Flat until the pointer is on it.
    Soft,
}

/// Something that acts when it is pressed, only its icon.
pub fn act(b: &mut Builder<'_>, parent: NodeId, name: &str, sign: Icon, (x, y): (f64, f64), commands: Vec<Command>) -> NodeId {
    let root = b.add(parent, draw::frame(name, x - 15.0, y - 13.0, 30.0, 26.0));
    icon(
        b,
        root,
        sign,
        (15.0, 13.0),
        if matches!(sign, Icon::DynamicOn) { WHITE } else { DIM },
    );
    let control = Control::new(ControlKind::Button { mode: ButtonMode::Trigger }).interacting(Interact {
        press: commands,
        ..Interact::default()
    });
    b.controls.insert(root, control);
    root
}

/// Something that acts, its icon and its name; no ground until the pointer
/// is on it.
pub fn labelled(
    b: &mut Builder<'_>,
    parent: NodeId,
    label: &str,
    sign: Icon,
    (x, y, w, h): (f64, f64, f64, f64),
    commands: Vec<Command>,
) -> NodeId {
    let root = b.add(parent, draw::frame(label, x, y, w, h));
    let over = under_the_hand(b, root, (w, h));
    icon(b, root, sign, (20.0, h / 2.0), NAME);
    text(
        b,
        root,
        "label",
        label,
        (37.0, h / 2.0),
        w - 37.0,
        set(12.0, 500.0, NAME, TextAlign::Left),
    );
    let control = Control::new(ControlKind::Button { mode: ButtonMode::Trigger }).interacting(Interact {
        press: commands,
        ..Interact::default()
    });
    b.controls.insert(root, control.slot(SlotRole::Hovered, over.0));
    root
}

/// What is behind a panel `(w, h)` is not reached through it: put in the
/// panel before anything that is pressed.
pub fn blocks(b: &mut Builder<'_>, page: NodeId, (w, h): (f64, f64)) {
    let ground = b.add(page, draw::frame("ground", 0.0, 0.0, w, h));
    b.controls
        .insert(ground, Control::new(ControlKind::Button { mode: ButtonMode::Trigger }));
}

/// Something the window does (`effect_face::host`), only its icon, with its
/// middle at `(x, y)`.
pub fn ask(b: &mut Builder<'_>, parent: NodeId, what: Ask, sign: Icon, (x, y): (f64, f64)) -> NodeId {
    let root = b.add(parent, draw::frame(what.name(), x - 15.0, y - 15.0, 30.0, 30.0));
    let over = under_the_hand(b, root, (30.0, 30.0));
    icon(b, root, sign, (15.0, 15.0), SCALE);
    b.controls.insert(root, asking(what).slot(SlotRole::Hovered, over.0));
    root
}

/// A faint ground that says what the pointer is over can be pressed.
fn under_the_hand(b: &mut Builder<'_>, parent: NodeId, (w, h): (f64, f64)) -> NodeId {
    b.add(
        parent,
        round(
            draw::rect("hover", 0.0, 0.0, w, h, draw::solid(&at(HAIR, 0.12))),
            (h / 2.0).min(16.0),
        ),
    )
}

fn asking(what: Ask) -> Control {
    Control::new(ControlKind::Button { mode: ButtonMode::Trigger }).bound(Binding::action(what.address()))
}

/// The way to the rest of what the window has, a soft button `w` wide at
/// `(x, y)`: the effect's other views, its routing. There with [`window`].
pub fn window_bar(b: &mut Builder<'_>, parent: NodeId, (x, y, w): (f64, f64, f64)) {
    let label = "Views and routing";
    let here = b.add(parent, draw::frame("window", x, y, w, 26.0));
    let mut shown = Control::new(ControlKind::Readout);
    shown.show_if = Some(Condition::any_of(host::HERE, &[1.0]));
    b.controls.insert(here, shown);
    let root = b.add(here, draw::frame(label, 0.0, 0.0, w, 26.0));
    let over = under_the_hand(b, root, (w, 26.0));
    let line = outline(
        round(draw::frame("rim", 0.5, 0.5, w - 1.0, 25.0), 12.5),
        draw::solid(&at(RIM, 0.14)),
        1.0,
    );
    b.add(root, line);
    text(
        b,
        root,
        "label",
        label,
        (w / 2.0, 13.0),
        w,
        set(12.0, 500.0, NAME, TextAlign::Center),
    );
    b.controls.insert(root, asking(Ask::More).slot(SlotRole::Hovered, over.0));
}
