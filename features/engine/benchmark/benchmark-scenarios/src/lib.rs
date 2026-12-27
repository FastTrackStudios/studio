//! The performance bench's songs and its results (#932): a complicated
//! project made from a few numbers ([`Scenario`]) as the document's own
//! actions ([`Scenario::actions`]), so building it costs what opening a
//! real one does; and one run's figures as one JSON line ([`Report`]).
//!
//! The song: `tracks` tracks of audio items over `seconds`, grouped into
//! folders of `folder_size`, each with `processors` effects of one weight
//! and `sends` sends to the effect returns; the first `live` of them
//! armed and monitoring the sound card's input; and, with
//! `live_instrument`, a track whose instrument (`fts:synth`, the voice
//! processor this engine has) is played from a MIDI input.
//!
//! Pure code: no I/O, no service, no process-wide state. The media the
//! items play is the caller's (paths given), and so is playing it.

use effect_chains::{EffectsAction, Owner};
use item::{ItemAction, ItemId};
use mixer::{Input, MixerAction, Monitoring};
use project::ProjectAction;
use routing::{RoutingAction, Send, SendId};
use serde::Serialize;
use track::{Track, TrackAction, TrackId};

/// What each effect on a track is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Weight {
    /// An EQ.
    Light,
    /// An EQ and a compressor, by turns.
    Medium,
    /// A reverb.
    Heavy,
}

impl Weight {
    /// The built-in effect at place `n` of a track's chain.
    #[must_use]
    pub fn effect(self, n: usize) -> &'static str {
        match self {
            Weight::Light => "fts:eq",
            Weight::Medium if n.is_multiple_of(2) => "fts:eq",
            Weight::Medium => "fts:comp",
            Weight::Heavy => "fts:reverb",
        }
    }

    /// From its name.
    #[must_use]
    pub fn named(name: &str) -> Option<Weight> {
        match name {
            "light" => Some(Weight::Light),
            "medium" => Some(Weight::Medium),
            "heavy" => Some(Weight::Heavy),
            _ => None,
        }
    }
}

/// A complicated project, by its numbers.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Scenario {
    pub tracks: usize,
    /// Audio items on each track, back to back over the song.
    pub items_per_track: usize,
    /// Effects on each track's chain.
    pub processors: usize,
    pub weight: Weight,
    /// Sends from each track, to the effect returns (two reverb tracks).
    pub sends: usize,
    /// Tracks in each folder (0: no folders).
    pub folder_size: usize,
    /// The first this many tracks armed and monitoring input 1.
    pub live: usize,
    /// A synth track played from MIDI input `n` (the computer's n-th MIDI
    /// input), monitored.
    pub live_instrument: Option<u8>,
    /// How long the song is.
    pub seconds: f64,
    /// Reverbs on each folder's chain, and on the master's: the heavy bus
    /// a live track's signal has to pass through (the bad case).
    pub folder_processors: usize,
    pub master_processors: usize,
}

/// The ids the song's parts get: tracks from 1, folders, returns and the
/// instrument after them.
pub const RETURNS: usize = 2;

/// Where a scenario's parts are, by id.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub tracks: Vec<TrackId>,
    pub folders: Vec<TrackId>,
    pub returns: Vec<TrackId>,
    pub instrument: Option<TrackId>,
    pub items: usize,
    pub effects: usize,
    pub sends: usize,
}

