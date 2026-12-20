//! The Pro's parts, drawn with frame's kit and plain nodes: sections,
//! ring knobs, toggles, segmented choices, cycling chips and meters. Each
//! control drawn records which parameter it writes ([`Sheet`]).

use frame::document::proto::{CornerRadii, NodeId, TextAlign, Transform};
use frame::surface::kit::{Place, draw};
use frame::surface::proto::{Axis, Binding, ButtonMode, Condition, Control, ControlKind, HandleAxis, Orientation, SlotRole};
use frame::surface::widgets::Builder;
use parameters::{Parameter, ParameterId, Unit};

use crate::ProControl;

pub const GROUND: &str = "#121419";
pub const SECTION: &str = "#1f232b";
pub const WELL: &str = "#14171c";
pub const LINE: &str = "#2c313b";
pub const TEXT: &str = "#d9dde5";
pub const DIM: &str = "#8b93a3";
pub const FAINT: &str = "#5d6574";
pub const ACCENT: &str = "#38bdf8";
pub const AMBER: &str = "#f7b955";
pub const RED: &str = "#f87171";

/// The controls drawn so far, and the effect's parameters to draw them for.
pub struct Sheet {
    pub ns: &'static str,
    pub parameters: Vec<Parameter>,
    pub controls: Vec<ProControl>,
}

impl Sheet {
    pub fn new(ns: &'static str, parameters: Vec<Parameter>) -> Sheet {
        Sheet {
            ns,
            parameters,
            controls: Vec::new(),
        }
    }

    pub fn address(&self, id: &str) -> String {
        format!("{}/{id}", self.ns)
    }

    /// Parameter `id`, recorded as drawn.
    ///
    /// # Panics
    /// An id the effect hasn't got, or one drawn twice: the Pro is a literal.
    pub fn take(&mut self, id: &str) -> Parameter {
        let parameter = self
            .parameters
            .iter()
            .find(|p| matches!(&p.id, ParameterId::Name(n) if n == id))
            .unwrap_or_else(|| panic!("no parameter {id}"))
            .clone();
        assert!(!self.controls.iter().any(|c| c.id() == id), "{id} drawn twice");
        self.controls.push(ProControl {
            address: self.address(id),
            parameter: parameter.clone(),
            local: false,
            shown: None,
        });
        parameter
    }

    /// Parameter `id`, recorded as drawn by a component's control at
    /// `address` (under the namespace), which shows it as `shown` and
    /// writes it through `law` (Frame's manifest text; empty is `@same`).
    ///
    /// # Panics
    /// As [`Sheet::take`].
    pub fn map(&mut self, address: &str, id: &str, shown: Parameter, law: &str) {
        let parameter = self.take(id);
        let address = self.address(address);
        let last = self.controls.last_mut().expect("just taken");
        last.address = address;
        last.shown = Some((
            Parameter {
                name: parameter.name,
                ..shown
            },
            law.into(),
        ));
    }

    /// A control of the face's own, a choice of `labels`, recorded as drawn.
    pub fn local(&mut self, id: &str, name: &str, labels: &[&str]) -> Parameter {
        self.local_as(id, Parameter::choice(ParameterId::name(id), name, labels))
    }

    /// A control of the face's own, `parameter`, recorded as drawn.
    pub fn local_as(&mut self, id: &str, parameter: Parameter) -> Parameter {
        self.controls.push(ProControl {
            address: self.address(id),
            parameter: parameter.clone(),
            local: true,
            shown: None,
        });
        parameter
    }

    /// The parameter a control recorded at `address` shows.
    ///
    /// # Panics
    /// An address nothing recorded.
    pub fn shown(&self, address: &str) -> Parameter {
        let address = self.address(address);
        let c = self
            .controls
            .iter()
            .find(|c| c.address == address)
            .unwrap_or_else(|| panic!("nothing at {address}"));
        c.shown.as_ref().map_or_else(|| c.parameter.clone(), |(p, _)| p.clone())
    }
}

