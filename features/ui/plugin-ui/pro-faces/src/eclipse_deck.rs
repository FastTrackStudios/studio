//! What the time-based effects in Eclipse are built of, over `eclipse`'s
//! parts: the room of their window, a deck of knobs in the dark below a
//! picture, drawers and choices, each bound to a parameter of the sheet.

use frame::document::proto::{NodeId, Paint, Size, StrokeCap, TextAlign};
use frame::feed::proto::ValueFormat;
use frame::surface::kit::draw;
use frame::surface::proto::{Binding, Command, Condition, Control, ControlKind, CurveInput, ParamAddr, Placement, Show, SlotRole};
use frame::surface::widgets::Builder;

use crate::eclipse::{self, Form, Knob, Screen, Theme, at, set};
use crate::eclipse_menu::{self as menus, Above, Face, Icon, Row};
use crate::kit::Sheet;

/// Where the window's parts are on one screen.
#[derive(Clone, Copy)]
pub struct Room {
    pub on: Screen,
    pub w: f64,
    pub head: f64,
    pub bottom: f64,
    /// The picture ends here; the scale and the meters stand right of it.
    pub right: f64,
    /// The pane at the picture's left.
    pub pane: f64,
    /// How large the knobs are beside a desk's; the big ones.
    pub k: f64,
    pub big: f64,
    /// The big knobs' middles, and those of the row under them.
    pub row: f64,
    pub under: f64,
    pub columns: [f64; 6],
    /// Where the dark of the deck begins.
    pub deck: f64,
    /// How large a drawer is drawn.
    pub drawers: f64,
}

impl Room {
    pub fn new(on: Screen) -> Self {
        let (bottom, right, k) = (on.bottom(), on.side(118.0), on.pick(1.0, 1.28));
        let columns = if on.touch {
            [0.142, 0.292, 0.445, 0.598, 0.748, 0.888]
        } else {
            [0.142, 0.292, 0.443, 0.594, 0.744, 0.884]
        };
        let (big, row) = (on.pick(40.0, 39.0 * k), bottom - on.pick(172.0, 214.0));
        Self {
            on,
            w: on.w,
            head: on.head,
            bottom,
            right,
            pane: right * on.pick(0.325, 0.345),
            k,
            big,
            row,
            under: bottom - on.pick(49.0, 56.0),
            columns: columns.map(|at| at * right),
            deck: row - big - on.pick(27.0, 34.0),
            drawers: on.pick(1.0, 1.17),
        }
    }
}

/// One effect being drawn: its colour, its room, its controls, and where its
/// menus and drawers go.
pub struct Deck<'a> {
    pub look: Theme,
    pub room: Room,
    pub sheet: &'a mut Sheet,
    pub above: Above,
}

/// What a knob shows: its parameter, its name and its unit.
pub type Named<'a> = (&'a str, &'a str, &'a str);

pub fn hair(alpha: f64) -> Paint {
    draw::solid(&at(eclipse::HAIR, alpha))
}

/// A frame the size of the window that is there while `when` holds.
pub fn shown_while(b: &mut Builder<'_>, room: Room, parent: NodeId, name: &str, when: Condition) -> NodeId {
    let holder = b.add(parent, draw::frame(name, 0.0, 0.0, room.w, room.on.h));
    let mut shown = Control::new(ControlKind::Readout);
    shown.show_if = Some(when);
    b.controls.insert(holder, shown);
    holder
}

/// `made` is there while `when` holds.
pub fn only_while(b: &mut Builder<'_>, made: NodeId, when: Condition) {
    b.controls.get_mut(&made).expect("a control").show_if = Some(when);
}

/// Sets `address` to `value` when it is pressed.
pub fn sets(address: &str, value: f64) -> Vec<Command> {
    vec![Command::Set {
        addr: ParamAddr::new(address),
        value,
    }]
}

/// `n` drawn as dashes.
pub fn dashed(b: &mut Builder<'_>, id: NodeId, dash: [f64; 2]) {
    if let Some(n) = b.scene.node_mut(id) {
        n.stroke.dash_pattern = dash.to_vec();
        n.stroke.cap = StrokeCap::None;
    }
}

