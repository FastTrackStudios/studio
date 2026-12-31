//! The tool bar laid out (#840): the tools, the grid, the panels and what
//! it says, in as many rows as the panel open needs; one bar for a wide
//! window and a phone. What doesn't fit across becomes one button that
//! opens its choices in the row under it.

use item::ItemId;
use midi_editor::panel::DialSpec;
use midi_editor::{Asks, Dial, MidiLane, MidiTool, MidiView, Panel, RowText, ShownLane};
use note_map::Shape;

use super::beside::Opened;
use super::grid;
use super::lanes::offer_name;
use super::layout::BAR_H;
use super::rows::Names;
use super::staff::{self, Agrees};

/// What a press on the bar does.
#[derive(Debug, Clone, PartialEq)]
pub enum Button {
    Grid(i64),
    Snap,
    /// Edits heard, or not.
    Hear,
    /// The items open here heard alone, or with the song.
    Solo,
    /// Step input, and what there's no key on a MIDI keyboard for.
    Step,
    Rest,
    Tie,
    StepBack,
    /// The staff over the roll, or not.
    Staff,
    /// The selected notes in this voice, on this staff, written this long,
    /// marked or not.
    Voice(u8),
    OnStaff(Option<u8>),
    Written(Option<i64>),
    Mark(midi_item::Mark),
    /// Notes recorded to the grid back where they were played.
    AsPlayed,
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
    /// One of the chosen row's names, typed.
    Text(RowText),
    /// The chosen row's colour; none: the pitch's.
    Colour(Option<[u8; 3]>),
    /// The chosen row's notes drawn as marks, or as bars.
    Hit,
    /// A note drawn on the chosen row starts as the selected one is, or as
    /// any.
    Starts,
    /// The chosen row out of the map.
    RemoveRow,
    /// This note map taken.
    Map(String),
    /// No note map.
    NoMap,
    /// An open item: its name, and its eye and its lock in it.
    Item(ItemId),
    /// The item edited in the arrangement, in the full editor instead.
    Full(ItemId),
    /// Done editing in the arrangement.
    Leave,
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
    /// Whether any note says it was played off the grid it was recorded to.
    pub played: bool,
    /// How the notes selected are written.
    pub written: Option<&'a Agrees>,
    pub refused: Option<&'a str>,
    /// How many notes the filter finds.
    pub found: Option<usize>,
    /// The lanes shown, and those there are to show.
    pub lanes: &'a [ShownLane],
    pub offers: &'a [MidiLane],
    /// What the rows are called.
    pub names: Option<&'a Names>,
    /// The items open, and which is in front.
    pub open: &'a [Opened],
    pub front: Option<ItemId>,
}

/// The colours a row is offered, beside its pitch's.
pub const COLOURS: [[u8; 3]; 8] = [
    [0xE0, 0x6C, 0x5B],
    [0xE0, 0x9F, 0x4F],
    [0xD8, 0xC4, 0x5A],
    [0x7F, 0xB8, 0x6A],
    [0x4F, 0xB3, 0xBF],
    [0x5F, 0x8F, 0xDA],
    [0x9A, 0x7F, 0xD6],
    [0xCF, 0x74, 0xB0],
];

/// The room an open item's colour, eye and lock take beside its name.
const ITEM_PARTS: f64 = 40.0;

