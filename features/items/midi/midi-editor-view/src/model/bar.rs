//! The tool bar laid out (#840): the tools, the grid, the panels and what
//! it says, in as many rows as the panel open needs; one bar for a wide
//! window and a phone. What doesn't fit across becomes one button that
//! opens its choices in the row under it.

use midi_editor::panel::DialSpec;
use midi_editor::{Asks, Dial, MidiLane, MidiTool, MidiView, Panel, ShownLane};

use super::grid;
use super::lanes::offer_name;
use super::layout::BAR_H;

/// What a press on the bar does.
#[derive(Debug, Clone, PartialEq)]
pub enum Button {
    Grid(i64),
    Snap,
    /// A lane shown, or put away.
    Lane(MidiLane),
    Tool(MidiTool),
    /// A panel opened, or put away when it's the one open.
    Open(Panel),
    Dial(Dial),
    /// The panel's edit made, or its notes selected.
    Apply,
    /// The selected notes' feel taken for quantise's groove, or let go of.
    Groove,
    /// The panel's dials kept.
    Keep,
    Recall(String),
    Forget(String),
    /// Says something; pressed, does nothing.
    Readout,
}

/// A button where it's drawn, in the editor's pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub button: Button,
    /// What it says; a dial's name.
    pub label: String,
    /// A dial's value.
    pub value: Option<String>,
    /// How far along its range a dial is, 0 to 1.
    pub fill: f64,
    pub on: bool,
    pub enabled: bool,
    pub x: f64,
    pub y: f64,
    pub w: f64,
}

impl Placed {
    /// Whether `(x, y)` is on it: the whole of its row's height.
    #[must_use]
    pub fn holds(&self, (x, y): (f64, f64)) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + BAR_H).contains(&y)
    }
}

/// The bar: its buttons, and how tall it is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Bar {
    pub buttons: Vec<Placed>,
    pub height: f64,
}

/// What the bar says beside its buttons.
#[derive(Debug, Clone, Default)]
pub struct Says<'a> {
    pub key: &'a str,
    pub notes: usize,
    pub selected: usize,
    pub refused: Option<&'a str>,
    /// How many notes the filter finds.
    pub found: Option<usize>,
    /// The lanes shown, and those there are to show.
    pub lanes: &'a [ShownLane],
    pub offers: &'a [MidiLane],
}

const EDGE: f64 = 8.0;
const GAP: f64 = 4.0;

fn width_of(label: &str) -> f64 {
    label.chars().count() as f64 * 6.2 + 14.0
}

/// A dial's width: its name over its value, room for the longest word.
fn dial_width(spec: &DialSpec) -> f64 {
    let word = spec.words.iter().map(|word| word.chars().count()).max().unwrap_or(4);
    (word.max(spec.label.chars().count()) as f64 * 5.6 + 12.0).max(58.0)
}

struct Rows {
    width: f64,
    at: (f64, f64),
    buttons: Vec<Placed>,
}

impl Rows {
    fn gap(&mut self, more: f64) {
        self.at.0 += more;
    }

    fn put(&mut self, button: Button, label: String, w: f64, (on, enabled): (bool, bool)) -> &mut Placed {
        let w = w.min(self.width - 2.0 * EDGE).max(1.0);
        if self.at.0 > EDGE && self.at.0 + w > self.width - EDGE {
            self.at = (EDGE, self.at.1 + BAR_H);
        }
        let (x, y) = self.at;
        self.at.0 += w + GAP;
        self.buttons.push(Placed {
            button,
            label,
            value: None,
            fill: 0.0,
            on,
            enabled,
            x,
            y,
            w,
        });
        self.buttons.last_mut().expect("just put there")
    }

    fn button(&mut self, button: Button, label: &str, on: bool) {
        self.put(button, label.to_owned(), width_of(label), (on, true));
    }

    /// A readout, only where the row has room.
    fn say(&mut self, says: String) {
        let w = width_of(&says);
        if self.at.0 + w <= self.width - EDGE {
            self.put(Button::Readout, says, w, (false, true));
        }
    }

    fn row(&mut self) {
        self.at = (EDGE, self.at.1 + BAR_H);
    }
}

fn across(labels: impl Iterator<Item = &'static str>) -> f64 {
    labels.map(|label| width_of(label) + GAP).sum()
}

