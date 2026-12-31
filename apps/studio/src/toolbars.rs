//! The window's toolbars, as REAPER's: a toolbar is a list of items, and
//! each slot of the window shows one (the owner, 2026-12-15). The slots:
//!
//!   Top    the row under the title bar, across the arrangement (its zoom
//!          is the arrangement's own, at the row's right)
//!   Track  over the track panel, the ruler's height: the workspace's mode
//!          (Organize, Record, Edit, Mix…), and what acts on tracks and the
//!          ruler's global tracks
//!   Tcp    in the track panel under the last track, scrolled with the
//!          tracks (REAPER's TCP toolbar): a new track where tracks go
//!   Left   a rail down the left of the track panel, shown only in the
//!          modes that want it: the track templates in Organize and Record
//!
//! Which toolbar a slot shows is data, per mode: [`DEFAULT_SET`] says what
//! every mode shows, [`MODE_SETS`] what a mode shows instead (or that it
//! shows nothing there), and [`shown`] reads them. The toolbars themselves
//! are [`named`]. Keeping your own, and items that run any named action,
//! come with commands as items (as a key binding names one).

use base64::Engine as _;
use dioxus::prelude::*;
use key_bindings::{Command, NewTracks};
use workspace::WindowMode;

use crate::screen::Screen;

/// A place in the window a toolbar is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Top,
    Track,
    Tcp,
    Left,
}

/// What a toolbar holds, in order (left to right, or top to bottom down the
/// left rail).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Widget(Widget),
    /// A thin line between groups.
    Separator,
    /// Room that grows: what follows sits at the far end.
    Spacer,
}

/// A control with its own behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Widget {
    /// A new track under the selected one (`command.insert_track`).
    AddTrack,
    /// A marker where the edit cursor is (`command.insert_marker`).
    InsertMarker,
    /// The ruler's global tracks open or condensed (Logic's).
    GlobalTracks,
    /// A new track at the end, as a large + under the last one (the TCP
    /// toolbar's): plain to see where tracks go.
    NewTrackBelow,
    /// Every track's automation shown or hidden (its envelope lanes and its
    /// button for them; hidden by default).
    Automation,
    /// The workspace's mode, and a list to change it (`workspace.set_mode`).
    Mode,
    /// The pre-roll on or off (with its count-in) and its length in
    /// measures: what the title bar's count-in button was.
    PreRoll,
    /// The post-roll on or off and its length in measures: a punch stops
    /// that long past its end.
    PostRoll,
    /// How MIDI is recorded, as a menu: into a new take or what's there,
    /// the grid it's recorded to, and capturing what was just played.
    MidiRecording,
    /// A kind of instrument's tracks added at the selection, by its icon
    /// (`command.create_new_tracks`).
    NewTracks(NewTracks),
}

/// A toolbar: its name and its items.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toolbar {
    pub name: &'static str,
    pub items: Vec<Item>,
}

/// Every toolbar, by name.
pub const TOOLBARS: [&str; 5] = ["Arrange", "Record", "Tracks", "Track panel", "Track templates"];

/// The toolbar called `name`, if there is one.
#[must_use]
pub fn named(name: &str) -> Option<Toolbar> {
    let items = match name {
        // Automation shown or hidden; the arrangement's zoom at its right.
        "Arrange" => vec![Item::Widget(Widget::Automation)],
        // Recording's: the pre-roll and the post-roll beside the automation,
        // and how MIDI is recorded.
        "Record" => vec![
            Item::Widget(Widget::Automation),
            Item::Separator,
            Item::Widget(Widget::PreRoll),
            Item::Widget(Widget::PostRoll),
            Item::Separator,
            Item::Widget(Widget::MidiRecording),
        ],
        "Tracks" => vec![
            Item::Widget(Widget::Mode),
            Item::Separator,
            Item::Widget(Widget::AddTrack),
            Item::Widget(Widget::InsertMarker),
            Item::Spacer,
            Item::Widget(Widget::GlobalTracks),
        ],
        "Track panel" => vec![Item::Widget(Widget::NewTrackBelow)],
        // The REAPER configuration's empty-TCP-area toolbar, in its order
        // and groups: drums, bass, guitars, keys, vocals, orchestra, effects.
        "Track templates" => {
            let kit = |tracks| Item::Widget(Widget::NewTracks(tracks));
            vec![
                kit(NewTracks::DrumKit),
                kit(NewTracks::ElectronicDrums),
                kit(NewTracks::Percussion),
                Item::Separator,
                kit(NewTracks::BassGuitar),
                kit(NewTracks::SynthBass),
                Item::Separator,
                kit(NewTracks::ElectricGuitar),
                kit(NewTracks::AcousticGuitar),
                Item::Separator,
                kit(NewTracks::Keys),
                kit(NewTracks::Synth),
                Item::Separator,
                kit(NewTracks::LeadVocals),
                kit(NewTracks::BackgroundVocals),
                Item::Separator,
                kit(NewTracks::OrchestralWoodwinds),
                kit(NewTracks::OrchestralBrass),
                kit(NewTracks::OrchestralStrings),
                kit(NewTracks::OrchestralPercussion),
                Item::Separator,
                kit(NewTracks::Sfx),
            ]
        }
        _ => return None,
    };
    let name = TOOLBARS.into_iter().find(|known| *known == name)?;
    Some(Toolbar { name, items })
}