impl Scenario {
    /// The song as the document's actions, its items playing `media` in
    /// turn (paths, each at least as long as an item); and where it put
    /// everything.
    #[must_use]
    pub fn actions(&self, media: &[String]) -> (Vec<ProjectAction>, Layout) {
        let mut actions: Vec<ProjectAction> = Vec::new();
        let mut layout = Layout::default();
        let mut next_id = 1u64;
        let mut id = || {
            let this = next_id;
            next_id += 1;
            this
        };
        let mut effect = 0u64;
        let mut add_effect = |actions: &mut Vec<ProjectAction>, layout: &mut Layout, owner: Owner, name: &str| {
            effect += 1;
            layout.effects += 1;
            actions.push(add_block(owner, 10_000 + effect, name));
        };

        // The returns first, so a send has somewhere to go.
        let sending = self.sends > 0;
        for r in 0..if sending { RETURNS } else { 0 } {
            let track = TrackId(id());
            actions.push(
                TrackAction::AddTrack {
                    track: Track::new(track, format!("Return {}", r + 1)),
                }
                .into(),
            );
            add_effect(&mut actions, &mut layout, Owner::Track(track), "fts:reverb");
            layout.returns.push(track);
        }
        let item_seconds = self.seconds / self.items_per_track.max(1) as f64;
        let mut folder = None;
        for t in 0..self.tracks {
            if self.folder_size > 0 && t % self.folder_size == 0 {
                let made = TrackId(id());
                actions.push(
                    TrackAction::AddTrack {
                        track: Track::new(made, format!("Folder {}", layout.folders.len() + 1)),
                    }
                    .into(),
                );
                for _ in 0..self.folder_processors {
                    add_effect(&mut actions, &mut layout, Owner::Track(made), "fts:reverb");
                }
                layout.folders.push(made);
                folder = Some(made);
            }
            let track = TrackId(id());
            actions.push(
                TrackAction::AddTrack {
                    track: Track {
                        parent: folder,
                        ..Track::new(track, format!("Track {}", t + 1))
                    },
                }
                .into(),
            );
            layout.tracks.push(track);
            for n in 0..self.items_per_track {
                if media.is_empty() {
                    break;
                }
                let source = &media[(t + n) % media.len()];
                let item = audio_item::AudioItem::new(source.clone()).item(
                    ItemId(1_000_000 + layout.items as u64),
                    track,
                    n as f64 * item_seconds,
                    item_seconds,
                );
                actions.push(ItemAction::AddItem { item }.into());
                layout.items += 1;
            }
            for n in 0..self.processors {
                add_effect(&mut actions, &mut layout, Owner::Track(track), self.weight.effect(n));
            }
            for s in 0..self.sends {
                let to = layout.returns[(t + s) % RETURNS];
                layout.sends += 1;
                actions.push(
                    RoutingAction::AddSend {
                        send: Send::to_track(SendId(layout.sends as u64), track, to),
                    }
                    .into(),
                );
            }
            if t < self.live {
                actions.extend(live_audio(track));
            }
        }
        for _ in 0..self.master_processors {
            add_effect(&mut actions, &mut layout, Owner::Master, "fts:reverb");
        }
        if let Some(device) = self.live_instrument {
            let track = TrackId(id());
            actions.push(
                TrackAction::AddTrack {
                    track: Track::new(track, "Keys"),
                }
                .into(),
            );
            add_effect(&mut actions, &mut layout, Owner::Track(track), "fts:synth");
            actions.push(
                MixerAction::SetInput {
                    id: track,
                    input: Some(Input::Midi {
                        device: Some(device),
                        channel: None,
                    }),
                    port: None,
                }
                .into(),
            );
            actions.push(
                MixerAction::SetMonitoring {
                    id: track,
                    monitoring: Monitoring::On,
                }
                .into(),
            );
            layout.instrument = Some(track);
        }
        (actions, layout)
    }
}

/// Arm a real or generated track on the first input and monitor it.
#[must_use]
pub fn live_audio(track: TrackId) -> [ProjectAction; 3] {
    [
        MixerAction::SetInput {
            id: track,
            input: Some(Input::Audio { channel: 0 }),
            port: None,
        }
        .into(),
        MixerAction::SetMonitoring {
            id: track,
            monitoring: Monitoring::On,
        }
        .into(),
        MixerAction::SetRecordArm { id: track, armed: true }.into(),
    ]
}

/// Built-in `effect` (`fts:eq`) as block `id` at the end of `owner`'s chain.
fn add_block(owner: Owner, id: u64, effect: &str) -> ProjectAction {
    let processor =
        plugin_host::PluginId::parse(effect).unwrap_or_else(|_| plugin_host::PluginId::new(plugin_host::Format::BuiltIn, effect));
    let block = signal::Block::new(id.to_string(), signal::BlockKind::from_processor(&processor, String::new()));
    let action = signal::ChainAction::AddBlock {
        layer: signal::MAIN.into(),
        block,
        at: None,
    };
    ProjectAction::Effects(EffectsAction { owner, action })
}