/// The bar in an editor `width` pixels wide.
#[must_use]
pub fn lay(view: &MidiView, asks: &Asks, says: &Says<'_>, width: f64) -> Bar {
    let mut rows = Rows {
        width,
        at: (EDGE, 0.0),
        buttons: Vec::new(),
    };
    let (tools, grids) = (
        across(MidiTool::ALL.into_iter().map(MidiTool::name)),
        across(grid::DIVISIONS.into_iter().map(|(name, _)| name)),
    );
    let panels = across(Panel::EDITS.into_iter().map(Panel::name));
    // Room for snap, the lanes, the button of what's folded and a count.
    let left = width - 2.0 * EDGE - 270.0;
    let (wide_tools, wide_grids, wide_panels) = (tools <= left, tools + grids <= left, tools + grids + panels <= left);
    let tool = view.tool_now();
    let grid_name = grid::name(view.grid);
    if wide_tools {
        choices(&mut rows, view, Panel::Tools);
    } else {
        let label = format!("{} ▾", tool.name());
        rows.button(Button::Open(Panel::Tools), &label, view.panel == Some(Panel::Tools));
    }
    rows.gap(6.0);
    if wide_grids {
        choices(&mut rows, view, Panel::Grids);
    } else {
        let label = format!("{grid_name} ▾");
        rows.button(Button::Open(Panel::Grids), &label, view.panel == Some(Panel::Grids));
    }
    rows.button(Button::Snap, "Snap", view.snap);
    rows.button(Button::Open(Panel::Lanes), "Lanes", view.panel == Some(Panel::Lanes));
    rows.gap(6.0);
    if wide_panels {
        choices(&mut rows, view, Panel::Edits);
    } else {
        let open = view
            .panel
            .is_some_and(|panel| panel == Panel::Edits || Panel::EDITS.contains(&panel));
        rows.button(Button::Open(Panel::Edits), "Edit ▾", open);
    }
    rows.gap(6.0);
    if let Some(why) = says.refused {
        let label = format!("Refused: {why}");
        rows.button(Button::Readout, &label, false);
    }
    rows.say(format!("{} notes, {} selected", says.notes, says.selected));
    rows.say(format!("Key: {}", says.key));
    if let Some(panel) = view.panel {
        rows.row();
        match panel {
            Panel::Tools | Panel::Grids | Panel::Edits => choices(&mut rows, view, panel),
            _ => dials(&mut rows, view, asks, says, panel),
        }
    }
    Bar {
        height: rows.at.1 + BAR_H,
        buttons: rows.buttons,
    }
}

/// The tools, the divisions or the panels, a button each.
fn choices(rows: &mut Rows, view: &MidiView, of: Panel) {
    match of {
        Panel::Tools => {
            for tool in MidiTool::ALL {
                rows.button(Button::Tool(tool), tool.name(), view.tool_now() == tool);
            }
        }
        Panel::Grids => {
            for (name, ticks) in grid::DIVISIONS {
                rows.button(Button::Grid(ticks), name, view.grid == ticks);
            }
        }
        _ => {
            for panel in Panel::EDITS {
                rows.button(Button::Open(panel), panel.name(), view.panel == Some(panel));
            }
        }
    }
}

/// A panel's row: its name (pressed, it goes), its dials, what it does,
/// and what's been kept of it.
fn dials(rows: &mut Rows, view: &MidiView, asks: &Asks, says: &Says<'_>, panel: Panel) {
    rows.button(Button::Open(panel), &format!("{} ×", panel.name()), true);
    if panel == Panel::Lanes {
        for lane in says.offers {
            let on = says.lanes.iter().any(|shown| shown.lane == *lane);
            rows.button(Button::Lane(*lane), &offer_name(*lane), on);
        }
    }
    for spec in panel.dials() {
        // The feel is a groove's, the swing the grid's.
        let idle = matches!(
            (spec.dial, &view.groove),
            (Dial::QuantizeFeel, None) | (Dial::QuantizeSwing | Dial::QuantizeWhat, Some(_))
        );
        if idle {
            continue;
        }
        let value = view.dial(spec.dial);
        let placed = rows.put(
            Button::Dial(spec.dial),
            spec.label.to_owned(),
            dial_width(spec),
            (value != spec.start, true),
        );
        placed.value = Some(spec.says(value));
        placed.fill = (value - spec.low) / (spec.high - spec.low).max(1.0);
    }
    if panel == Panel::Quantize {
        let label = if view.groove.is_some() { "Groove ×" } else { "Take groove" };
        let enabled = view.groove.is_some() || says.selected > 0;
        rows.put(Button::Groove, label.to_owned(), width_of(label), (view.groove.is_some(), enabled));
    }
    if !matches!(panel, Panel::Scale | Panel::Lanes) {
        let label = match (asks, says.found) {
            (Asks::Select(_), Some(found)) => format!("Select {found}"),
            (Asks::Edit(_), Some(found)) => format!("Apply to {found}"),
            _ => "Apply".to_owned(),
        };
        let width = width_of(&label);
        rows.put(Button::Apply, label, width, (false, *asks != Asks::Nothing));
    }
    let set = view.set_dials(panel);
    let kept = || view.presets.iter().filter(move |kept| kept.panel == panel);
    let same = kept().find(|kept| kept.dials == set).map(|kept| kept.name.clone());
    if !set.is_empty() && same.is_none() {
        rows.button(Button::Keep, "Keep", false);
    }
    for kept in kept() {
        rows.button(Button::Recall(kept.name.clone()), &kept.name, Some(&kept.name) == same.as_ref());
    }
    if let Some(name) = same {
        rows.button(Button::Forget(name), "Forget", false);
    }
}