/// What every mode shows in each slot, unless its set says otherwise.
pub const DEFAULT_SET: [(Slot, &str); 3] = [(Slot::Top, "Arrange"), (Slot::Track, "Tracks"), (Slot::Tcp, "Track panel")];

/// A mode's own toolbars: each slot it names shows that toolbar (or, with
/// none, nothing) in place of the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModeSet {
    pub mode: WindowMode,
    pub shows: &'static [(Slot, Option<&'static str>)],
}

/// The modes that show other toolbars than the default (the owner,
/// 2026-12-16): organising and recording put the track templates down the
/// left, and recording its pre- and post-roll across the top.
pub const MODE_SETS: [ModeSet; 2] = [
    ModeSet {
        mode: WindowMode::Organize,
        shows: &[(Slot::Left, Some("Track templates"))],
    },
    ModeSet {
        mode: WindowMode::Record,
        shows: &[(Slot::Top, Some("Record")), (Slot::Left, Some("Track templates"))],
    },
];

/// The name of the toolbar `slot` shows in `mode`, if it shows one.
#[must_use]
pub fn shown(slot: Slot, mode: WindowMode) -> Option<&'static str> {
    let own = MODE_SETS
        .iter()
        .find(|set| set.mode == mode)
        .and_then(|set| set.shows.iter().find(|(each, _)| *each == slot));
    match own {
        Some((_, name)) => *name,
        None => DEFAULT_SET.iter().find(|(each, _)| *each == slot).map(|(_, name)| *name),
    }
}

/// The toolbar `slot` shows in `mode`, if it shows one.
#[must_use]
pub fn toolbar(slot: Slot, mode: WindowMode) -> Option<Toolbar> {
    shown(slot, mode).and_then(named)
}

/// What a person calls a mode.
#[must_use]
pub fn mode_label(mode: WindowMode) -> &'static str {
    match mode {
        WindowMode::Organize => "Organize",
        WindowMode::Write => "Write",
        WindowMode::Produce => "Produce",
        WindowMode::Record => "Record",
        WindowMode::Edit => "Edit",
        WindowMode::Mix => "Mix",
        WindowMode::Master => "Master",
        WindowMode::Live => "Live",
        WindowMode::Video => "Video",
        WindowMode::Scoring => "Scoring",
    }
}

/// A mode's colour: its dot beside its name.
#[must_use]
pub fn mode_colour(mode: WindowMode) -> &'static str {
    match mode {
        WindowMode::Organize => "#38bdf8",
        WindowMode::Write => "#a78bfa",
        WindowMode::Produce => "#f472b6",
        WindowMode::Record => "#ef4444",
        WindowMode::Edit => "#f59e0b",
        WindowMode::Mix => "#22c55e",
        WindowMode::Master => "#eab308",
        WindowMode::Live => "#fb7185",
        WindowMode::Video => "#60a5fa",
        WindowMode::Scoring => "#2dd4bf",
    }
}

/// The lengths a pre- or post-roll steps through, measures.
pub const LENGTHS: [f64; 8] = [0.25, 0.5, 1.0, 2.0, 3.0, 4.0, 8.0, 16.0];

/// The length a step from `measures` goes to: the next of [`LENGTHS`] up
/// (or down), staying at the ends.
#[must_use]
pub fn step_length(measures: f64, up: bool) -> f64 {
    if up {
        LENGTHS
            .into_iter()
            .find(|each| *each > measures + 1e-9)
            .unwrap_or(LENGTHS[LENGTHS.len() - 1])
    } else {
        LENGTHS.into_iter().rev().find(|each| *each < measures - 1e-9).unwrap_or(LENGTHS[0])
    }
}

/// A length as the toolbar says it: `1 bar`, `2 bars`, `½ bar`.
#[must_use]
pub fn length_text(measures: f64) -> String {
    match measures {
        m if (m - 0.25).abs() < 1e-9 => "¼ bar".to_owned(),
        m if (m - 0.5).abs() < 1e-9 => "½ bar".to_owned(),
        m if (m - 1.0).abs() < 1e-9 => "1 bar".to_owned(),
        m => format!("{m} bars"),
    }
}