/// Move node `id` so its top-left is at `(x, y)` in its parent.
pub fn move_to(b: &mut Builder<'_>, id: NodeId, x: f64, y: f64) {
    if let Some(n) = b.scene.node_mut(id) {
        n.transform = Transform::translate(x, y);
    }
}

fn size_of(b: &Builder<'_>, id: NodeId) -> (f64, f64) {
    b.scene.node(id).map_or((0.0, 0.0), |n| (n.size.width, n.size.height))
}

/// A rounded panel with a title, `w × h` at `(x, y)`: the frame its parts go in.
pub fn section(b: &mut Builder<'_>, parent: NodeId, title: &str, (x, y, w, h): (f64, f64, f64, f64)) -> NodeId {
    let mut frame = draw::frame(title, x, y, w, h);
    frame.fills = vec![draw::solid(SECTION)];
    frame.corner_radii = CornerRadii::uniform(6.0);
    let frame = draw::stroked(frame, LINE, 1.0);
    let id = b.add(parent, frame);
    if !title.is_empty() {
        b.add(
            id,
            draw::text("title", &title.to_uppercase(), 10.0, 6.0, w - 20.0, 9.0, FAINT, TextAlign::Left),
        );
    }
    id
}

/// Text at `(x, y)`, `w` wide.
pub fn label(
    b: &mut Builder<'_>,
    parent: NodeId,
    text: &str,
    (x, y, w): (f64, f64, f64),
    size: f64,
    color: &str,
    align: TextAlign,
) -> NodeId {
    b.add(parent, draw::text(text, text, x, y, w, size, color, align))
}

/// A ring knob for parameter `id`, its shaft at `(cx, cy)`, `size` across.
pub fn knob(b: &mut Builder<'_>, sheet: &mut Sheet, parent: NodeId, id: &str, short: &str, at: (f64, f64), size: f64) -> NodeId {
    let parameter = sheet.take(id);
    ring(b, sheet, parent, &parameter, id, short, at, size)
}

/// A second ring knob on a control already recorded at `address` (one
/// the EQ graph draws too: the selected band's frequency).
pub fn knob_again(b: &mut Builder<'_>, sheet: &Sheet, parent: NodeId, address: &str, short: &str, at: (f64, f64), size: f64) -> NodeId {
    let parameter = sheet.shown(address);
    ring(b, sheet, parent, &parameter, address, short, at, size)
}

#[allow(clippy::too_many_arguments)]
fn ring(
    b: &mut Builder<'_>,
    sheet: &Sheet,
    parent: NodeId,
    parameter: &Parameter,
    id: &str,
    short: &str,
    (cx, cy): (f64, f64),
    size: f64,
) -> NodeId {
    let bipolar =
        parameter.min < 0.0 && parameter.max > 0.0 && matches!(parameter.unit, Unit::Decibels | Unit::Percent) && parameter.default == 0.0;
    let mut options = vec![format!("arc={ACCENT}")];
    if bipolar {
        options.push("bipolar".into());
    }
    let options: Vec<&str> = options.iter().map(String::as_str).collect();
    let mut place = Place::new(parameter.name.clone())
        .variant("dark")
        .size(size)
        .legend(short)
        .keep_case()
        .bind(Binding::param(sheet.address(id)))
        .options(&options);
    // A whole number (a step count, a controller) reads without decimals.
    if matches!(parameter.unit, Unit::Number { decimals: 0 }) {
        place = place.format(frame::feed::proto::ValueFormat {
            decimals: Some(0),
            ..Default::default()
        });
    }
    let root = frame::surface::kit::place(b, parent, "knob.plugin_ring", &place).unwrap_or_else(|e| panic!("{e}"));
    let (w, _) = size_of(b, root);
    move_to(b, root, cx - w / 2.0, cy - size / 2.0);
    root
}

