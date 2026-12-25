//! A song's chart, played: the project as it's heard with the chart's piano
//! as one more track. Every app plays a song through the same engine; this is
//! the one thing a chart adds to it, so the chart sounds the same in each.
//!
//! The track is worked out from the project each time and lives in memory
//! only. The project itself, what a person sees of it and what is saved never
//! hold it, and with no [`ChartPiano`] asked for nothing is made at all.

use std::borrow::Cow;

use effect_chains::{EffectsAction, Owner};
use item::{Item, ItemAction, ItemId};
use midi_item::MidiItem;
use mixer::{Input, MixerAction, Monitoring};
use project::{ProjectAction, ProjectState};
use track::{Track, TrackAction, TrackId};

/// The piano track's id, and its item's and its instrument's: the next one down when a project has
/// a track by it already. Below 2^53, so it survives as a JSON number.
const PIANO: u64 = (1 << 53) - 1;

/// What of a chart with a melody is played, to play the rest yourself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Plays {
    #[default]
    All,
    Chords,
    Melody,
}

impl Plays {
    /// What a press goes on to.
    #[must_use]
    pub fn next(self) -> Plays {
        match self {
            Plays::All => Plays::Chords,
            Plays::Chords => Plays::Melody,
            Plays::Melody => Plays::All,
        }
    }

    /// Whether a note on `channel` of the chart is played.
    #[must_use]
    pub fn takes(self, channel: u8) -> bool {
        match self {
            Plays::All => true,
            Plays::Chords => channel < chart_midi::MELODY_CHANNEL,
            Plays::Melody => channel >= chart_midi::MELODY_CHANNEL,
        }
    }
}

/// How the chart is played beside the song's own tracks.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartPiano {
    /// The instrument it's played on: what an `fts:sampler` block's state
    /// names (a `.signalpack`, or a library's folder).
    pub instrument: String,
    /// Silent, but there: heard again at once.
    pub muted: bool,
    /// Its level as a gain: 1 unchanged.
    pub gain: f64,
    pub plays: Plays,
    /// Whether the virtual keyboard plays it too: a note written, a chord
    /// pressed. It's there whatever the chart holds, then.
    pub keyboard: bool,
}

impl ChartPiano {
    /// All of the chart on `instrument`, heard, at its own level.
    #[must_use]
    pub fn new(instrument: impl Into<String>) -> ChartPiano {
        ChartPiano {
            instrument: instrument.into(),
            muted: false,
            gain: 1.0,
            plays: Plays::All,
            keyboard: false,
        }
    }
}

/// The id [`with_piano`]'s track has in `project`.
#[must_use]
pub fn piano_track(project: &ProjectState) -> TrackId {
    let free = (0..=PIANO).rev().map(TrackId).find(|id| project.tracks.get(*id).is_none());
    free.unwrap_or(TrackId(PIANO))
}

fn piano_item(project: &ProjectState) -> ItemId {
    let free = (0..=PIANO).rev().map(ItemId).find(|id| project.items.get(*id).is_none());
    free.unwrap_or(ItemId(PIANO))
}

/// `project` as it's heard with its chart played by `piano`. `None` when it
/// has no chart, or a chart with nothing to play, and no keyboard plays the
/// piano either: it's heard as it is.
#[must_use]
pub fn with_piano(project: &ProjectState, piano: &ChartPiano) -> Option<ProjectState> {
    let track = piano_track(project);
    let played = chart_editing::chart_item(project).and_then(|chart| played(chart, piano.plays, piano_item(project), track));
    if played.is_none() && !piano.keyboard {
        return None;
    }
    let block = signal::Block {
        state: Some(piano.instrument.clone()),
        ..signal::Block::new(track.0.to_string(), signal::BlockKind::Signal("sampler".into()))
    };
    let mut made: Vec<ProjectAction> = vec![
        TrackAction::AddTrack {
            track: Track::new(track, "Piano"),
        }
        .into(),
        // Its own switch says whether it's heard, not another track's solo.
        MixerAction::SetSoloSafe { id: track, safe: true }.into(),
        MixerAction::SetVolume {
            id: track.into(),
            gain: piano.gain.clamp(0.0, mixer::MAX_GAIN),
        }
        .into(),
        MixerAction::SetMute {
            id: track.into(),
            muted: piano.muted,
        }
        .into(),
        ProjectAction::Effects(EffectsAction {
            owner: Owner::Track(track),
            action: signal::ChainAction::AddBlock {
                layer: signal::MAIN.into(),
                block,
                at: None,
            },
        }),
    ];
    made.extend(played.map(|item| ItemAction::AddItem { item }.into()));
    if piano.keyboard {
        let input = Some(Input::Midi {
            device: Some(mixer::VIRTUAL_KEYBOARD),
            channel: None,
        });
        made.extend([
            MixerAction::SetInput {
                id: track,
                input,
                port: None,
            }
            .into(),
            MixerAction::SetMonitoring {
                id: track,
                monitoring: Monitoring::On,
            }
            .into(),
            MixerAction::SetRecordArm { id: track, armed: true }.into(),
        ]);
    }
    made.iter().try_fold(project.clone(), |heard, action| heard.apply(action).ok())
}

/// Whether the song plays a click of its own: the click as MIDI
/// (`midi_conventions::Role::Click`), or a track named for the click with
/// something on it.
#[must_use]
pub fn has_its_own_click(project: &ProjectState) -> bool {
    project.tracks.all().iter().any(|track| {
        let mut items = project.items.on(track.id);
        let named = track.name.to_lowercase().contains("click");
        if named {
            return items.next().is_some();
        }
        items.any(|item| item.kind == midi_item::KIND && midi_conventions::Role::of(&item.data) == Some(midi_conventions::Role::Click))
    })
}

/// `song` with no track of its own listening to the keyboard: the notes
/// struck are the piano's, and nothing is recorded here.
#[must_use]
pub fn played_only(song: &ProjectState) -> Cow<'_, ProjectState> {
    let armed = song.mixer.strips().filter(|(_, strip)| strip.armed);
    let disarm: Vec<ProjectAction> = armed.map(|(id, _)| MixerAction::SetRecordArm { id, armed: false }.into()).collect();
    match song.apply_all(&disarm) {
        Ok(song) if !disarm.is_empty() => Cow::Owned(song),
        _ => Cow::Borrowed(song),
    }
}

/// What the piano plays of `chart`, a chart's notation: its chords voiced and
/// its melodies as written, what `plays` leaves of them.
#[must_use]
pub fn voiced(chart: &MidiItem, plays: Plays) -> MidiItem {
    let mut notes = chart_midi::piano::piano(chart);
    notes.notes.retain(|_, note| plays.takes(note.channel));
    notes
}

/// The chart's item as the piano plays it, on `track`: where the chart is,
/// voiced. It plays whether or not the chart's own item, notation, is muted.
fn played(chart: &Item, plays: Plays, id: ItemId, track: TrackId) -> Option<Item> {
    let notes = voiced(&MidiItem::of(chart)?, plays);
    if notes.notes.is_empty() {
        return None;
    }
    let mut data = notes.write_into(&chart.data);
    // It's no longer the song's chart: that is the one it was made from.
    data.remove(midi_conventions::ROLE);
    Some(Item {
        offset: chart.offset,
        rate: chart.rate,
        ruler: chart.ruler,
        loop_source: chart.loop_source,
        data,
        ..notes.item(id, track, chart.position, chart.length)
    })
}

#[cfg(test)]
mod tests;
