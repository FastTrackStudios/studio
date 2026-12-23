//! What the Track Manager shows and what each gesture sends, as plain
//! values: a row per track ([`rows`]), the rows a filter keeps
//! ([`filtered`]), and the actions a press, a switch and a rename ask for
//! ([`press`], [`switch`], [`rename`]).

use actions::Action;
use effect_chains::Owner;
use mixer::{Input, MixerAction, StripId};
use project::ProjectState;
use timeline_view_model::Edit;
use timeline_view_model::gesture::{TrackPress, press_track};
use track::{TrackAction, TrackId};

/// One track, as a row of the table.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackRow {
    pub id: TrackId,
    /// Its place from the top, from 1, as REAPER numbers tracks.
    pub number: usize,
    pub name: String,
    /// `0xRRGGBB`, or none (the theme's).
    pub colour: Option<u32>,
    /// How many folders it's inside: 0 at the top.
    pub depth: usize,
    /// It holds other tracks.
    pub folder: bool,
    /// Shown in the arrangement's track panel and lanes (REAPER's TCP).
    pub in_arrangement: bool,
    pub in_mixer: bool,
    pub muted: bool,
    pub soloed: bool,
    pub armed: bool,
    /// What it records from, in words: `In 3`, `In 1/2`, `MIDI all`, or `—`.
    pub input: String,
    /// Its take lanes (REAPER's fixed lanes): 0 for a track with none.
    pub lanes: usize,
    pub items: usize,
    /// Effects on its chain (its input chain not counted).
    pub effects: usize,
    pub selected: bool,
}

/// A switch in a row: what a press on it turns on or off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Switch {
    /// Shown in the arrangement.
    Arrangement,
    /// Shown in the mixer.
    Mixer,
    Mute,
    Solo,
    Arm,
}

impl Switch {
    /// Every switch, in the order the table's columns have them.
    pub const ALL: [Switch; 5] = [Switch::Arrangement, Switch::Mixer, Switch::Mute, Switch::Solo, Switch::Arm];

    /// What a test id and a column call it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Switch::Arrangement => "arrangement",
            Switch::Mixer => "mixer",
            Switch::Mute => "mute",
            Switch::Solo => "solo",
            Switch::Arm => "arm",
        }
    }

    /// Whether it's on in `row`.
    #[must_use]
    pub fn of(self, row: &TrackRow) -> bool {
        match self {
            Switch::Arrangement => row.in_arrangement,
            Switch::Mixer => row.in_mixer,
            Switch::Mute => row.muted,
            Switch::Solo => row.soloed,
            Switch::Arm => row.armed,
        }
    }

    /// The action that sets it to `on` for `id`.
    fn set(self, id: TrackId, on: bool) -> Action {
        match self {
            Switch::Arrangement => MixerAction::SetShownInArrangement { id, shown: on },
            Switch::Mixer => MixerAction::SetShownInMixer { id, shown: on },
            Switch::Mute => MixerAction::SetMute {
                id: StripId::Track(id),
                muted: on,
            },
            Switch::Solo => MixerAction::SetSolo { id, soloed: on },
            Switch::Arm => MixerAction::SetRecordArm { id, armed: on },
        }
        .into()
    }
}

/// Every track of `project`, in order from the top, `selected` ones marked.
#[must_use]
pub fn rows(project: &ProjectState, selected: &[TrackId]) -> Vec<TrackRow> {
    let tracks = project.tracks.all();
    tracks
        .iter()
        .enumerate()
        .map(|(index, track)| {
            let strip = project.mixer.strip(track.id);
            let look = project.mixer.look(track.id);
            TrackRow {
                id: track.id,
                number: index + 1,
                name: track.name.clone(),
                colour: look.color,
                depth: depth_of(project, track.id),
                folder: tracks.iter().any(|other| other.parent == Some(track.id)),
                in_arrangement: !look.hidden_in_arrangement,
                in_mixer: !look.hidden_in_mixer,
                muted: strip.muted,
                soloed: strip.soloed,
                armed: strip.armed,
                input: input_words(strip.input, project.mixer.ports(track.id).input.as_ref()),
                lanes: project.comping(project::lanes::Owner::Track(track.id)).lanes().len(),
                items: project.items.all().iter().filter(|item| item.track == track.id).count(),
                effects: project
                    .effects
                    .chain(Owner::Track(track.id))
                    .map_or(0, |chain| chain.lanes.iter().map(|lane| lane.blocks.len()).sum()),
                selected: selected.contains(&track.id),
            }
        })
        .collect()
}