/// A curve's inputs from constants: `name` with its value.
pub fn constants<'a>(of: impl IntoIterator<Item = (&'a str, f64)>) -> Vec<CurveInput> {
    of.into_iter().map(|(name, value)| CurveInput::constant(name, value)).collect()
}

/// A balance from left to right, its middle said as such.
pub fn balance() -> ValueFormat {
    eclipse::number(2, true).mark(0.0, "C")
}

pub fn whole() -> ValueFormat {
    eclipse::number(0, false)
}

/// A number beside its name, with its own unit.
pub fn measured(decimals: u8, sign: bool) -> ValueFormat {
    ValueFormat {
        unit: None,
        ..eclipse::number(decimals, sign)
    }
}

/// The window's own ground, and its size.
pub fn ground(b: &mut Builder<'_>, look: Theme, room: Room, root: NodeId) {
    if let Some(n) = b.scene.node_mut(root) {
        n.size = Size {
            width: room.w,
            height: room.on.h,
        };
        n.clips_content = true;
        n.fills = vec![draw::solid(look.ground.floor)];
    }
    look.well(b, root, (room.w, room.head, room.bottom));
}

/// Menus and drawers over everything, once all else is drawn.
pub fn finish(b: &mut Builder<'_>, room: Room, root: NodeId, above: Above) {
    if let Some(floating) = b.scene.node_mut(root) {
        floating.children.retain(|id| *id != above.root);
        floating.children.push(above.root);
    }
    if room.on.touch {
        eclipse::for_fingers(b);
    }
}