/// How far into each source file a project's audio items read, seconds,
/// by the source as the items name it: what generated audio standing in
/// for a session's media must cover (the owner's recordings aren't in the
/// repository). `sounding`: only what plays, each track's items through
/// its comp lanes as the engine cuts them (`audio_item::comp::pieces`),
/// not every take a lane keeps.
#[must_use]
pub fn media_extents(project: &project::ProjectState, sounding: bool) -> std::collections::BTreeMap<String, f64> {
    use project::lanes::Owner;
    let mut extents = std::collections::BTreeMap::new();
    let mut add = |item: &item::Item| {
        let Some(audio) = audio_item::AudioItem::from_data(&item.data) else {
            return;
        };
        let reach = item.offset.max(0.0) + item.length * item.rate.abs().max(f64::MIN_POSITIVE);
        let extent = extents.entry(audio.source.0.clone()).or_insert(0.0_f64);
        *extent = extent.max(reach);
    };
    if sounding {
        for track in project.tracks.all() {
            let on = project.items.on(track.id).filter(|item| item.kind == audio_item::KIND);
            let lanes = project.compings.get(Owner::Track(track.id));
            for piece in audio_item::comp::pieces(on, lanes, |item| project.compings.get(Owner::Item(item))) {
                add(&piece);
            }
        }
    } else {
        project
            .items
            .all()
            .iter()
            .filter(|item| item.kind == audio_item::KIND)
            .for_each(add);
    }
    extents
}

/// Effect slots in every chain of a project (tracks', inputs', items',
/// the master's): blocks in all their lanes.
#[must_use]
pub fn effect_slots(project: &project::ProjectState) -> usize {
    project
        .effects
        .chains()
        .iter()
        .map(|owned| owned.chain.lanes.iter().map(|lane| lane.blocks.len()).sum::<usize>())
        .sum()
}

/// One run of the bench: what ran, where, and what the device's blocks
/// took. Times in microseconds; one JSON line each.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Report {
    /// What the run was: `mix`, `live-instrument`, …
    pub case: String,
    pub machine: String,
    pub profile: String,
    pub commit: String,
    pub block_frames: u32,
    pub rate: u32,
    pub workers: usize,
    pub render_ahead: bool,
    pub tracks: usize,
    pub items: usize,
    pub effects: usize,
    pub sends: usize,
    pub live: usize,
    pub live_instrument: bool,
    /// Building the song: its actions applied and its graph made.
    pub open_ms: f64,
    pub seconds: f64,
    pub blocks: u64,
    /// The block's length: its deadline.
    pub deadline_us: f64,
    pub p50_us: f64,
    pub p99_us: f64,
    pub p999_us: f64,
    pub worst_us: f64,
    pub mean_us: f64,
    /// Blocks whose wake-up lateness and time together ran past the deadline.
    pub missed: u64,
    /// Runs of consecutive missed deadlines, including the catch-up callbacks.
    pub incidents: u64,
    /// Session open through the first nonzero device block, if heard during warm-up.
    pub first_sound_ms: Option<f64>,
    pub late_worst_us: f64,
    /// The process's CPU over the run, in cores (1.0: one core all the time).
    pub cpu_cores: f64,
    /// Each core's busy share over the run, 0 to 1, as the system counts it.
    pub per_core: Vec<f64>,
    /// Notes sent to the live instrument.
    pub notes: u64,
    /// The machine's one-minute load average when the run began: a figure
    /// from a busy machine says so.
    pub load_average: f64,
    /// Buffer Guard's block and window (0: no Buffer Guard).
    pub guard_block: u32,
    pub window_ms: u32,
    /// Blocks the guarded path didn't have ready, runs started, and how
    /// long rendering ahead took against the time rendered.
    pub ahead_underruns: u64,
    pub ahead_restarts: u64,
    pub ahead_load: f64,
    /// Clip-blocks the media reader hadn't read in time (#990): over the
    /// whole run, and after the locate when the run located.
    pub media_short: u64,
    /// Short clip-blocks during playback, excluding open and warm-up.
    pub playback_short: u64,
    pub locate_to_s: Option<f64>,
    pub media_short_after_locate: Option<u64>,
    /// The files streaming and the memory their windows hold.
    pub media_windows: usize,
    pub media_held_mb: f64,
}

impl Report {
    /// One JSON line.
    #[must_use]
    pub fn line(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// The worst and 99.9th percentile as shares of the deadline.
    #[must_use]
    pub fn of_deadline(&self) -> (f64, f64) {
        let d = self.deadline_us.max(f64::MIN_POSITIVE);
        (self.worst_us / d, self.p999_us / d)
    }
}

#[cfg(test)]
mod tests;