/// How many folders `track` is inside.
fn depth_of(project: &ProjectState, track: TrackId) -> usize {
    let mut depth = 0;
    let mut at = project.tracks.get(track).and_then(|track| track.parent);
    // `Tracks` keeps folders a tree, so this ends; the bound is for safety.
    while let Some(parent) = at.filter(|_| depth < project.tracks.len()) {
        depth += 1;
        at = project.tracks.get(parent).and_then(|track| track.parent);
    }
    depth
}

/// A track's input in words, as its column shows it: a MIDI device by the
/// `port` the track keeps, or its number.
#[must_use]
pub fn input_words(input: Option<Input>, port: Option<&mixer::MidiPort>) -> String {
    let any = |n: Option<u8>| n.map_or_else(|| "all".to_owned(), |n| n.to_string());
    match input {
        None => "—".to_owned(),
        Some(Input::Audio { channel }) => format!("In {}", channel + 1),
        Some(Input::Stereo { channel }) => format!("In {}/{}", channel + 1, channel + 2),
        Some(Input::Midi {
            device: None,
            channel: None,
        }) => "MIDI all".to_owned(),
        Some(Input::Midi { device, channel }) => {
            let device = port.map_or_else(|| format!("MIDI {}", any(device)), |port| port.called().to_owned());
            format!("{device} · ch {}", any(channel))
        }
    }
}

/// The rows whose name holds `filter`, ignoring case; every row for an
/// empty one.
#[must_use]
pub fn filtered(rows: &[TrackRow], filter: &str) -> Vec<TrackRow> {
    let filter = filter.trim().to_lowercase();
    rows.iter()
        .filter(|row| filter.is_empty() || row.name.to_lowercase().contains(&filter))
        .cloned()
        .collect()
}

/// A press on `track`'s row, picking `how` from `anchor` over the rows
/// listed now (`shown`, the filter's): the selection it sends, as the
/// arrangement's track panel picks, and the anchor after it.
#[must_use]
pub fn press(track: TrackId, how: TrackPress, anchor: Option<TrackId>, shown: &[TrackId]) -> (Action, TrackId) {
    let (edit, anchor) = press_track(track, how, anchor, shown);
    let Edit::Timeline(picked) = edit else {
        unreachable!("a press on a track picks tracks: the panel's rule only ever sends a timeline action")
    };
    (picked.into(), anchor)
}

/// A press on `switch` in `pressed`'s row: the switch turned the other way
/// on that track, and on every selected track when it's one of them (one
/// gesture, one step), each one already that way left alone. Nothing for a
/// track that isn't there.
#[must_use]
pub fn switch(rows: &[TrackRow], switch: Switch, pressed: TrackId) -> Vec<Action> {
    let Some(row) = rows.iter().find(|row| row.id == pressed) else {
        return Vec::new();
    };
    let on = !switch.of(row);
    rows.iter()
        .filter(|other| if row.selected { other.selected } else { other.id == pressed })
        .filter(|other| switch.of(other) != on)
        .map(|other| switch.set(other.id, on))
        .collect()
}

/// `id` renamed `name`, trimmed: nothing when it's empty or the name it has.
#[must_use]
pub fn rename(project: &ProjectState, id: TrackId, name: &str) -> Option<Action> {
    let name = name.trim();
    let now = project.tracks.get(id)?;
    (!name.is_empty() && name != now.name).then(|| TrackAction::RenameTrack { id, name: name.to_owned() }.into())
}

/// `0xRRGGBB` as CSS: `#rrggbb`.
#[must_use]
pub fn css_colour(colour: u32) -> String {
    format!("#{:06x}", colour & 0x00ff_ffff)
}
