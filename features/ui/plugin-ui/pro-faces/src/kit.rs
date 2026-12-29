//! The parts of a Pro still in the old look, drawn with frame's kit and plain
//! nodes: sections, ring knobs, toggles, file pickers and meters. Each control
//! drawn records which parameter it writes ([`Sheet`]).

use frame::document::proto::{CornerRadii, NodeId, TextAlign, Transform};
use frame::surface::kit::{Place, draw};
use frame::surface::proto::{Binding, ButtonMode, Control, ControlKind, Orientation, SlotRole};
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
    /// What its pictures read but nobody turns.
    pub views: Vec<crate::ProView>,
    pub parameters: Vec<Parameter>,
    pub controls: Vec<ProControl>,
}

impl Sheet {
    pub fn new(ns: &'static str, parameters: Vec<Parameter>) -> Sheet {
        Sheet {
            ns,
            parameters,
            controls: Vec::new(),
            views: Vec::new(),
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

    /// A view `<ns>/<name>` of parameter `param` through `law`, in `range`:
    /// what a picture reads; its address.
    pub fn view(&mut self, name: &str, param: &str, law: &str, range: (f64, f64)) -> String {
        let address = self.address(name);
        self.views.push(crate::ProView {
            address: address.clone(),
            param: param.to_string(),
            law: law.to_string(),
            range,
            synced: None,
            beats: false,
        });
        address
    }

    /// A view of time parameter `param` (as it is) that, while parameter
    /// `when` is at `is`, shows the length of note-value parameter `note`
    /// at the host's tempo instead.
    pub fn synced_view(&mut self, name: &str, param: &str, range: (f64, f64), (when, is, note): (&str, f64, &str)) -> String {
        let address = self.view(name, param, "@same", range);
        if let Some(view) = self.views.last_mut() {
            view.synced = Some((when.to_string(), is, note.to_string()));
        }
        address
    }

    /// [`Self::synced_view`] in quarter notes at the host's tempo, which a
    /// handle can move: it sets the time, or the note nearest to it.
    pub fn beats_view(&mut self, name: &str, param: &str, range: (f64, f64), synced: (&str, f64, &str)) -> String {
        let address = self.synced_view(name, param, range, synced);
        if let Some(view) = self.views.last_mut() {
            view.beats = true;
        }
        address
    }

    /// A view of the host's tempo ([`TEMPO`]), quarter notes a minute:
    /// what a picture's beat grid follows.
    pub fn tempo_view(&mut self) -> String {
        self.view("bpm_picture", TEMPO, "@same", (20.0, 400.0))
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
}

/// Move node `id` so its top-left is at `(x, y)` in its parent.
pub fn move_to(b: &mut Builder<'_>, id: NodeId, x: f64, y: f64) {
    if let Some(n) = b.scene.node_mut(id) {
        n.transform = Transform::translate(x, y);
    }
}

/// Draw `id` over everything beside it.
pub fn to_front(b: &mut Builder<'_>, id: NodeId) {
    let Some(parent) = b.scene.node(id).and_then(|n| n.parent) else {
        return;
    };
    if let Some(n) = b.scene.node_mut(parent) {
        n.children.retain(|child| *child != id);
        n.children.push(id);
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
    let stepped_semitones = matches!(parameter.unit, Unit::Semitones) && parameter.step_count().is_some();
    if matches!(parameter.unit, Unit::Number { decimals: 0 }) || stepped_semitones {
        place = place.format(frame::feed::proto::ValueFormat {
            decimals: Some(0),
            ..Default::default()
        });
    }
    let root = frame::surface::kit::place(b, parent, "knob.plugin_ring", &place).unwrap_or_else(|e| panic!("{e}"));
    if from_zero(parameter) {
        b.controls.get_mut(&root).expect("a knob is a control").arc_from = Some(0.0);
    }
    let (w, _) = size_of(b, root);
    move_to(b, root, cx - w / 2.0, cy - size / 2.0);
    root
}

/// Whether `parameter` is two-sided about 0 and its middle doesn't say so:
/// it goes further one way (-48 to 6 dB), or starts elsewhere (an interval,
/// an octave up). The arc of one that starts in its middle is drawn from
/// there anyway.
fn from_zero(parameter: &Parameter) -> bool {
    let (min, max) = (parameter.min, parameter.max);
    let even = min + max == 0.0;
    min < 0.0 && max > 0.0 && (even || parameter.default == 0.0) && !(even && parameter.default == 0.0)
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

/// A file picker at `(x, y, w, h)`: its label, the chosen file's name (the
/// text param `<key>/name`) and a button invoking action `key`, which the
/// panel answers with the files on offer.
pub fn file_picker(b: &mut Builder<'_>, parent: NodeId, key: &str, label: &str, (x, y, w, h): (f64, f64, f64, f64)) -> NodeId {
    let mut root = draw::frame(label, x, y, w, h);
    root.fills = vec![draw::solid(WELL)];
    root.corner_radii = CornerRadii::uniform(4.0);
    let root = b.add(parent, draw::stroked(root, LINE, 1.0));
    let legend = b.add(
        root,
        draw::text("legend", &label.to_uppercase(), 10.0, 5.0, 160.0, 8.0, FAINT, TextAlign::Left),
    );
    let name = b.add(
        root,
        draw::text("name", "None", 10.0, h - 22.0, w - 120.0, 12.0, TEXT, TextAlign::Left),
    );
    let shown = Control::new(ControlKind::Readout)
        .bound(Binding::param(format!("{key}/name")))
        .slot(SlotRole::Value, name.0);
    b.controls.insert(root, shown);
    let _ = legend;
    let mut chip = draw::frame("Choose", w - 104.0, (h - 26.0) / 2.0, 94.0, 26.0);
    chip.fills = vec![draw::solid(SECTION)];
    chip.corner_radii = CornerRadii::uniform(4.0);
    let chip = b.add(root, draw::stroked(chip, ACCENT, 1.0));
    b.add(chip, draw::text("text", "Choose…", 0.0, 6.5, 94.0, 9.5, TEXT, TextAlign::Center));
    let press = Control::new(ControlKind::Button { mode: ButtonMode::Trigger }).bound(Binding::action(key.to_string()));
    b.controls.insert(chip, press);
    root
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

/// The note values a synced time picks from, by index
/// (`dsp_core::time::MusicalTime::ALL`: each value straight, dotted and
/// triplet, from the whole note).
pub const NOTES: [&str; 21] = [
    "1/1", "1/1.", "1/1T", "1/2", "1/2.", "1/2T", "1/4", "1/4.", "1/4T", "1/8", "1/8.", "1/8T", "1/16", "1/16.", "1/16T", "1/32", "1/32.",
    "1/32T", "1/64", "1/64.", "1/64T",
];

/// The host's tempo as a view reads it (`effect_face::TEMPO`).
pub const TEMPO: &str = "@bpm";

/// The contract's parameter `id`, as it is.
pub fn contract(sheet: &Sheet, id: &str) -> Parameter {
    sheet
        .parameters
        .iter()
        .find(|p| matches!(&p.id, ParameterId::Name(name) if name == id))
        .unwrap_or_else(|| panic!("no parameter {id}"))
        .clone()
}

/// `@table` from a choice's positions to the same numbers, `0…count-1`.
pub fn table(count: usize) -> String {
    let values: Vec<String> = (0..count).map(|v| v.to_string()).collect();
    format!("@table{{values ({})}}", values.join(" "))
}