/// A lit chip for toggle parameter `id`.
pub fn toggle(b: &mut Builder<'_>, sheet: &mut Sheet, parent: NodeId, id: &str, text: &str, rect: (f64, f64, f64, f64)) -> NodeId {
    sheet.take(id);
    toggle_again(b, sheet, parent, id, text, rect)
}

/// A lit chip on a toggle already recorded at `address`.
pub fn toggle_again(b: &mut Builder<'_>, sheet: &Sheet, parent: NodeId, address: &str, text: &str, rect: (f64, f64, f64, f64)) -> NodeId {
    chip(b, parent, text, rect, ButtonMode::Toggle, &sheet.address(address))
}

/// The block's power switch at `address`.
pub fn power(b: &mut Builder<'_>, parent: NodeId, address: &str, (x, y, w, h): (f64, f64, f64, f64)) -> NodeId {
    chip(b, parent, "ON", (x, y, w, h), ButtonMode::Toggle, address)
}

fn chip(b: &mut Builder<'_>, parent: NodeId, text: &str, (x, y, w, h): (f64, f64, f64, f64), mode: ButtonMode, address: &str) -> NodeId {
    let mut root = draw::frame(text, x, y, w, h);
    root.fills = vec![draw::solid(WELL)];
    root.corner_radii = CornerRadii::uniform(4.0);
    let root = b.add(parent, draw::stroked(root, LINE, 1.0));
    let mut lit = draw::rect("lit", 0.0, 0.0, w, h, draw::solid(&format!("{ACCENT}38")));
    lit.corner_radii = CornerRadii::uniform(4.0);
    let lit = b.add(root, draw::stroked(lit, ACCENT, 1.0));
    b.add(
        root,
        draw::text("text", text, 0.0, (h - 11.0) / 2.0 - 1.0, w, 9.5, TEXT, TextAlign::Center),
    );
    let control = Control::new(ControlKind::Button { mode })
        .bound(Binding::param(address.to_string()))
        .slot(SlotRole::Led, lit.0);
    b.controls.insert(root, control);
    root
}

/// One segment per option of choice parameter `id`, `(x, y, w, h)` in all.
pub fn segments(b: &mut Builder<'_>, sheet: &mut Sheet, parent: NodeId, id: &str, rect: (f64, f64, f64, f64), short: &[&str]) -> NodeId {
    let parameter = sheet.take(id);
    segments_of(b, &parameter, &sheet.address(id), parent, rect, short)
}

/// A segment per option of a choice already recorded at `address`.
pub fn segments_again(
    b: &mut Builder<'_>,
    sheet: &Sheet,
    parent: NodeId,
    address: &str,
    rect: (f64, f64, f64, f64),
    short: &[&str],
) -> NodeId {
    let parameter = sheet.shown(address);
    segments_of(b, &parameter, &sheet.address(address), parent, rect, short)
}

/// A segment per option of the face's own choice `id` (`labels`).
pub fn local_segments(
    b: &mut Builder<'_>,
    sheet: &mut Sheet,
    parent: NodeId,
    id: &str,
    name: &str,
    labels: &[&str],
    rect: (f64, f64, f64, f64),
) -> NodeId {
    let parameter = sheet.local(id, name, labels);
    segments_of(b, &parameter, &sheet.address(id), parent, rect, &[])
}