/// The toolbar's palette (the arrangement's bars).
const FACE: &str = "#26282d";
const RIM: &str = "#2a2c31";
const INK: &str = "#e8e9ec";
const DIM: &str = "#8b9099";
const LIT: &str = "#3b82f6";
/// The pre-roll's lit colour: the count-in's, as it was on the title bar.
const COUNT_IN: &str = "#8b5cf6";
/// The post-roll's.
const POST: &str = "#0e7fb5";
const HOVER: &str = "#31343a";

/// The toolbar `slot` shows in the window's mode, drawn: its items in a
/// row, in the slot's own box.
#[component]
pub fn ToolbarHere(slot: Slot) -> Element {
    let screen: Screen = use_context();
    let mode = (screen.mode)();
    let items = toolbar(slot, mode).map(|toolbar| toolbar.items).unwrap_or_default();
    rsx! {
        for (n, item) in items.into_iter().enumerate() {
            {
                match item {
                    Item::Spacer => rsx! { div { key: "{n}", style: "flex:1 1 0; min-width:0;" } },
                    Item::Separator => rsx! { div { key: "{n}", style: "flex:none; width:1px; height:16px; margin:0 4px; background:{RIM};" } },
                    Item::Widget(widget) => rsx! { WidgetHere { key: "{n}", widget, screen: crate::screen::ScreenHandle(screen.clone()) } },
                }
            }
        }
    }
}

/// The phone has no title bar. Its sliding track panel carries the same
/// tempo control, and the play rate's, when the global tracks are open.
#[component]
pub(crate) fn PhoneRuler() -> Element {
    let screen: Screen = use_context();
    let open = (screen.ruler_open)();
    let handle = crate::screen::ScreenHandle(screen);
    rsx! {
        div { style: "display:flex; flex-direction:column; align-items:center; width:100%; min-width:0; overflow:hidden; gap:6px;",
            WidgetHere { widget: Widget::GlobalTracks, screen: handle.clone() }
            if open {
                crate::title_bar::TempoAndMeter { screen: handle.clone() }
                crate::title_bar::PlayRate { screen: handle }
            }
        }
    }
}

/// The left rail, down the left of the track panel: the toolbar the
/// window's mode shows there, or nothing at all (no rail) in a mode that
/// shows none.
#[component]
pub fn LeftToolbar() -> Element {
    let screen: Screen = use_context();
    let mode = (screen.mode)();
    let Some(toolbar) = toolbar(Slot::Left, mode) else {
        return rsx! {};
    };
    rsx! {
        div {
            "data-left-toolbar": "{toolbar.name}",
            style: "flex:none; width:38px; height:100%; box-sizing:border-box; display:flex; flex-direction:column; align-items:center; gap:3px; \
                    padding:6px 0; overflow-y:auto; overflow-x:hidden; background:#222327; border-right:1px solid #0d0e10;",
            for (n, item) in toolbar.items.into_iter().enumerate() {
                {
                    match item {
                        Item::Spacer => rsx! { div { key: "{n}", style: "flex:1 1 0; min-height:0;" } },
                        Item::Separator => rsx! { div { key: "{n}", style: "flex:none; width:18px; height:1px; margin:3px 0; background:{RIM};" } },
                        Item::Widget(widget) => rsx! { WidgetHere { key: "{n}", widget, screen: crate::screen::ScreenHandle(screen.clone()) } },
                    }
                }
            }
        }
    }
}

/// The picture of a kind of instrument's button: the REAPER configuration's
/// toolbar icon (`Data/toolbar_icons/200/fts_trk_*.png`, its first state).
fn kit_icon(tracks: NewTracks) -> &'static [u8] {
    match tracks {
        NewTracks::DrumKit => include_bytes!("../assets/track-templates/fts_trk_drums.png"),
        NewTracks::ElectronicDrums => include_bytes!("../assets/track-templates/fts_trk_edrums.png"),
        NewTracks::Percussion => include_bytes!("../assets/track-templates/fts_trk_perc.png"),
        NewTracks::BassGuitar => include_bytes!("../assets/track-templates/fts_trk_bass.png"),
        NewTracks::SynthBass => include_bytes!("../assets/track-templates/fts_trk_synthbass.png"),
        NewTracks::ElectricGuitar => include_bytes!("../assets/track-templates/fts_trk_eguitar.png"),
        NewTracks::AcousticGuitar => include_bytes!("../assets/track-templates/fts_trk_aguitar.png"),
        NewTracks::Keys => include_bytes!("../assets/track-templates/fts_trk_keys.png"),
        NewTracks::Synth => include_bytes!("../assets/track-templates/fts_trk_synth.png"),
        NewTracks::LeadVocals => include_bytes!("../assets/track-templates/fts_trk_vox.png"),
        NewTracks::BackgroundVocals => include_bytes!("../assets/track-templates/fts_trk_bgv.png"),
        NewTracks::OrchestralWoodwinds => include_bytes!("../assets/track-templates/fts_trk_ow.png"),
        NewTracks::OrchestralBrass => include_bytes!("../assets/track-templates/fts_trk_ob.png"),
        NewTracks::OrchestralStrings => include_bytes!("../assets/track-templates/fts_trk_os.png"),
        NewTracks::OrchestralPercussion => include_bytes!("../assets/track-templates/fts_trk_op.png"),
        NewTracks::Sfx => include_bytes!("../assets/track-templates/fts_trk_sfx.png"),
    }
}