impl Deck<'_> {
    /// The dark the knobs stand in.
    pub fn dark(&self, b: &mut Builder<'_>, root: NodeId) {
        let g = self.room;
        let night = |alpha: f64| at(self.look.ground.floor, alpha);
        let fall = draw::linear(
            180.0,
            &[(0.0, &night(0.0)), (0.16, &night(0.72)), (0.4, &night(0.93)), (1.0, &night(0.97))],
        );
        b.add(root, draw::rect("deck", 0.0, g.deck, g.right + 4.0, g.bottom - g.deck, fall));
    }

    pub fn address(&self, id: &str) -> String {
        self.sheet.address(id)
    }

    /// Parameter `id`'s control, recorded once however often it is drawn.
    pub fn own(&mut self, id: &str) -> String {
        let address = self.sheet.address(id);
        if !self.sheet.controls.iter().any(|c| c.address == address) {
            self.sheet.take(id);
        }
        address
    }

    /// A knob of any form.
    pub fn turned(
        &mut self,
        b: &mut Builder<'_>,
        parent: NodeId,
        form: Form,
        (id, name, unit): Named<'_>,
        (at, radius): ((f64, f64), f64),
        format: ValueFormat,
    ) -> NodeId {
        let address = self.own(id);
        let knob = Knob {
            form,
            address: &address,
            name,
            unit,
            at,
            radius,
            format,
        };
        self.look.knob(b, parent, &knob).0
    }

    /// A knob with its value on its cap and its name under it.
    pub fn knob(&mut self, b: &mut Builder<'_>, parent: NodeId, named: Named<'_>, place: ((f64, f64), f64), format: ValueFormat) -> NodeId {
        self.turned(b, parent, Form::Cap, named, place, format)
    }

    /// A small one, its value on its cap.
    pub fn small(
        &mut self,
        b: &mut Builder<'_>,
        parent: NodeId,
        (id, name): (&str, &str),
        place: ((f64, f64), f64),
        format: ValueFormat,
    ) -> NodeId {
        self.turned(b, parent, Form::Small, (id, name, ""), place, format)
    }

    /// One of the row under the big ones, in column `column`, name and value
    /// beside it.
    pub fn beside(&mut self, b: &mut Builder<'_>, parent: NodeId, (id, name): (&str, &str), column: usize, format: ValueFormat) -> NodeId {
        let g = self.room;
        let place = ((g.columns[column] - 32.0 * g.k, g.under), 15.0 * g.k);
        self.turned(b, parent, Form::Beside, (id, name, ""), place, format)
    }

    /// A small word that switches `id`, at the shoulder of the big knob in
    /// column `column`.
    pub fn shoulder(&mut self, b: &mut Builder<'_>, parent: NodeId, (id, name): (&str, &str), column: usize) -> NodeId {
        let g = self.room;
        let address = self.own(id);
        let size = (34.0 * g.on.pick(1.0, 1.2), 20.0 * g.on.pick(1.0, 1.3));
        let at = (g.columns[column] + g.big * 0.72 + 6.0, g.row - g.big - g.on.pick(3.0, 6.0));
        self.look.word(b, parent, name, &address, (at.0, at.1, size.0, size.1))
    }

    pub fn word(&mut self, b: &mut Builder<'_>, parent: NodeId, (id, name): (&str, &str), at: (f64, f64, f64, f64)) -> NodeId {
        let address = self.own(id);
        self.look.word(b, parent, name, &address, at)
    }

    /// A choice of `id`, `says` its options' names, `icons` before them.
    #[allow(clippy::too_many_arguments, reason = "a choice is its place, its face and what it says")]
    pub fn choice(
        &mut self,
        b: &mut Builder<'_>,
        parent: NodeId,
        (id, name): (&str, &str),
        at: (f64, f64, f64, f64),
        face: Face,
        says: &[&str],
        icons: &[Icon],
        beside: bool,
    ) -> NodeId {
        let address = self.own(id);
        let rows = says.iter().enumerate().map(|(i, label)| {
            let row = Row::option(label, &address, i as f64);
            match icons.get(i) {
                Some(icon) => row.with(*icon),
                None => row,
            }
        });
        let list = self.look.menu(b, self.above, name, at.2.max(170.0), rows.collect(), None);
        let icons = if beside { icons } else { &[] };
        self.look.choice(b, parent, name, &address, at, face, icons, (list, says)).0
    }

    /// A choice in the bottom bar.
    pub fn foot_choice(&mut self, b: &mut Builder<'_>, bar: NodeId, (id, name): (&str, &str), place: (f64, f64), says: &[&str]) {
        let address = self.own(id);
        let rows = says.iter().enumerate();
        let rows = rows.map(|(i, label)| Row::option(label, &address, i as f64)).collect();
        let list = self.look.menu(b, self.above, name, 150.0, rows, None);
        let item = eclipse::footer_item(b, bar, self.room.on, name, &address, place, Some(list), None);
        b.controls.get_mut(&item).expect("an item").format = Some(ValueFormat::labels(says));
    }

    /// A value in the bottom bar.
    pub fn foot_value(
        &mut self,
        b: &mut Builder<'_>,
        bar: NodeId,
        (id, name): (&str, &str),
        place: (f64, f64),
        format: ValueFormat,
    ) -> NodeId {
        let address = self.own(id);
        eclipse::footer_item(b, bar, self.room.on, name, &address, place, None, Some(format))
    }

    /// A word in the bottom bar that switches `id`.
    pub fn foot_word(&mut self, b: &mut Builder<'_>, bar: NodeId, (id, name): (&str, &str), x: f64) {
        let (size, h) = (self.room.on.pick(12.0, 13.5), self.room.on.foot - 8.0);
        self.word(b, bar, (id, name), (x, 4.0, 18.0 + eclipse::width(name, size), h));
    }

    /// Opens drawer `value` of `drawer` from the bottom bar, and closes it
    /// while it is open.
    pub fn foot_drawer(&self, b: &mut Builder<'_>, bar: NodeId, name: &str, (drawer, value): (&str, f64), x: f64) {
        let (size, h) = (self.room.on.pick(12.0, 13.5), self.room.on.foot - 8.0);
        let w = 18.0 + eclipse::width(name, size);
        for open in [false, true] {
            let here = Condition::any_of(drawer, &[value]);
            let commands = sets(drawer, if open { 0.0 } else { value });
            let tab = self.look.tab(b, bar, name, (x, 4.0, w, h), (size, open), commands);
            only_while(b, tab, if open { here } else { here.negated() });
        }
    }

    /// The header's sign that opens drawer `value`.
    pub fn more(&self, b: &mut Builder<'_>, root: NodeId, (drawer, value): (&str, f64)) {
        let g = self.room;
        for open in [false, true] {
            let sign = if open { Icon::Close } else { Icon::More };
            let commands = sets(drawer, if open { 0.0 } else { value });
            let made = menus::act(b, root, "More", sign, (g.w - 29.0 * g.on.apart(), g.head / 2.0), commands);
            let here = Condition::any_of(drawer, &[value]);
            only_while(b, made, if open { here } else { here.negated() });
        }
    }

    /// Drawer `value`'s panel, `size` large as on a desk, with a cross that
    /// closes it.
    pub fn drawer(&self, b: &mut Builder<'_>, name: &str, (drawer, value): (&str, f64), (w, h): (f64, f64)) -> NodeId {
        let g = self.room;
        let holder = eclipse::enlarged(b, self.above.root, (14.0, g.head + 18.0, w, h), g.drawers);
        let mut shown = Control::new(ControlKind::Readout);
        shown.show_if = Some(Condition::any_of(drawer, &[value]));
        b.controls.insert(holder, shown);
        let page = self.look.panel(b, holder, name, (w, h), if h < 200.0 { 0.62 } else { 1.0 }).root;
        menus::blocks(b, page, (w, h));
        menus::act(b, page, "Close", Icon::Close, (w - 28.0, 26.0), sets(drawer, 0.0));
        page
    }

    /// The panel of a picked item, in the place of the knobs: what holds it,
    /// for the control that shows it ([`follows`]), and the panel, `(w, h)`
    /// large as on a desk.
    pub fn picked(&self, b: &mut Builder<'_>, name: &str, (w, h): (f64, f64)) -> (NodeId, NodeId) {
        let g = self.room;
        let k = g.on.pick(1.0, 1.3);
        // Dark from where the deck's largest knobs begin to glow.
        let top = g.deck + 7.0;
        let tall = g.bottom - top;
        let mut holder = draw::frame(name, 0.0, top, g.right + 4.0, tall);
        let floor = |alpha: f64| at(self.look.ground.floor, alpha);
        holder.fills = vec![draw::linear(
            180.0,
            &[(0.0, &floor(0.0)), (0.04, &floor(0.98)), (0.1, &floor(1.0)), (1.0, &floor(1.0))],
        )];
        let holder = b.add(self.above.root, holder);
        menus::blocks(b, holder, (g.right + 4.0, tall));
        let inside = eclipse::enlarged(b, holder, (14.0, (tall - h * k) / 2.0 + g.on.pick(6.0, 8.0), w, h), k);
        (holder, self.look.panel(b, inside, "shell", (w, h), 1.0).root)
    }
}