fn segments_of(
    b: &mut Builder<'_>,
    parameter: &Parameter,
    address: &str,
    parent: NodeId,
    (x, y, w, h): (f64, f64, f64, f64),
    short: &[&str],
) -> NodeId {
    let Unit::Choice(names) = &parameter.unit else {
        panic!("{address} isn't a choice")
    };
    let address = address.to_string();
    let mut row = draw::frame(&parameter.name, x, y, w, h);
    row.fills = vec![draw::solid(WELL)];
    row.corner_radii = CornerRadii::uniform(4.0);
    let row = b.add(parent, draw::stroked(row, LINE, 1.0));
    let count = names.len();
    let each = w / count as f64;
    for (at, name) in names.iter().enumerate() {
        let text = short.get(at).copied().unwrap_or(name.as_str());
        let mut cell = draw::frame(name, at as f64 * each, 0.0, each, h);
        cell.fills = vec![];
        let cell = b.add(row, cell);
        let mut lit = draw::rect("lit", 1.0, 1.0, each - 2.0, h - 2.0, draw::solid(&format!("{ACCENT}30")));
        lit.corner_radii = CornerRadii::uniform(3.0);
        let lit = b.add(cell, draw::stroked(lit, ACCENT, 1.0));
        if at > 0 {
            b.add(cell, draw::rect("rule", 0.0, 4.0, 1.0, h - 8.0, draw::solid(LINE)));
        }
        b.add(
            cell,
            draw::text("text", text, 0.0, (h - 11.0) / 2.0 - 1.0, each, 9.5, TEXT, TextAlign::Center),
        );
        let control = Control::new(ControlKind::Button {
            mode: ButtonMode::Select {
                index: at as u32,
                count: count as u32,
            },
        })
        .bound(Binding::param(address.clone()))
        .slot(SlotRole::Led, lit.0);
        b.controls.insert(cell, control);
    }
    row
}

/// A chip that steps choice parameter `id` to its next option, printing it.
pub fn cycle(b: &mut Builder<'_>, sheet: &mut Sheet, parent: NodeId, id: &str, legend: &str, rect: (f64, f64, f64, f64)) -> NodeId {
    sheet.take(id);
    cycle_again(b, sheet, parent, id, legend, rect)
}

/// A cycling chip on a choice already recorded at `address`.
pub fn cycle_again(
    b: &mut Builder<'_>,
    sheet: &Sheet,
    parent: NodeId,
    address: &str,
    legend: &str,
    (x, y, w, h): (f64, f64, f64, f64),
) -> NodeId {
    let address = sheet.address(address);
    let mut root = draw::frame(legend, x, y, w, h);
    root.fills = vec![draw::solid(WELL)];
    root.corner_radii = CornerRadii::uniform(4.0);
    let root = b.add(parent, draw::stroked(root, LINE, 1.0));
    let label = b.add(
        root,
        draw::text("legend", legend, 6.0, (h - 11.0) / 2.0 - 1.0, w * 0.45, 8.5, DIM, TextAlign::Left),
    );
    let value = b.add(
        root,
        draw::text(
            "value",
            "",
            w * 0.45,
            (h - 11.0) / 2.0 - 1.0,
            w * 0.55 - 6.0,
            9.5,
            TEXT,
            TextAlign::Right,
        ),
    );
    let control = Control::new(ControlKind::Button { mode: ButtonMode::Cycle })
        .bound(Binding::param(address))
        .slot(SlotRole::Label, label.0)
        .slot(SlotRole::Value, value.0);
    b.controls.insert(root, control);
    root
}

/// A frame `(x, y, w, h)` that is a control of no value, shown only while
/// choice `address` is one of `values`: everything in it hides, and stops
/// taking the hand, with it (a page; one band's or one source's controls).
/// What is drawn in it is placed in its own coordinates.
pub fn shown_when(
    b: &mut Builder<'_>,
    parent: NodeId,
    name: &str,
    (x, y, w, h): (f64, f64, f64, f64),
    address: &str,
    values: &[f64],
) -> NodeId {
    let mut frame = draw::frame(name, x, y, w, h);
    frame.fills = vec![];
    let id = b.add(parent, frame);
    let mut control = Control::new(ControlKind::Readout);
    control.show_if = Some(Condition::any_of(address.to_string(), values));
    b.controls.insert(id, control);
    id
}