/// A kind of instrument's button on the left rail: its icon; a press adds
/// its tracks at the selection, as one step.
#[component]
fn KitButton(tracks: NewTracks, screen: crate::screen::ScreenHandle) -> Element {
    let screen = screen.0;
    let src = use_hook(move || {
        format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(kit_icon(tracks))
        )
    });
    let label = tracks.label();
    rsx! {
        document::Style { ".fts-kit:hover {{ background: {HOVER}; }}" }
        div {
            "data-new-tracks": tracks.slug(),
            class: "fts-kit",
            title: "{label}: its tracks at the selection",
            style: "flex:none; width:30px; height:30px; display:flex; align-items:center; justify-content:center; border-radius:7px; cursor:pointer;",
            onclick: move |_| screen.run_command(Command::CreateNewTracks { tracks }),
            img { src: "{src}", alt: "{label}", width: "24", height: "24", style: "width:24px; height:24px; display:block;" }
        }
    }
}

/// The workspace's mode on the track toolbar: its dot and name; pressed, the
/// modes to change to, under it.
#[component]
fn ModePicker(screen: crate::screen::ScreenHandle) -> Element {
    let screen = screen.0;
    let mode = (screen.mode)();
    let menu = components::use_menu_button("mode");
    let colour = mode_colour(mode);
    let label = mode_label(mode);
    let rows = move || {
        let row = |each: &WindowMode| components::MenuRow::Dotted {
            label: mode_label(*each).to_owned(),
            checked: *each == mode,
            colour: mode_colour(*each),
        };
        WindowMode::ALL.iter().map(row).collect()
    };
    let pick = use_callback(move |n: usize| {
        if let Some(mode) = WindowMode::ALL.get(n).copied()
            && mode != *screen.mode.peek()
        {
            screen.run_action(workspace::WorkspaceAction::SetMode { mode }.into());
        }
    });
    rsx! {
        document::Style { ".fts-mode:hover {{ background: {HOVER}; }}" }
        div { style: "position:relative; flex:none;",
            div {
                "data-mode": "{label}",
                class: "fts-mode",
                title: "Mode: which tools the toolbars show",
                style: "box-sizing:border-box; height:22px; display:flex; align-items:center; gap:5px; padding:0 7px 0 8px; border-radius:5px; border:1px solid {RIM}; background:{FACE}; \
                        cursor:pointer; font-size:12px; font-weight:500; line-height:1; color:{INK}; white-space:nowrap;",
                onmounted: move |event| menu.mounted(&event),
                onclick: move |_| menu.ask(rows(), 164.0, pick),
                div { style: "width:6px; height:6px; border-radius:3px; background:{colour};" }
                "{label}"
                svg { width: "8", height: "8", view_box: "0 0 8 8", style: "width:8px; height:8px;",
                    path { d: "M1.5 3l2.5 2.5L6.5 3", fill: "none", stroke: DIM, stroke_width: "1.3", stroke_linecap: "round", stroke_linejoin: "round" }
                }
            }
            {menu.here()}
        }
    }
}

/// Which roll a [`RollSetting`] sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Roll {
    Pre,
    Post,
}

/// The actions a press on a roll's pill sends, given how the project
/// records: off to on (the pre-roll counted in as it comes on, as the
/// title bar's count-in button did), on to off.
fn turned(roll: Roll, now: &recording::RecordingSettings) -> Vec<recording::RecordingAction> {
    use recording::RecordingAction as R;
    match roll {
        Roll::Pre if !now.pre_roll.on && !now.pre_roll.count_in => vec![R::SetPreRollOn { on: true }, R::SetCountIn { on: true }],
        Roll::Pre => vec![R::SetPreRollOn { on: !now.pre_roll.on }],
        Roll::Post => vec![R::SetPostRollOn { on: !now.post_roll.on }],
    }
}