const HEAR: &str = "Hear";
const SOLO: &str = "Solo";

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
    let panels = across(Panel::EDITS.into_iter().map(Panel::name).chain([HEAR, SOLO]));
    // Room for snap, the lanes, the button of what's folded and a count.
    let left = width - 2.0 * EDGE - 370.0;
    let (wide_tools, wide_grids, wide_panels) = (tools <= left, tools + grids <= left, tools + grids + panels <= left);
    let tool = view.tool_now();
    let grid_name = grid::name(view.grid);
    if wide_tools {
        choices(&mut rows, view, Panel::Tools);
    } else {
        let label = format!("{}…", tool.name());
        rows.button(Button::Open(Panel::Tools), &label, view.panel == Some(Panel::Tools));
    }
    rows.gap(6.0);
    if wide_grids {
        choices(&mut rows, view, Panel::Grids);
    } else {
        let label = format!("{grid_name}…");
        rows.button(Button::Open(Panel::Grids), &label, view.panel == Some(Panel::Grids));
    }
    rows.button(Button::Snap, "Snap", view.snap);
    rows.button(Button::Step, "Step", view.step);
    if view.step {
        rows.button(Button::Rest, "Rest", false);
        rows.button(Button::Tie, "Tie", false);
        rows.button(Button::StepBack, "Back", false);
    }
    rows.button(Button::Staff, "Staff", view.staff);
    if view.staff {
        rows.button(Button::Open(Panel::Marks), "Marks", view.panel == Some(Panel::Marks));
    }
    rows.button(Button::Open(Panel::Lanes), "Lanes", view.panel == Some(Panel::Lanes));
    let naming = matches!(view.panel, Some(Panel::Rows | Panel::Maps));
    rows.button(Button::Open(Panel::Rows), "Rows", naming);
    if says.open.len() > 1 {
        rows.button(Button::Open(Panel::Items), "Items", view.panel == Some(Panel::Items));
    }
    rows.gap(6.0);
    if wide_panels {
        choices(&mut rows, view, Panel::Edits);
    } else {
        let open = view
            .panel
            .is_some_and(|panel| panel == Panel::Edits || Panel::EDITS.contains(&panel));
        rows.button(Button::Open(Panel::Edits), "Edit…", open);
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

/// What's over the roll of `item` in the arrangement, `width` pixels wide:
/// the full editor and leaving it, at the right, as far as there's room.
#[must_use]
pub fn inline(item: ItemId, width: f64, refused: Option<&str>) -> Bar {
    let mut rows = Rows {
        width: f64::INFINITY,
        at: (0.0, 0.0),
        buttons: Vec::new(),
    };
    if let Some(why) = refused {
        rows.button(Button::Readout, &format!("Refused: {why}"), false);
    }
    rows.button(Button::Full(item), "Editor", false);
    rows.button(Button::Leave, "×", false);
    let left = width - rows.at.0;
    let mut buttons = rows.buttons;
    for placed in &mut buttons {
        placed.x += left;
    }
    // Half the roll at most.
    buttons.retain(|placed| placed.x >= width / 2.0);
    Bar { buttons, height: 0.0 }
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
            rows.button(Button::Open(Panel::Items), Panel::Items.name(), view.panel == Some(Panel::Items));
            rows.button(Button::Hear, HEAR, view.hears);
            rows.button(Button::Solo, SOLO, view.solo);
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
    if panel == Panel::Maps {
        maps(rows, says);
    }
    if panel == Panel::Marks {
        marks(rows, says);
    }
    if panel == Panel::Items {
        for open in says.open {
            let width = (open.name.chars().count().min(18) as f64 * 6.2 + 14.0 + ITEM_PARTS).max(76.0);
            let front = says.front == Some(open.item.id);
            rows.put(Button::Item(open.item.id), open.name.clone(), width, (front, true));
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
        // What's between items is nothing with one open.
        if matches!(spec.dial, Dial::ItemsEdit | Dial::ItemsPress) && says.open.len() < 2 {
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
        if says.played {
            rows.button(Button::AsPlayed, "As played", false);
        }
    }
    if panel == Panel::Rows {
        named(rows, view, says);
    }
    if !matches!(
        panel,
        Panel::Scale | Panel::Lanes | Panel::Rows | Panel::Maps | Panel::Items | Panel::Marks
    ) {
        let label = match (asks, says.found) {
            (Asks::Select(_), Some(found)) => format!("Select {found}"),
            (Asks::Edit(_), Some(found)) => format!("Apply to {found}"),
            _ => "Apply".to_owned(),
        };
        let width = width_of(&label);
        rows.put(Button::Apply, label, width, (false, *asks != Asks::Nothing));
    }
    if matches!(panel, Panel::Rows | Panel::Maps | Panel::Items | Panel::Marks) {
        return;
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

/// How the selected notes are written: nothing here changes what's played.
fn marks(rows: &mut Rows, says: &Says<'_>) {
    let Some(now) = says.written.filter(|now| now.any) else {
        rows.say("Select notes to mark them".to_owned());
        return;
    };
    for voice in midi_item::VOICES {
        rows.button(Button::Voice(voice), &format!("Voice {voice}"), now.voice == Some(voice));
    }
    if now.grand {
        rows.gap(6.0);
        for (name, staff) in [("Either staff", None), ("Upper", Some(1)), ("Lower", Some(2))] {
            rows.button(Button::OnStaff(staff), name, now.staff == Some(staff));
        }
    }
    rows.gap(6.0);
    rows.button(Button::Written(None), "Length as played", now.length == Some(None));
    for (name, ticks) in staff::LENGTHS {
        rows.button(Button::Written(Some(ticks)), name, now.length == Some(Some(ticks)));
    }
    rows.gap(6.0);
    let articulations = midi_item::Articulation::ALL.map(midi_item::Mark::Articulation);
    for (mark, word) in articulations
        .into_iter()
        .zip(midi_item::Articulation::ALL.map(midi_item::Articulation::word))
    {
        rows.button(Button::Mark(mark), word, now.marks.contains(&mark));
    }
    rows.gap(6.0);
    for dynamic in midi_item::Dynamic::ALL {
        let mark = midi_item::Mark::Dynamic(dynamic);
        rows.button(Button::Mark(mark), dynamic.word(), now.marks.contains(&mark));
    }
}

/// The note maps there are to take, and letting go of the one there is.
fn maps(rows: &mut Rows, says: &Says<'_>) {
    let Some(names) = says.names else { return };
    let now = names.map.as_ref().map(|map| map.name.as_str());
    for map in names.library.iter() {
        rows.button(Button::Map(map.name.clone()), &map.name, now == Some(map.name.as_str()));
    }
    if names.owner.is_some() {
        rows.button(Button::NoMap, "No names", false);
    }
}

/// Which names there are, and the chosen row's: its words, its colour, how
/// its notes are drawn and what one starts as.
fn named(rows: &mut Rows, view: &MidiView, says: &Says<'_>) {
    let Some(names) = says.names else { return };
    let map = names.map.as_ref().map_or("none", |map| map.name.as_str());
    rows.button(Button::Open(Panel::Maps), &format!("Names: {map}…"), false);
    let Some(key) = view.named.chosen else {
        rows.say("Press a row to name it".to_owned());
        return;
    };
    let row = names.row(key);
    for text in RowText::ALL {
        let now = text.of(&row);
        let now = if now.is_empty() { "–" } else { now };
        rows.button(
            Button::Text(text),
            &format!("{}: {now}", text.name()),
            view.named.typing == Some(text),
        );
    }
    for colour in std::iter::once(None).chain(COLOURS.into_iter().map(Some)) {
        rows.put(Button::Colour(colour), String::new(), 20.0, (row.colour == colour, true));
    }
    rows.button(Button::Hit, "Mark", row.shape == Shape::Hit);
    let set = row.length.is_some() || row.velocity.is_some();
    let starts = if says.selected > 0 { "Starts as the note" } else { "Starts as any" };
    let width = width_of(starts);
    rows.put(Button::Starts, starts.to_owned(), width, (set, set || says.selected > 0));
    if names.map.as_ref().is_some_and(|map| map.row(key).is_some()) {
        rows.button(Button::RemoveRow, "Remove", false);
    }
}