/// One cell per option of choice parameter `id`, `columns` to a row,
/// `(x, y, w, h)` in all: a choice too long for one row (the profiles, a
/// band's styles).
pub fn grid(
    b: &mut Builder<'_>,
    sheet: &mut Sheet,
    parent: NodeId,
    id: &str,
    (x, y, w, h): (f64, f64, f64, f64),
    columns: usize,
) -> NodeId {
    let parameter = sheet.take(id);
    let address = sheet.address(id);
    let Unit::Choice(names) = &parameter.unit else {
        panic!("{address} isn't a choice")
    };
    let mut well = draw::frame(&parameter.name, x, y, w, h);
    well.fills = vec![draw::solid(WELL)];
    well.corner_radii = CornerRadii::uniform(4.0);
    let well = b.add(parent, draw::stroked(well, LINE, 1.0));
    let count = names.len();
    let rows = count.div_ceil(columns);
    let (cw, ch) = (w / columns as f64, h / rows as f64);
    for (at, name) in names.iter().enumerate() {
        let (cx, cy) = ((at % columns) as f64 * cw, (at / columns) as f64 * ch);
        let mut cell = draw::frame(name, cx, cy, cw, ch);
        cell.fills = vec![];
        let cell = b.add(well, cell);
        let mut lit = draw::rect("lit", 1.0, 1.0, cw - 2.0, ch - 2.0, draw::solid(&format!("{ACCENT}30")));
        lit.corner_radii = CornerRadii::uniform(3.0);
        let lit = b.add(cell, draw::stroked(lit, ACCENT, 1.0));
        b.add(
            cell,
            draw::text("text", name, 2.0, (ch - 11.0) / 2.0 - 1.0, cw - 4.0, 9.5, TEXT, TextAlign::Center),
        );
        let control = Control::new(ControlKind::Button {
            mode: ButtonMode::Select {
                index: at as u32,
                count: count as u32,
            },
        })
        .bound(Binding::param(address.clone()))
        .slot(SlotRole::Led, lit.0);
        b.controls.insert(cell, control);
    }
    well
}

/// A vertical lane for parameter `id` (a step's value): drag it, its
/// value printed under it. `centre` rules its middle (a bipolar value).
pub fn lane(b: &mut Builder<'_>, sheet: &mut Sheet, parent: NodeId, id: &str, (x, y, w, h): (f64, f64, f64, f64), centre: bool) -> NodeId {
    sheet.take(id);
    let mut root = draw::frame(id, x, y, w, h);
    root.fills = vec![draw::solid(WELL)];
    root.corner_radii = CornerRadii::uniform(3.0);
    let root = b.add(parent, draw::stroked(root, LINE, 1.0));
    if centre {
        b.add(root, draw::rect("centre", 2.0, h / 2.0 - 0.5, w - 4.0, 1.0, draw::solid(FAINT)));
    }
    let mut thumb = draw::rect("thumb", 1.0, 0.0, w - 2.0, 4.0, draw::solid(ACCENT));
    thumb.corner_radii = CornerRadii::uniform(2.0);
    let thumb = b.add(root, thumb);
    let value = b.add(
        root,
        draw::text("value", "", -12.0, h + 4.0, w + 24.0, 8.5, TEXT, TextAlign::Center),
    );
    let control = Control::new(ControlKind::Fader {
        orientation: Orientation::Vertical,
    })
    .bound(Binding::param(sheet.address(id)))
    .slot(SlotRole::Thumb, thumb.0)
    .slot(SlotRole::Value, value.0);
    b.controls.insert(root, control);
    root
}