/// The action a step of a roll's length sends: the next length up or down.
fn stepped(roll: Roll, now: &recording::RecordingSettings, up: bool) -> recording::RecordingAction {
    use recording::RecordingAction as R;
    let from = match roll {
        Roll::Pre => now.pre_roll.measures,
        Roll::Post => now.post_roll.measures,
    };
    // None set: it reads as a bar, and steps from there.
    let measures = step_length(if from > 0.0 { from } else { 1.0 }, up);
    match roll {
        Roll::Pre => R::SetPreRoll { measures },
        Roll::Post => R::SetPostRoll { measures },
    }
}

/// The pre- or post-roll on the Record toolbar: a pill that turns it on and
/// off, and its length, stepped down and up.
#[component]
fn RollSetting(roll: Roll, screen: crate::screen::ScreenHandle) -> Element {
    let screen = screen.0;
    let settings = screen.project.read().recording;
    let (on, measures, name, lit, kind) = match roll {
        Roll::Pre => (settings.pre_roll.on, settings.pre_roll.measures, "Pre-Roll", COUNT_IN, "pre-roll"),
        Roll::Post => (settings.post_roll.on, settings.post_roll.measures, "Post-Roll", POST, "post-roll"),
    };
    let length = length_text(if measures > 0.0 { measures } else { 1.0 });
    let (face, ink) = if on { (lit, "#ffffff") } else { (FACE, INK) };
    let length_ink = if on { INK } else { DIM };
    let tip = match (roll, on) {
        (Roll::Pre, true) => "Pre-roll on: playback starts this long before recording, counted in",
        (Roll::Pre, false) => "Pre-roll off: recording starts where it starts",
        (Roll::Post, true) => "Post-roll on: a punch plays on this long past its end, then stops",
        (Roll::Post, false) => "Post-roll off: a punch plays on until stopped",
    };
    let (turning, shorter, longer) = (screen.clone(), screen.clone(), screen.clone());
    rsx! {
        document::Style { ".fts-roll-step:hover {{ background: {HOVER}; color: #ffffff; }}" }
        div {
            "data-roll": kind,
            "data-on": "{on}",
            style: "flex:none; box-sizing:border-box; height:22px; display:flex; align-items:stretch; border-radius:5px; border:1px solid {RIM}; overflow:hidden; font-size:12px; font-weight:500; line-height:1; white-space:nowrap;",
            div {
                "data-roll-toggle": kind,
                title: tip,
                style: "display:flex; align-items:center; padding:0 7px; background:{face}; color:{ink}; cursor:pointer;",
                onclick: move |_| {
                    let actions = turned(roll, &turning.project.peek().recording);
                    turning.run_actions(actions.into_iter().map(Into::into).collect());
                },
                "{name}"
            }
            div {
                "data-roll-shorter": kind,
                class: "fts-roll-step",
                title: "Shorter",
                style: "display:flex; align-items:center; padding:0 5px; background:{FACE}; color:{DIM}; cursor:pointer; border-left:1px solid {RIM};",
                onclick: move |_| {
                    let now = shorter.project.peek().recording;
                    shorter.run_action(stepped(roll, &now, false).into());
                },
                "−"
            }
            div {
                "data-roll-length": kind,
                style: "display:flex; align-items:center; justify-content:center; min-width:40px; padding:0 2px; background:{FACE}; color:{length_ink};",
                "{length}"
            }
            div {
                "data-roll-longer": kind,
                class: "fts-roll-step",
                title: "Longer",
                style: "display:flex; align-items:center; padding:0 5px; background:{FACE}; color:{DIM}; cursor:pointer; border-left:1px solid {RIM};",
                onclick: move |_| {
                    let now = longer.project.peek().recording;
                    longer.run_action(stepped(roll, &now, true).into());
                },
                "+"
            }
        }
    }
}

/// Where recorded MIDI can go, as the menu says it.
const MERGES: [(recording::MidiMerge, &str); 4] = [
    (recording::MidiMerge::NewTake, "New take"),
    (recording::MidiMerge::Overdub, "Overdub"),
    (recording::MidiMerge::Replace, "Replace"),
    (recording::MidiMerge::TouchReplace, "Touch replace"),
];

/// The grids MIDI is recorded to that the menu offers, in ticks.
const GRIDS: [(Option<i64>, &str); 7] = [
    (None, "As played"),
    (Some(960), "1/4"),
    (Some(480), "1/8"),
    (Some(320), "1/8 triplet"),
    (Some(240), "1/16"),
    (Some(160), "1/16 triplet"),
    (Some(120), "1/32"),
];