/// The unit of knob `made` gives way to what `of` is now, as `format` has it:
/// how long a note is.
pub fn unit_reads(b: &mut Builder<'_>, made: NodeId, g: Room, of: Binding, format: ValueFormat) {
    if let Some(control) = b.controls.get_mut(&made) {
        control.slots.retain(|slot| slot.role != SlotRole::Unit);
    }
    let within = b.scene.node(made).map(|n| n.children.clone()).unwrap_or_default();
    for id in within {
        if let Some(n) = b.scene.node_mut(id).filter(|n| n.name == "unit") {
            n.visible = false;
        }
    }
    let (reach, r) = (g.big + 7.0, g.big);
    let holder = b.add(made, draw::frame("length", 0.0, reach + r * 0.42 - 9.0, reach * 2.0, 18.0));
    let small = set((r * 0.27).max(10.0), 450.0, eclipse::DIM, TextAlign::Center);
    let value = eclipse::text(b, holder, "value", "", (reach, 9.0), r * 2.0, small);
    let shown = Control::new(ControlKind::Readout).bound(of).formatted(format);
    b.controls.insert(holder, shown.slot(SlotRole::Value, value.0));
}

/// A panel for the picked item of `each`, where it is drawn.
pub fn follows(each: NodeId, grip: NodeId) -> Control {
    Control::new(ControlKind::Popover {
        anchor: Some(grip.0),
        placement: Placement::Pinned,
        gap: 0.0,
        show: Show::Active,
        context: Some(each.0),
    })
}

pub fn caption(b: &mut Builder<'_>, page: NodeId, name: &str, (x, y): (f64, f64)) {
    let quiet = set(12.0, 450.0, eclipse::DIM, TextAlign::Left);
    eclipse::text(b, page, "caption", name, (x, y), 200.0, quiet);
}

/// `control` with each of `nodes` as a `role`.
pub fn slotted(control: Control, role: SlotRole, nodes: impl IntoIterator<Item = NodeId>) -> Control {
    nodes.into_iter().fold(control, |c, id| c.slot(role, id.0))
}