/// A wide strip for parameter `id` dragged sideways, its legend at the
/// left and its value (a choice's option) at the right, a thumb along its
/// foot: a choice with too many options to show (a route's target), or a
/// bipolar amount in a row (a route's depth).
pub fn strip(b: &mut Builder<'_>, sheet: &mut Sheet, parent: NodeId, id: &str, legend: &str, (x, y, w, h): (f64, f64, f64, f64)) -> NodeId {
    sheet.take(id);
    let address = sheet.address(id);
    let mut root = draw::frame(legend, x, y, w, h);
    root.fills = vec![draw::solid(WELL)];
    root.corner_radii = CornerRadii::uniform(4.0);
    let root = b.add(parent, draw::stroked(root, LINE, 1.0));
    let text_y = (h - 11.0) / 2.0 - 2.0;
    let split = if legend.is_empty() { 0.0 } else { 58.0_f64.min(w * 0.4) };
    if !legend.is_empty() {
        b.add(
            root,
            draw::text("legend", legend, 8.0, text_y, split - 8.0, 8.5, DIM, TextAlign::Left),
        );
    }
    let value = b.add(
        root,
        draw::text("value", "", split, text_y, w - split - 8.0, 9.5, TEXT, TextAlign::Right),
    );
    let track = b.add(root, draw::frame("track", 4.0, h - 4.0, w - 8.0, 2.0));
    let mut thumb = draw::rect("thumb", 0.0, 0.0, 14.0, 2.0, draw::solid(ACCENT));
    thumb.corner_radii = CornerRadii::uniform(1.0);
    let thumb = b.add(track, thumb);
    let control = Control::new(ControlKind::Fader {
        orientation: Orientation::Horizontal,
    })
    .bound(Binding::param(address))
    .slot(SlotRole::Thumb, thumb.0)
    .slot(SlotRole::Value, value.0);
    b.controls.insert(root, control);
    root
}

/// A chip that steps choice parameter `id` to its next option, the option
/// printed across it (no legend: a narrow column's own).
pub fn step_chip(b: &mut Builder<'_>, sheet: &mut Sheet, parent: NodeId, id: &str, (x, y, w, h): (f64, f64, f64, f64)) -> NodeId {
    sheet.take(id);
    let mut root = draw::frame(id, x, y, w, h);
    root.fills = vec![draw::solid(WELL)];
    root.corner_radii = CornerRadii::uniform(4.0);
    let root = b.add(parent, draw::stroked(root, LINE, 1.0));
    let value = b.add(
        root,
        draw::text("value", "", 2.0, (h - 11.0) / 2.0 - 1.0, w - 4.0, 8.5, TEXT, TextAlign::Center),
    );
    let control = Control::new(ControlKind::Button { mode: ButtonMode::Cycle })
        .bound(Binding::param(sheet.address(id)))
        .slot(SlotRole::Value, value.0);
    b.controls.insert(root, control);
    root
}

/// An XY pad for 0–1 parameters `x_id` and `y_id` (shown 0–100 %): a
/// square well and a handle dragged inside it.
pub fn pad(b: &mut Builder<'_>, sheet: &mut Sheet, parent: NodeId, x_id: &str, y_id: &str, (x, y, side): (f64, f64, f64)) -> NodeId {
    sheet.take(x_id);
    sheet.take(y_id);
    let mut area = draw::frame("pad", x, y, side, side);
    area.fills = vec![draw::solid(WELL)];
    area.corner_radii = CornerRadii::uniform(4.0);
    let area = b.add(parent, draw::stroked(area, LINE, 1.0));
    for at in 1..4 {
        let u = side * f64::from(at) / 4.0;
        let tint = if at == 2 { LINE } else { "#1d2129" };
        b.add(area, draw::rect("rule", u - 0.5, 0.0, 1.0, side, draw::solid(tint)));
        b.add(area, draw::rect("rule", 0.0, u - 0.5, side, 1.0, draw::solid(tint)));
    }
    const BOX: f64 = 44.0;
    let mut handle = draw::frame("handle", (side - BOX) / 2.0, (side - BOX) / 2.0, BOX, BOX);
    handle.fills = vec![];
    let handle = b.add(area, handle);
    let dot = draw::stroked(
        draw::circle("dot", BOX / 2.0, BOX / 2.0, 9.0, draw::solid(&format!("{ACCENT}55"))),
        ACCENT,
        2.0,
    );
    b.add(handle, dot);
    let percent = Axis::Linear { min: 0.0, max: 100.0 };
    let kind = ControlKind::Handle {
        x: Some(Binding::param(sheet.address(x_id))),
        y: Some(Binding::param(sheet.address(y_id))),
        wheel: None,
        x_map: HandleAxis::new(percent.clone()),
        y_map: HandleAxis::new(percent),
    };
    b.controls.insert(handle, Control::new(kind));
    area
}