/// The MIDI recording menu's rows, and what each sends (none: a heading).
/// A grid keeps the swing and strength there are.
fn midi_recording(now: &recording::RecordingSettings) -> Vec<(components::MenuRow, Option<actions::Action>)> {
    use components::MenuRow;
    let grid = now.input_quantize.map(|quantize| quantize.grid);
    let merge = |(merge, label): (recording::MidiMerge, &str)| {
        let sends = recording::RecordingAction::SetMidiMerge { merge };
        (MenuRow::item(label, now.midi_merge == merge), Some(sends.into()))
    };
    let quantize = |(ticks, label): (Option<i64>, &str)| {
        let to = |grid| recording::InputQuantize {
            grid,
            ..now.input_quantize.unwrap_or(recording::InputQuantize {
                grid,
                swing: 0.0,
                strength: 1.0,
            })
        };
        let sends = recording::RecordingAction::SetInputQuantize { quantize: ticks.map(to) };
        (MenuRow::item(label, grid == ticks), Some(sends.into()))
    };
    let heading = |text: &str| (MenuRow::Heading(text.into()), None);
    [heading("Record MIDI into")]
        .into_iter()
        .chain(MERGES.into_iter().map(merge))
        .chain([heading("Quantise as it's played")])
        .chain(GRIDS.into_iter().map(quantize))
        .chain([
            (MenuRow::Separator, None),
            (
                MenuRow::item("Capture what was just played", false),
                Some(recording::RecorderAction::CaptureRecent { track: None }.into()),
            ),
        ])
        .collect()
}

/// How MIDI is recorded, said by its button and changed in its menu: lit
/// when it goes anywhere but a new take, or to a grid.
#[component]
fn MidiRecording(screen: crate::screen::ScreenHandle) -> Element {
    let screen = screen.0;
    let settings = screen.project.read().recording;
    let menu = components::use_menu_button("midi-recording");
    let into = MERGES
        .iter()
        .find(|(merge, _)| *merge == settings.midi_merge)
        .map_or("", |(_, label)| *label);
    let plain = settings.midi_merge == recording::MidiMerge::NewTake && settings.input_quantize.is_none();
    let grid = settings.input_quantize.map(|quantize| {
        let named = GRIDS.iter().find(|(ticks, _)| *ticks == Some(quantize.grid));
        named.map_or("grid", |(_, label)| *label)
    });
    let label = grid.map_or(into.to_owned(), |grid| format!("{into} · {grid}"));
    let (face, ink) = if plain { (FACE, INK) } else { (LIT, "#ffffff") };
    let pick = use_callback({
        let screen = screen.clone();
        move |n: usize| {
            let now = screen.project.peek().recording;
            if let Some((_, Some(action))) = midi_recording(&now).into_iter().nth(n) {
                screen.run_action(action);
            }
        }
    });
    rsx! {
        div { style: "position:relative; flex:none;",
            div {
                "data-midi-recording": "{label}",
                title: "How MIDI is recorded",
                style: "box-sizing:border-box; height:22px; display:flex; align-items:center; gap:5px; padding:0 7px; border-radius:5px; border:1px solid {RIM}; background:{face}; \
                        cursor:pointer; font-size:12px; font-weight:500; line-height:1; color:{ink}; white-space:nowrap;",
                onmounted: move |event| menu.mounted(&event),
                onclick: move |_| {
                    let rows = midi_recording(&screen.project.peek().recording).into_iter().map(|(row, _)| row).collect();
                    menu.ask(rows, 220.0, pick);
                },
                "MIDI: {label}"
                svg { width: "8", height: "8", view_box: "0 0 8 8", style: "width:8px; height:8px;",
                    path { d: "M1.5 3l2.5 2.5L6.5 3", fill: "none", stroke: ink, stroke_width: "1.3", stroke_linecap: "round", stroke_linejoin: "round" }
                }
            }
            {menu.here()}
        }
    }
}

/// One widget, as its toolbar draws it.
#[component]
fn WidgetHere(widget: Widget, screen: crate::screen::ScreenHandle) -> Element {
    let (glyph_title, lit, glyph, press): (&str, bool, &str, Callback<()>) = match widget {
        Widget::Mode => return rsx! { ModePicker { screen } },
        Widget::PreRoll => return rsx! { RollSetting { roll: Roll::Pre, screen } },
        Widget::PostRoll => return rsx! { RollSetting { roll: Roll::Post, screen } },
        Widget::MidiRecording => return rsx! { MidiRecording { screen } },
        Widget::NewTracks(tracks) => return rsx! { KitButton { tracks, screen } },
        Widget::NewTrackBelow => {
            let adding = screen.0;
            return rsx! {
                timeline_view::NewTrackBelow {
                    on_press: move |()| {
                        let new = timeline_view_model::gesture::add_track(&adding.project.peek());
                        adding.run_new_track(new);
                    },
                }
            };
        }
        Widget::AddTrack => {
            let adding = screen.0.clone();
            (
                "New track",
                false,
                "M8 3.5v9M3.5 8h9",
                Callback::new(move |()| adding.run_named("command.insert_track")),
            )
        }
        Widget::InsertMarker => {
            let marking = screen.0.clone();
            (
                "Insert a marker at the edit cursor",
                false,
                "M5 13.5V2.5M5 2.5h6.5l-1.8 2.5 1.8 2.5H5",
                Callback::new(move |()| marking.run_named("command.insert_marker")),
            )
        }
        Widget::Automation => {
            let lit = screen.0.timeline.read().view.automation;
            let turning = screen.0.clone();
            (
                if lit { "Hide automation" } else { "Show automation" },
                lit,
                "M2 11.5 5.5 6l3 3.5L14 3",
                Callback::new(move |()| {
                    let on = !turning.timeline.peek().view.automation;
                    turning.run(timeline::TimelineAction::ShowAllAutomation { on }.into());
                }),
            )
        }
        Widget::GlobalTracks => {
            let mut open = screen.0.ruler_open;
            let lit = open();
            (
                if lit {
                    "Fold the global tracks into the ruler"
                } else {
                    "Open the global tracks (tempo, signature, key, chords)"
                },
                lit,
                if lit { "M4 10l4-4 4 4" } else { "M4 6l4 4 4-4" },
                Callback::new(move |()| open.toggle()),
            )
        }
    };
    let (bg, ink) = if lit { (LIT, "#ffffff") } else { (FACE, INK) };
    rsx! {
        div {
            "data-toolbar-widget": "{widget:?}",
            title: "{glyph_title}",
            style: "flex:none; box-sizing:border-box; width:26px; height:22px; display:flex; align-items:center; justify-content:center; border-radius:5px; border:1px solid {RIM}; background:{bg}; cursor:pointer;",
            onclick: move |_| press.call(()),
            svg { width: "14", height: "14", view_box: "0 0 16 16", style: "width:14px; height:14px;",
                path { d: glyph, fill: "none", stroke: ink, stroke_width: "1.6", stroke_linecap: "round", stroke_linejoin: "round" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_top_toolbar_shows_or_hides_the_automation() {
        assert_eq!(
            toolbar(Slot::Top, WindowMode::Edit).map(|toolbar| toolbar.items),
            Some(vec![Item::Widget(Widget::Automation)])
        );
    }

    #[test]
    fn the_tcp_toolbar_offers_a_new_track_under_the_last() {
        assert_eq!(
            toolbar(Slot::Tcp, WindowMode::Mix).map(|toolbar| toolbar.items),
            Some(vec![Item::Widget(Widget::NewTrackBelow)])
        );
    }

    #[test]
    fn the_track_toolbar_shows_the_mode_first_and_opens_the_global_tracks_at_its_right() {
        for mode in WindowMode::ALL {
            let items = toolbar(Slot::Track, mode).expect("every mode has the track toolbar").items;
            assert_eq!(
                items.first(),
                Some(&Item::Widget(Widget::Mode)),
                "{mode:?}: the mode, where it's changed"
            );
            assert!(items.contains(&Item::Widget(Widget::AddTrack)));
            assert_eq!(items.last(), Some(&Item::Widget(Widget::GlobalTracks)));
            assert!(items.contains(&Item::Spacer), "the global tracks' button at the right");
        }
    }

    #[test]
    fn the_track_templates_show_down_the_left_in_organize_and_record_only() {
        for mode in WindowMode::ALL {
            let left = shown(Slot::Left, mode);
            match mode {
                WindowMode::Organize | WindowMode::Record => assert_eq!(left, Some("Track templates"), "{mode:?}"),
                WindowMode::Write
                | WindowMode::Produce
                | WindowMode::Edit
                | WindowMode::Mix
                | WindowMode::Master
                | WindowMode::Live
                | WindowMode::Video
                | WindowMode::Scoring => assert_eq!(left, None, "{mode:?}: no rail"),
            }
        }
    }

    #[test]
    fn record_shows_the_pre_and_post_roll_across_the_top_and_the_rest_the_arrangements() {
        let top = toolbar(Slot::Top, WindowMode::Record).expect("a top toolbar").items;
        assert!(
            top.contains(&Item::Widget(Widget::PreRoll)) && top.contains(&Item::Widget(Widget::PostRoll)),
            "{top:?}"
        );
        for mode in WindowMode::ALL.into_iter().filter(|mode| *mode != WindowMode::Record) {
            assert_eq!(shown(Slot::Top, mode), Some("Arrange"), "{mode:?}");
        }
    }

    #[test]
    fn the_midi_menu_ticks_how_it_records_and_a_grid_keeps_its_swing() {
        use recording::{InputQuantize, MidiMerge, RecorderAction, RecordingAction, RecordingSettings};
        let swung = InputQuantize {
            grid: 240,
            swing: 0.5,
            strength: 0.8,
        };
        let now = RecordingSettings {
            midi_merge: MidiMerge::Overdub,
            input_quantize: Some(swung),
            ..RecordingSettings::default()
        };
        let rows = midi_recording(&now);
        let sent = |label: &str| {
            let at = |row: &components::MenuRow| matches!(row, components::MenuRow::Item { label: own, .. } if own == label);
            rows.iter().find(|(row, _)| at(row)).and_then(|(_, action)| action.clone())
        };
        let ticked: Vec<&str> = rows
            .iter()
            .filter_map(|(row, _)| match row {
                components::MenuRow::Item { label, checked: true, .. } => Some(label.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(ticked, ["Overdub", "1/16"]);
        let eighths = InputQuantize { grid: 480, ..swung };
        assert_eq!(
            sent("1/8"),
            Some(RecordingAction::SetInputQuantize { quantize: Some(eighths) }.into())
        );
        assert_eq!(sent("As played"), Some(RecordingAction::SetInputQuantize { quantize: None }.into()));
        assert_eq!(
            sent("Capture what was just played"),
            Some(RecorderAction::CaptureRecent { track: None }.into())
        );
    }

    #[test]
    fn every_toolbar_a_set_names_is_one_there_is() {
        let sets = MODE_SETS.iter().flat_map(|set| set.shows.iter().filter_map(|(_, name)| *name));
        for name in DEFAULT_SET.iter().map(|(_, name)| *name).chain(sets) {
            assert!(named(name).is_some(), "{name}");
        }
        for name in TOOLBARS {
            assert_eq!(named(name).map(|toolbar| toolbar.name), Some(name));
        }
        assert_eq!(named("Nothing"), None);
        let modes: std::collections::BTreeSet<String> = MODE_SETS.iter().map(|set| format!("{:?}", set.mode)).collect();
        assert_eq!(modes.len(), MODE_SETS.len(), "a mode's set once");
    }

    #[test]
    fn the_track_templates_are_every_kind_once_in_the_reaper_toolbars_order() {
        let kinds: Vec<NewTracks> = named("Track templates")
            .expect("there")
            .items
            .into_iter()
            .filter_map(|item| match item {
                Item::Widget(Widget::NewTracks(tracks)) => Some(tracks),
                Item::Widget(_) | Item::Separator | Item::Spacer => None,
            })
            .collect();
        assert_eq!(kinds, NewTracks::ALL);
        for tracks in NewTracks::ALL {
            assert!(kit_icon(tracks).starts_with(b"\x89PNG"), "{}: an icon", tracks.slug());
        }
    }

    #[test]
    fn a_roll_steps_through_its_lengths_and_says_them() {
        assert_eq!(step_length(1.0, true), 2.0);
        assert_eq!(step_length(1.0, false), 0.5);
        assert_eq!(step_length(16.0, true), 16.0, "stays at the longest");
        assert_eq!(step_length(0.25, false), 0.25, "and the shortest");
        assert_eq!(step_length(1.5, true), 2.0, "from between two, the next");
        assert_eq!(step_length(1.5, false), 1.0);
        assert_eq!(length_text(1.0), "1 bar");
        assert_eq!(length_text(2.0), "2 bars");
        assert_eq!(length_text(0.5), "½ bar");
        assert_eq!(length_text(1.5), "1.5 bars");
    }

    #[test]
    fn turning_the_pre_roll_on_counts_it_in_as_the_count_in_button_did() {
        use recording::RecordingAction as R;
        let none = recording::RecordingSettings::default();
        assert_eq!(turned(Roll::Pre, &none), [R::SetPreRollOn { on: true }, R::SetCountIn { on: true }]);
        let on = turned(Roll::Pre, &none)
            .iter()
            .try_fold(none, |settings, action| settings.apply(action))
            .unwrap();
        assert!(on.pre_roll.on && on.pre_roll.count_in && on.pre_roll.measures == 1.0, "{on:?}");
        assert_eq!(turned(Roll::Pre, &on), [R::SetPreRollOn { on: false }]);
        assert_eq!(turned(Roll::Post, &none), [R::SetPostRollOn { on: true }]);
        assert_eq!(
            stepped(Roll::Post, &none, true),
            R::SetPostRoll { measures: 2.0 },
            "from a bar when none is set"
        );
        assert_eq!(stepped(Roll::Pre, &on, false), R::SetPreRoll { measures: 0.5 });
    }

    #[test]
    fn every_mode_has_its_name_and_colour() {
        let names: std::collections::BTreeSet<&str> = WindowMode::ALL.into_iter().map(mode_label).collect();
        assert_eq!(names.len(), WindowMode::ALL.len());
        assert!(WindowMode::ALL.into_iter().all(|mode| mode_colour(mode).starts_with('#')));
    }
}