/// Control `root` shown only while choice `address` is `value`.
pub fn only_when(b: &mut Builder<'_>, root: NodeId, address: &str, value: f64) {
    only_when_any(b, root, address, &[value]);
}

/// The controls in `root`'s subtree (a segmented row's cells too) shown
/// only while choice `address` is one of `values`.
pub fn only_when_any(b: &mut Builder<'_>, root: NodeId, address: &str, values: &[f64]) {
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if let Some(control) = b.controls.get_mut(&id) {
            control.show_if = Some(frame::surface::proto::Condition::any_of(address.to_string(), values));
        }
        if let Some(n) = b.scene.node(id) {
            stack.extend(n.children.iter().copied());
        }
    }
}

/// A vertical bar meter on stream `stream`, channel `channel`; `reduction`
/// reads a gain-reduction stream, empty at no reduction.
pub fn meter(
    b: &mut Builder<'_>,
    parent: NodeId,
    stream: &str,
    channel: Option<u8>,
    (x, y, w, h): (f64, f64, f64, f64),
    color: &str,
    reduction: bool,
) -> NodeId {
    if reduction {
        return reduction_ladder(b, parent, stream, (x, y, w, h), color);
    }
    let mut root = draw::frame(stream, x, y, w, h);
    root.fills = vec![draw::solid(WELL)];
    root.corner_radii = CornerRadii::uniform(2.0);
    root.clips_content = true;
    let root = b.add(parent, root);
    let fill = b.add(
        root,
        draw::rect(
            "fill",
            0.0,
            0.0,
            w,
            h,
            draw::linear(90.0, &[(0.0, color), (0.8, color), (1.0, RED)]),
        ),
    );
    let peak = b.add(root, draw::rect("peak", 0.0, 0.0, w, 2.0, draw::solid(TEXT)));
    let mut binding = Binding::stream(stream);
    if let frame::surface::proto::Source::Stream { channel: c, .. } = &mut binding.source {
        *c = channel;
    }

    let control = Control::new(ControlKind::Meter {
        orientation: Orientation::Vertical,
    })
    .bound(binding)
    .slot(SlotRole::Fill, fill.0)
    .slot(SlotRole::PeakHold, peak.0);
    b.controls.insert(root, control);
    root
}

/// A gain-reduction ladder hanging from the top: 0 dB at the top, each
/// lamp lit once the reduction reaches it, down to `GR_SPAN` dB.
fn reduction_ladder(b: &mut Builder<'_>, parent: NodeId, stream: &str, (x, y, w, h): (f64, f64, f64, f64), color: &str) -> NodeId {
    const LAMPS: usize = 24;
    const GR_SPAN: f64 = 24.0;
    let mut root = draw::frame(stream, x, y, w, h);
    root.fills = vec![draw::solid(WELL)];
    root.corner_radii = CornerRadii::uniform(2.0);
    let root = b.add(parent, root);
    let pitch = h / LAMPS as f64;
    let mut control = Control::new(ControlKind::Gauge {
        sweep_degrees: 0.0,
        floor_db: 0.0,
        ceiling_db: -GR_SPAN,
    })
    .bound(Binding::stream(stream));
    for at in 0..LAMPS {
        let lamp = b.add(
            root,
            draw::rect("lamp", 0.0, at as f64 * pitch + 0.5, w, pitch - 1.0, draw::solid(color)),
        );
        control = control.slot(SlotRole::Led, lamp.0);
    }
    b.controls.insert(root, control);
    root
}

/// The text a choice's option is shortened to on a narrow segment.
#[must_use]
pub fn short_name(name: &str) -> &str {
    match name {
        "Fairchild 670" => "Fairchild",
        "Manley Vari-Mu" => "Vari-Mu",
        "1176 Silver" => "1176 Slv",
        other => other,
    }
}
