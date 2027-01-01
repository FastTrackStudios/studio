//! Preparing a project with the golden template: old Studio's
//! `engine_core::prepare::steps` (`engine-core/src/prepare.rs:755`) with
//! organize on, as one pure function. The project and the template in;
//! the ordinary project actions that prepare it out, to run as one step.
//!
//! The steps, in old Studio's order, each run on a scratch copy of the
//! project (so each sees what the one before did) and each giving only
//! what changes something:
//!
//! 1. **Filing** ([`track_template::organize`] with the golden template):
//!    the top-level tracks into their group folders, the buses made and fed.
//! 2. **The file's own click** muted (a track called Click, Count or Guide
//!    with audio): the guide played it in old Studio (`adopt_stems`).
//! 3. **Triggers** muted, their post-fader sends made pre-FX
//!    (`mute_triggers`), but those a gate already keys from.
//! 4. **The guide** (`crate::guide`): the Guide folder's Click, Shaker,
//!    Count and Guide tracks, their instrument and the items generated for
//!    the song, heard; the file's own click kept beside them as Click Audio.
//!    (Old Studio made it after the mixing steps; here before them, so a
//!    Guide folder it makes is filed with its bus before the chains step.)
//! 5. Unless the project is **a separated record** (a mix and its stems):
//!    the kit's **Process** folder (`add_drum_process`), **gain staging**
//!    (each recorded drum and bass DI's items set to the reference kit's
//!    level, by listening, unless an effect it has is set for the level it
//!    comes at) and the **kit's level** (the Drums folder to
//!    -23 LUFS short-term at its loudest, by listening); then the **golden
//!    kit** (each piece's Sum, Sample, one-note track and verb bank), the
//!    **vocal returns**, the **gates** keyed by the triggers, and **the
//!    chains** (each track with none gets its own: tone, bus, return,
//!    gate, one-note; the drum returns' set every time).
//! 6. **The top level's order**: the instruments first, Guide, references and
//!    buses last.
//!
//! Prepared again, a project gives no actions: each step finds its work
//! done (a folder by its name, a chain by its having one, a level by its
//! value). Not ported (no project state for them yet, or nothing an old
//! session plays): the kit's kinds
//! written on tracks, the REHEARSAL folder, unwrapping
//! a wrapper folder, and the chart.

mod drums;
mod parts;
pub mod utility;
use audio_item::AudioItemAction;
use effect_chains::BlockId;
use effect_chains::{EffectsAction, Owner};
use item::{Item, ItemId};
use mixer::{MixerAction, StripId};
use project::{ProjectAction, ProjectError, ProjectState};
use routing::{Channels, Destination, RoutingAction, Send, SendId, Tap};
use signal::{Chain, ChainAction, MAIN};
use track::{Track, TrackAction, TrackId};
use track_template::{Change, Song, TemplateError};

use crate::effects::{self, Unmapped};
use crate::file::{Fx, Golden, Return};
use crate::listen;
use crate::template::TemplateProblem;

/// An item's audio: its whole source, and where in it the item plays. Its
/// own gain not applied.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemAudio {
    pub rate: u32,
    /// The source, one list of samples per channel.
    pub source: Vec<Vec<f32>>,
    /// Where the item starts in it, seconds.
    pub offset: f64,
    /// How long it plays, seconds.
    pub length: f64,
}

impl ItemAudio {
    /// A whole source played from its start.
    pub fn whole(rate: u32, source: Vec<Vec<f32>>) -> ItemAudio {
        let length = source.iter().map(Vec::len).min().unwrap_or(0) as f64 / f64::from(rate.max(1));
        ItemAudio {
            rate,
            source,
            offset: 0.0,
            length,
        }
    }

    /// What it plays, each channel.
    pub fn played(&self) -> Vec<&[f32]> {
        let rate = f64::from(self.rate);
        let from = (self.offset * rate).round().max(0.0) as usize;
        let to = from + (self.length * rate).round() as usize;
        self.source.iter().map(|c| &c[from.min(c.len())..to.min(c.len())]).collect()
    }

    pub fn channels(&self) -> usize {
        self.source.len()
    }

    fn mono(&self) -> Vec<f64> {
        let played = self.played();
        let frames = played.iter().map(|c| c.len()).max().unwrap_or(0);
        let count = played.len().max(1) as f64;
        (0..frames)
            .map(|n| played.iter().map(|c| f64::from(c.get(n).copied().unwrap_or(0.0))).sum::<f64>() / count)
            .collect()
    }

    /// Its take peaks, as old Studio read them.
    fn peaks(&self, block: u32) -> Vec<f64> {
        listen::take_peaks(&self.source, self.rate, self.offset, self.length, block)
    }
}

/// What preparing listens to: an item's audio. Whoever prepares answers it
/// (the engine, from its media); none for an item with no audio.
pub trait Heard {
    fn item(&self, id: ItemId) -> Option<ItemAudio>;
}

/// What preparing does.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Prepared {
    /// The actions, to run as one step.
    pub actions: Vec<ProjectAction>,
    /// What it found by listening and what it couldn't carry, in words.
    pub notes: Vec<String>,
}

/// Why a project couldn't be prepared.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum PrepareError {
    #[error(transparent)]
    Template(#[from] TemplateProblem),
    #[error(transparent)]
    Organize(#[from] TemplateError),
    #[error("No free track group for the Samples VCA")]
    NoSampleGroup,
    /// One of preparing's own actions was refused: a bug in preparing.
    #[error("preparing's own step was refused: {0}")]
    Refused(#[from] ProjectError),
}

fn project_action(change: Change) -> ProjectAction {
    match change {
        Change::Track(action) => ProjectAction::Track(action),
        Change::Mixer(action) => ProjectAction::Mixer(action),
        Change::Routing(action) => ProjectAction::Routing(action),
        Change::Effects(action) => ProjectAction::Effects(action),
        Change::Item(action) => ProjectAction::Item(action),
    }
}

/// `name`'s words, as old Studio split them (whitespace, `-`, `_`).
fn words(name: &str) -> impl Iterator<Item = String> + '_ {
    name.split(|c: char| c.is_whitespace() || c == '-' || c == '_')
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
}

fn has_word(name: &str, list: &[String]) -> bool {
    words(name).any(|word| list.iter().any(|w| w.eq_ignore_ascii_case(&word)))
}

fn db_to_gain(db: f64) -> f64 {
    10_f64.powf(db / 20.0)
}

/// The project as preparing goes, and what it has done.
pub(crate) struct Work<'a> {
    pub(crate) state: ProjectState,
    pub(crate) actions: Vec<ProjectAction>,
    pub(crate) notes: Vec<String>,
    pub(crate) fresh: &'a mut dyn FnMut() -> u64,
    pub(crate) golden: &'a Golden,
    pub(crate) heard: &'a dyn Heard,
    /// How the guide is generated.
    pub(crate) guide: guide::Options,
}

impl Work<'_> {
    pub(crate) fn run(&mut self, action: ProjectAction) -> Result<(), PrepareError> {
        self.state = self.state.apply(&action)?;
        self.actions.push(action);
        Ok(())
    }

    pub(crate) fn tracks(&self) -> Vec<Track> {
        self.state.tracks.all().to_vec()
    }

    pub(crate) fn track(&self, id: TrackId) -> &Track {
        self.state.tracks.get(id).expect("a track preparing found")
    }

    pub(crate) fn children(&self, id: Option<TrackId>) -> Vec<TrackId> {
        self.state.tracks.all().iter().filter(|t| t.parent == id).map(|t| t.id).collect()
    }

    pub(crate) fn is_folder(&self, id: TrackId) -> bool {
        self.state.tracks.all().iter().any(|t| t.parent == Some(id))
    }

    fn descendants(&self, id: TrackId) -> Vec<TrackId> {
        self.state
            .tracks
            .all()
            .iter()
            .filter(|t| t.id != id && self.state.tracks.is_within(t.id, id))
            .map(|t| t.id)
            .collect()
    }

    fn items(&self, id: TrackId) -> Vec<Item> {
        self.state.items.on(id).filter(|item| !item.muted).cloned().collect()
    }

    fn has_items(&self, id: TrackId) -> bool {
        self.state.items.on(id).next().is_some()
    }

    /// Its folders' names and its own, from the top.
    fn path(&self, id: TrackId) -> Vec<String> {
        let mut out = vec![self.track(id).name.clone()];
        let mut at = self.track(id).parent;
        while let Some(parent) = at {
            out.insert(0, self.track(parent).name.clone());
            at = self.track(parent).parent;
        }
        out
    }

    pub(crate) fn top_named(&self, names: &[&str]) -> Option<TrackId> {
        self.state
            .tracks
            .all()
            .iter()
            .find(|t| t.parent.is_none() && names.iter().any(|n| t.name.trim().eq_ignore_ascii_case(n)))
            .map(|t| t.id)
    }

    fn child_named(&self, parent: TrackId, name: &str) -> Option<TrackId> {
        self.children(Some(parent))
            .into_iter()
            .find(|id| self.track(*id).name.trim().eq_ignore_ascii_case(name))
    }

    fn muted(&self, id: TrackId) -> bool {
        self.state.mixer.strip(id).muted
    }

    /// The top-level track `id` is, or is in.
    fn top_of(&self, id: TrackId) -> Option<TrackId> {
        self.children(None)
            .into_iter()
            .find(|top| *top == id || self.state.tracks.is_within(id, *top))
    }

    /// A new track called `name`, last in `parent`.
    pub(crate) fn add(&mut self, name: &str, parent: TrackId) -> Result<TrackId, PrepareError> {
        let id = TrackId((self.fresh)());
        // Where it goes: after everything in `parent`, as the list is now.
        let all = self.state.tracks.all();
        let last = all
            .iter()
            .rposition(|t| t.id == parent || self.state.tracks.is_within(t.id, parent))
            .expect("the folder is there");
        self.run(ProjectAction::Track(TrackAction::AddTrack {
            track: Track {
                parent: Some(parent),
                ..Track::new(id, name)
            },
        }))?;
        if last + 1 != self.state.tracks.len() - 1 {
            self.run(ProjectAction::Track(TrackAction::MoveTrack {
                id,
                to: (last + 1) as u32,
                parent: Some(parent),
            }))?;
        }
        Ok(id)
    }

    /// Move `id` (and what's in it) to the end of `parent`.
    fn move_into(&mut self, id: TrackId, parent: TrackId) -> Result<(), PrepareError> {
        let mut order: Vec<(TrackId, Option<TrackId>)> = self.state.tracks.all().iter().map(|t| (t.id, t.parent)).collect();
        let moving: Vec<(TrackId, Option<TrackId>)> = order
            .iter()
            .filter(|(t, _)| *t == id || self.state.tracks.is_within(*t, id))
            .map(|(t, p)| (*t, if *t == id { Some(parent) } else { *p }))
            .collect();
        order.retain(|(t, _)| !moving.iter().any(|(m, _)| m == t));
        let last = order
            .iter()
            .rposition(|(t, _)| *t == parent || self.state.tracks.is_within(*t, parent))
            .expect("the folder is there");
        for (n, entry) in moving.into_iter().enumerate() {
            order.insert(last + 1 + n, entry);
        }
        self.reorder(&order)
    }

    /// Moves that make the list `order` (each track and its folder).
    pub(crate) fn reorder(&mut self, order: &[(TrackId, Option<TrackId>)]) -> Result<(), PrepareError> {
        for (to, (id, parent)) in order.iter().enumerate() {
            let list = self.state.tracks.all();
            if list.get(to).map(|t| (t.id, t.parent)) == Some((*id, *parent)) {
                continue;
            }
            self.run(ProjectAction::Track(TrackAction::MoveTrack {
                id: *id,
                to: to as u32,
                parent: *parent,
            }))?;
        }
        Ok(())
    }

    pub(crate) fn set_muted(&mut self, id: TrackId, muted: bool) -> Result<(), PrepareError> {
        if self.muted(id) != muted {
            self.run(ProjectAction::Mixer(MixerAction::SetMute {
                id: StripId::Track(id),
                muted,
            }))?;
        }
        Ok(())
    }

    pub(crate) fn set_gain(&mut self, id: TrackId, gain: f64) -> Result<(), PrepareError> {
        if self.state.mixer.strip(id).gain != gain {
            self.run(ProjectAction::Mixer(MixerAction::SetVolume {
                id: StripId::Track(id),
                gain,
            }))?;
        }
        Ok(())
    }

    fn set_pan(&mut self, id: TrackId, pan: f64) -> Result<(), PrepareError> {
        if self.state.mixer.strip(id).pan != pan {
            self.run(ProjectAction::Mixer(MixerAction::SetPan {
                id: StripId::Track(id),
                pan,
            }))?;
        }
        Ok(())
    }

    fn set_parent_send(&mut self, id: TrackId, on: bool) -> Result<(), PrepareError> {
        if self.state.routing.parent_send(id) != on {
            self.run(ProjectAction::Routing(RoutingAction::SetParentSend { track: id, on }))?;
        }
        Ok(())
    }

    /// A send from `from` to `to`, unless there's one.
    fn send(&mut self, from: TrackId, to: TrackId, tap: Tap, channels: Channels) -> Result<(), PrepareError> {
        let there = self
            .state
            .routing
            .sends_from(from)
            .any(|s| matches!(s.to, Destination::Track { track, channels: c } if track == to && c == channels));
        if there {
            return Ok(());
        }
        let send = Send {
            tap,
            to: Destination::Track { track: to, channels },
            ..Send::to_track(SendId((self.fresh)()), from, to)
        };
        self.run(ProjectAction::Routing(RoutingAction::AddSend { send }))
    }

    /// `fx` on `id`'s chain, last, its holes filled by `filled`; what can't
    /// be carried noted.
    fn add_fx(&mut self, id: TrackId, fx: &Fx, on: bool, filled: &dyn Fn(&str) -> String) -> Result<(), PrepareError> {
        let at = self.path(id).join("/");
        match effects::map(fx, filled) {
            Ok(mapped) => {
                for dropped in mapped.dropped {
                    self.notes.push(format!(
                        "{at}: {} {}={} not carried: {}",
                        dropped.effect, dropped.setting, dropped.value, dropped.why
                    ));
                }
                let slot = effect_chains::old::Slot {
                    id: BlockId((self.fresh)()),
                    enabled: on && fx.on,
                    ..mapped.slot
                };
                // A flat list of effects is a chain of one layer: each a
                // block (the slot's own mapping, `effect_chains::slots`).
                let block = effect_chains::slots::block_of(&slot).expect("the table's effect ids are format:id");
                let owner = Owner::Track(id);
                let action = match self.state.effects.chain(owner) {
                    None => ChainAction::ReplaceChain {
                        chain: Chain::serial(effect_chains::owner_name(owner), vec![block]),
                    },
                    Some(chain) => {
                        let layer = if chain.layer(MAIN).is_some() {
                            MAIN.to_string()
                        } else {
                            chain.lanes[0].name.clone()
                        };
                        ChainAction::AddBlock { layer, block, at: None }
                    }
                };
                self.run(ProjectAction::Effects(EffectsAction { owner, action }))
            }
            Err(Unmapped::Unavailable { effect, why }) => {
                self.notes.push(format!("{at}: {effect} unavailable: {why}"));
                Ok(())
            }
            Err(Unmapped::Unknown { effect }) => {
                self.notes.push(format!("{at}: {effect} isn't an effect the template maps"));
                Ok(())
            }
        }
    }

    fn has_fx(&self, id: TrackId) -> bool {
        self.state
            .effects
            .chain(Owner::Track(id))
            .is_some_and(|chain| chain.lanes.iter().any(|layer| !layer.blocks.is_empty()))
    }

    fn add_fxs(&mut self, id: TrackId, list: &[Fx]) -> Result<(), PrepareError> {
        for fx in list {
            self.add_fx(id, fx, fx.on, &|text| text.to_string())?;
        }
        Ok(())
    }

    /// Whether `name` is a trigger (a word trig or trigger).
    fn is_trigger(&self, name: &str) -> bool {
        has_word(name, &self.golden.mix.triggers)
    }

    /// Whether `id` already takes a key on its sidechain (a send into channels
    /// past its first pair), or `id` sends one.
    fn keys(&self, id: TrackId) -> bool {
        self.state
            .routing
            .sends_from(id)
            .any(|s| matches!(s.to, Destination::Track { channels, .. } if channels.start >= 2))
    }

    fn keyed_by(&self, id: TrackId) -> Vec<TrackId> {
        self.state
            .routing
            .receives(id)
            .filter(|s| matches!(s.to, Destination::Track { channels, .. } if channels.start >= 2))
            .map(|s| s.from)
            .collect()
    }

    fn fed_by(&self, id: TrackId) -> Vec<TrackId> {
        self.state
            .routing
            .receives(id)
            .filter(|s| matches!(s.to, Destination::Track { channels, .. } if channels.start < 2))
            .map(|s| s.from)
            .collect()
    }

    /// A track's items as played, mono, at `rate`, from the timeline's start,
    /// each with its gain (and the track's own, if `with_track`).
    fn played(&self, id: TrackId, rate: f64, item_gain: bool) -> Option<Vec<f64>> {
        let mut out: Vec<f64> = Vec::new();
        let mut heard = false;
        for item in self.items(id) {
            let Some(audio) = self.heard.item(item.id) else { continue };
            heard = true;
            let gain = if item_gain { audio_gain(&item) } else { 1.0 };
            let samples = listen::resampled(&audio.mono(), f64::from(audio.rate), rate);
            let start = (item.position * rate).round() as usize;
            if out.len() < start + samples.len() {
                out.resize(start + samples.len(), 0.0);
            }
            for (o, s) in out[start..].iter_mut().zip(samples) {
                *o += s * gain;
            }
        }
        heard.then_some(out)
    }
}

/// The project's generated guide tracks muted, or heard again: the actions
/// (none when they're as asked). What the references' prepared set renders
/// with: old Studio's prepare, its guide muted.
pub fn mute_guide(state: &ProjectState, muted: bool) -> Vec<ProjectAction> {
    crate::guide::generated(state)
        .into_iter()
        .filter(|id| state.mixer.strip(*id).muted != muted)
        .map(|id| {
            ProjectAction::Mixer(MixerAction::SetMute {
                id: StripId::Track(id),
                muted,
            })
        })
        .collect()
}

/// An audio item's own gain.
fn audio_gain(item: &Item) -> f64 {
    audio_item::AudioItem::from_data(&item.data).map_or(1.0, |audio| audio.gain)
}

/// Prepare `state` with `golden`: the actions, to run as one step.
/// `fresh` gives new ids for what's added; `heard` the audio listened to.
pub fn prepare(state: &ProjectState, golden: &Golden, heard: &dyn Heard, fresh: &mut dyn FnMut() -> u64) -> Result<Prepared, PrepareError> {
    prepare_with(state, golden, heard, fresh, guide::Options::default())
}

/// [`prepare`], its guide generated with `guide` (the reference comparison
/// asks for old Studio's placement: `guide::Options::old_placement`).
pub fn prepare_with(
    state: &ProjectState,
    golden: &Golden,
    heard: &dyn Heard,
    fresh: &mut dyn FnMut() -> u64,
    guide: guide::Options,
) -> Result<Prepared, PrepareError> {
    let mut work = Work {
        state: state.clone(),
        actions: Vec::new(),
        notes: Vec::new(),
        fresh,
        golden,
        heard,
        guide,
    };
    let separated = is_separated_record(&work);
    file(&mut work)?;
    parts::organize(&mut work)?;
    mute_own_stems(&mut work)?;
    mute_triggers(&mut work)?;
    // Before the mixing steps, so the bus a new Guide folder brings is
    // there for the chains step (old Studio's buses all came with filing).
    crate::guide::add(&mut work)?;
    if separated {
        work.notes.push("a record and its separation: filed, left unmixed".into());
    } else {
        drum_process(&mut work)?;
        gain_stage(&mut work)?;
        kit_level(&mut work)?;
        golden_kit(&mut work)?;
        drums::samples(&mut work)?;
        vox_fx(&mut work)?;
        key_gates(&mut work)?;
        chains(&mut work)?;
    }
    order_top(&mut work)?;
    let buses: Vec<_> = work
        .tracks()
        .iter()
        .filter(|track| {
            work.golden.buses.iter().any(|bus| bus.name.eq_ignore_ascii_case(&track.name))
                || track.parent.is_some_and(|id| is_bus_track(&work, &work.track(id).name))
        })
        .map(|t| t.id)
        .collect();
    for id in buses {
        if !work.state.mixer.look(id).hidden_in_arrangement {
            work.run(MixerAction::SetShownInArrangement { id, shown: false }.into())?;
        }
    }
    for action in family_colours(&work.state, golden) {
        work.run(action)?;
    }
    // The steps move tracks and move them back (filing puts them in the
    // template's order, the last step in the top level's): the moves made
    // again from where the project starts to where it ends, so a project
    // already prepared gets none.
    let ordered: Vec<(TrackId, Option<TrackId>)> = work.state.tracks.all().iter().map(|t| (t.id, t.parent)).collect();
    let (prepared_state, notes) = (work.state, work.notes);
    let mut redo = Work {
        state: state.clone(),
        actions: Vec::new(),
        notes: Vec::new(),
        fresh: work.fresh,
        golden,
        heard,
        guide,
    };
    for action in work.actions {
        if !matches!(action, ProjectAction::Track(TrackAction::MoveTrack { .. })) {
            redo.run(action)?;
        }
    }
    redo.reorder(&ordered)?;
    debug_assert!(redo.state == prepared_state, "the same project, its moves made again");
    Ok(Prepared {
        actions: redo.actions,
        notes,
    })
}

/// Assign the family's own colour to each strip, including sums and returns
/// added after filing. A "Keys" track in Synths stays with the synths.
pub fn family_colours(state: &ProjectState, golden: &Golden) -> Vec<ProjectAction> {
    let mut actions = Vec::new();
    for track in state.tracks.all() {
        let mut family = None;
        let mut acoustic = false;
        let mut next = Some(track);
        while let Some(node) = next {
            match node.name.as_str() {
                "Drums" | "Percussion" | "Bass" | "Guitars" | "Keys" | "Synths" => family = Some(node.name.as_str()),
                "Electric GTR" | "Electric Guitar" => family = Some("Guitars"),
                "Acoustic" | "Acoustic Guitar" | "AC GTR" | "AG GTR" => {
                    family = Some("Guitars");
                    acoustic = true;
                }
                "Synth" => family = Some("Synths"),
                _ => {}
            }
            next = node.parent.and_then(|id| state.tracks.get(id));
        }
        let color = match family {
            Some(name) => golden.groups.iter().find(|group| group.name == name).and_then(|group| {
                if acoustic && name == "Guitars" {
                    group.groups.iter().find(|child| child.name == "Acoustic")?.color
                } else {
                    group.color
                }
            }),
            None if matches!(
                track.name.as_str(),
                "DRUM BUS" | "PERC BUS" | "BASS BUS" | "GUITAR BUS" | "ELECTRIC BUS" | "ACOUSTIC BUS" | "KEYS BUS"
            ) =>
            {
                golden.buses.iter().find(|bus| bus.name == track.name).and_then(|bus| bus.color)
            }
            None => None,
        };
        if color.is_some() && color != state.mixer.look(track.id).color {
            actions.push(MixerAction::SetColor { id: track.id, color }.into());
        }
    }
    actions
}

/// A mix with its stems and nothing tracked (`is_separated_record`,
/// `apply/mod.rs:718`): at least `at-least` stems, every other track a
/// folder or under the top-level Guide or Reference.
fn is_separated_record(work: &Work) -> bool {
    let rule = &work.golden.mix.separated_record;
    let stem = |name: &str| {
        let lower = name.to_lowercase();
        let base = lower.rsplit_once('.').map_or(lower.as_str(), |(base, _)| base);
        rule.stems
            .iter()
            .any(|cat| base == cat || base.ends_with(&format!("_{cat}")) || base.ends_with(&format!("-{cat}")))
    };
    let tracks = work.tracks();
    let leaves: Vec<&Track> = tracks.iter().filter(|t| !work.is_folder(t.id)).collect();
    let stems = leaves.iter().filter(|t| stem(&t.name)).count();
    stems >= rule.at_least as usize
        && leaves.iter().all(|t| {
            let top = work.path(t.id).first().cloned().unwrap_or_default();
            stem(&t.name)
                || top.eq_ignore_ascii_case("Guide")
                || top.eq_ignore_ascii_case("Reference")
                || is_chart_folder(&top)
                || work
                    .top_of(t.id)
                    .is_some_and(|id| utility::is_folder(&work.state, id) || utility::is_information(&work.state, id))
        })
}

/// The chart's folder (`chart_apply::midi::FOLDER`, Chart; Keyflow as old
/// Studio's `keyflow/scaffold.rs:83` named it): left where it is by filing,
/// and nothing in it mixed (the template's `referenced`), so the chart's
/// MIDI never reaches an instrument: its chord notes (octave 4) are the
/// guide instrument's click notes, and filed anywhere with one they'd
/// sound. Not music of the record either (a separated record is its stems,
/// the Guide, the references and this).
pub const CHART_FOLDERS: [&str; 2] = ["Chart", "Keyflow"];

/// Whether a top-level track called `name` is the chart's folder.
pub fn is_chart_folder(name: &str) -> bool {
    CHART_FOLDERS.iter().any(|folder| folder.eq_ignore_ascii_case(name.trim()))
}

/// 1. Every top-level track filed into the golden template.
pub(crate) fn file(work: &mut Work) -> Result<(), PrepareError> {
    let mut template = work.golden.template()?;
    drums::filing(work, &mut template)?;
    let incoming: Vec<TrackId> = work
        .children(None)
        .into_iter()
        .filter(|id| !is_chart_folder(&work.track(*id).name) && !work.track(*id).name.eq_ignore_ascii_case("references"))
        .filter(|id| !utility::is_folder(&work.state, *id) && !utility::is_information(&work.state, *id))
        .collect();
    let state = work.state.clone();
    let song = Song {
        tracks: &state.tracks,
        mixer: &state.mixer,
        routing: &state.routing,
        effects: &state.effects,
    };
    let organized = track_template::organize(&template, song, &incoming, work.fresh)?;
    let unsorted = organized
        .landings
        .iter()
        .filter(|(_, l)| *l == track_template::Landing::Unsorted)
        .count();
    if unsorted > 0 {
        work.notes.push(format!("{unsorted} tracks matched nothing: in UNSORTED"));
    }
    for change in organized.changes {
        work.run(project_action(change))?;
    }
    for action in utility::gather(&work.state, work.fresh) {
        work.run(action)?;
    }
    Ok(())
}

/// 2. The file's own click (and count, and guide), muted.
fn mute_own_stems(work: &mut Work) -> Result<(), PrepareError> {
    for track in work.tracks() {
        let own = work
            .golden
            .mix
            .muted_stems
            .iter()
            .any(|name| track.name.trim().eq_ignore_ascii_case(name));
        // Its audio, not the generated track of the same name (`has_audio`).
        let audio = work.state.items.on(track.id).any(|item| item.kind == audio_item::KIND);
        if own && !work.is_folder(track.id) && audio {
            work.set_muted(track.id, true)?;
        }
    }
    Ok(())
}

/// 3. Triggers muted and their post-fader sends pre-FX; but not one a gate
///    keys from already (its gate step unmuted it).
fn mute_triggers(work: &mut Work) -> Result<(), PrepareError> {
    for track in work.tracks() {
        if !work.is_trigger(&track.name) || work.keys(track.id) {
            continue;
        }
        work.set_muted(track.id, true)?;
        let sends: Vec<SendId> = work
            .state
            .routing
            .sends_from(track.id)
            .filter(|s| s.tap == Tap::PostFader)
            .map(|s| s.id)
            .collect();
        for id in sends {
            work.run(ProjectAction::Routing(RoutingAction::SetSendTap { id, tap: Tap::PreFx }))?;
        }
    }
    Ok(())
}

fn drums(work: &Work) -> Option<TrackId> {
    work.top_named(&["drums"]).filter(|id| work.is_folder(*id))
}

/// A folder of returns, each muted and fed by every one of `feeds`.
fn bank(work: &mut Work, parent: TrackId, returns: &[Return], feeds: &[TrackId]) -> Result<(), PrepareError> {
    for each in returns {
        let id = work.add(&each.name, parent)?;
        work.add_fxs(id, &each.fx)?;
        work.set_muted(id, true)?;
        for from in feeds {
            work.send(*from, id, Tap::PostFader, Channels::STEREO)?;
        }
    }
    Ok(())
}

/// 4a. The kit's parallel chains: Process at the end of Drums.
fn drum_process(work: &mut Work) -> Result<(), PrepareError> {
    let process = &work.golden.mix.process;
    let Some(drums) = drums(work) else { return Ok(()) };
    if work.tracks().iter().any(|t| t.name.trim().eq_ignore_ascii_case(&process.folder)) {
        return Ok(());
    }
    let (process, pieces) = (process.clone(), work.children(Some(drums)));
    let folder = work.add(&process.folder, drums)?;
    let compress = work.add(&process.compress.folder, folder)?;
    bank(work, compress, &process.compress.returns, &pieces)?;
    let fx = work.add(&process.fx.folder, folder)?;
    bank(work, fx, &process.fx.returns, &pieces)?;
    let verb = work.add(&process.fx.verb.folder, fx)?;
    bank(work, verb, &process.fx.verb.returns, &pieces)
}

/// A recorded track's role for gain staging, by its path (`gain_stage::role`,
/// `gain_stage.rs:80`), as the file names its targets.
fn role(path: &[String], work: &Work) -> Option<&'static str> {
    let lower: Vec<String> = path.iter().map(|p| p.trim().to_lowercase()).collect();
    let name = lower.last()?;
    let w: Vec<String> = words(name).collect();
    let has = |word: &str| w.iter().any(|x| x == word);
    let under = |what: &str| lower.iter().any(|p| p.contains(what));
    if under(&work.golden.mix.process.folder.to_lowercase()) || work.is_trigger(name) || under("references") {
        return None;
    }
    if has("di") {
        return (under("bass") && !under("guitar")).then_some("bass-di");
    }
    if !under("drum") && !under("kit") {
        return None;
    }
    let tom = w
        .iter()
        .any(|x| x == "tom" || x == "toms" || x.strip_prefix('t').is_some_and(|n| n.parse::<u8>().is_ok()));
    Some(if under("kick") || has("kick") {
        if has("sub") {
            "kick-sub"
        } else if has("out") {
            "kick-out"
        } else {
            "kick-in"
        }
    } else if under("snare") || has("snare") {
        if has("bottom") || has("bot") { "snare-bottom" } else { "snare-top" }
    } else if tom || under("tom") {
        "tom"
    } else if has("hat") || has("hats") || has("hh") || name.contains("hi hat") {
        "hi-hat"
    } else if has("ride") {
        "ride"
    } else if has("room") || has("rooms") || under("room") {
        "room"
    } else if has("oh") || has("ohs") || name.contains("overhead") || under("cymbal") {
        "overheads"
    } else {
        return None;
    })
}

/// The switched-on effect `id` plays through that answers to how loud it's
/// fed, if any: its own, or for a bass one on a folder it's in (a kit's
/// folders have the template's gates, set for the staged level). It was set
/// for the level it gets now, so more gain before it is another sound: an
/// amp driven 10 dB harder. Only an EQ with no moving band surely doesn't
/// care; an effect that isn't known counts as one that does.
fn level_sensitive(work: &Work, id: TrackId, folders: bool) -> Option<String> {
    let parent = |id: &TrackId| work.track(*id).parent.filter(|_| folders);
    let still = |block: &signal::Block| {
        matches!(&block.kind, signal::BlockKind::Signal(name) if name == "eq")
            && !block.params.iter().any(|(key, value)| key.starts_with("dynrange") && *value != 0.0)
    };
    std::iter::successors(Some(id), parent)
        .filter_map(|id| work.state.effects.chain(Owner::Track(id)))
        .flat_map(|chain| chain.lanes.iter().flat_map(|layer| &layer.blocks))
        .find(|block| !block.bypass && !block.unloaded && !still(block))
        .map(|block| {
            if block.name.is_empty() {
                block.kind.to_string()
            } else {
                block.name.clone()
            }
        })
}

/// 4b. Each recorded drum and bass DI at the reference kit's level, as its
/// items' gain; its fader to 0 dB; a last word L or R panned; toms spread.
/// One that plays through an effect set for its level ([`level_sensitive`])
/// keeps its gain and its fader.
fn gain_stage(work: &mut Work) -> Result<(), PrepareError> {
    let staging = work.golden.mix.gain_staging.clone();
    let mut toms = Vec::new();
    for track in work.tracks() {
        if work.is_folder(track.id) {
            continue;
        }
        let path = work.path(track.id);
        let Some(role) = role(&path, work) else { continue };
        let target = staging.target(role).expect("every role has a target in the file");
        let mut points = Vec::new();
        let mut step = 0.0;
        for item in work.items(track.id) {
            if let Some(audio) = work.heard.item(item.id) {
                step = f64::from(staging.block) / f64::from(audio.rate);
                points.extend(audio.peaks(staging.block));
            }
        }
        let Some(level) = listen::level(&points, step, &staging) else {
            work.notes.push(format!("{}: silent, not staged", path.join("/")));
            continue;
        };
        if let Some(effect) = level_sensitive(work, track.id, role == "bass-di") {
            work.notes
                .push(format!("{}: {role} left at {level:.2} dB, {effect} is set for it", path.join("/")));
        } else {
            let gain_db = (target - level).clamp(-staging.most_db, staging.most_db);
            let gain = db_to_gain(gain_db);
            work.notes
                .push(format!("{}: {role} heard at {level:.2} dB, items {gain_db:+.2} dB", path.join("/")));
            for item in work.state.items.on(track.id).cloned().collect::<Vec<_>>() {
                if (audio_gain(&item) - gain).abs() > 0.0 {
                    let action = AudioItemAction::SetItemGain { id: item.id, gain }.to_item_action(&work.state.items);
                    match action {
                        Ok(action) => work.run(ProjectAction::Item(action))?,
                        Err(why) => work.notes.push(format!("{}: its item's gain can't be set: {why}", path.join("/"))),
                    }
                }
            }
            work.set_gain(track.id, 1.0)?;
        }
        let side = track.name.split_whitespace().last().map(str::to_lowercase);
        match side.as_deref() {
            Some("l" | "left") => work.set_pan(track.id, -1.0)?,
            Some("r" | "right") => work.set_pan(track.id, 1.0)?,
            _ => {}
        }
        if role == "tom" {
            toms.push(track.id);
        }
    }
    let n = toms.len();
    for (i, id) in toms.into_iter().enumerate() {
        let pan = if n == 1 {
            0.0
        } else {
            -staging.tom_spread + 2.0 * staging.tom_spread * i as f64 / (n - 1) as f64
        };
        work.set_pan(id, pan)?;
    }
    Ok(())
}

/// What a folder puts out, mono tracks at their pan as stereo (centre:
/// both sides whole, as old Studio's renders and the rewrite's mixer): each
/// track heard (not muted, nor anything it's in below `folder`, its parent
/// send on), its items' and faders' gains.
fn folder_render(work: &Work, folder: TrackId, rate: f64) -> (Vec<f32>, Vec<f32>) {
    let (mut left, mut right): (Vec<f64>, Vec<f64>) = (Vec::new(), Vec::new());
    for id in work.descendants(folder) {
        if work.is_folder(id) {
            continue;
        }
        let mut gain = 1.0;
        let mut at = Some(id);
        let mut heard = true;
        while let Some(track) = at.filter(|t| *t != folder) {
            let strip = work.state.mixer.strip(track);
            heard &= !strip.muted && work.state.routing.parent_send(track);
            gain *= strip.gain;
            at = work.track(track).parent;
        }
        if !heard {
            continue;
        }
        let Some(samples) = work.played(id, rate, true) else { continue };
        let pan = work.state.mixer.strip(id).pan;
        let (l, r) = ((1.0 - pan).min(1.0), (1.0 + pan).min(1.0));
        if left.len() < samples.len() {
            left.resize(samples.len(), 0.0);
            right.resize(samples.len(), 0.0);
        }
        for (n, s) in samples.iter().enumerate() {
            left[n] += s * gain * l;
            right[n] += s * gain * r;
        }
    }
    (
        left.into_iter().map(|s| s as f32).collect(),
        right.into_iter().map(|s| s as f32).collect(),
    )
}

/// 4c. The kit at its reference: the Drums folder's fader so its loudest
/// short-term loudness reads `lufs`; the folder unmuted.
fn kit_level(work: &mut Work) -> Result<(), PrepareError> {
    let Some(drums) = drums(work) else { return Ok(()) };
    let loudness = work.golden.mix.kit_loudness.clone();
    const RATE: f64 = 48_000.0;
    let (left, right) = folder_render(work, drums, RATE);
    let block = (loudness.step_ms / 2.0 / 1000.0 * RATE).round() as usize;
    let Some(loudest) = listen::short_term_max(&listen::block_energies(&left, &right, RATE, block), &loudness) else {
        work.notes.push("Drums: silent, its level left".into());
        return Ok(());
    };
    let fader = (loudness.lufs - loudest).clamp(-loudness.most_db, loudness.most_db);
    work.notes
        .push(format!("Drums: loudest {loudest:.2} LUFS short-term, fader {fader:+.2} dB"));
    work.set_gain(drums, db_to_gain(fader))?;
    work.set_muted(drums, false)
}

/// 4d. The golden kit: each piece's mics in a Sum with a Sample after the
/// triggers, its one-note track and verb bank fed by the Sum.
fn golden_kit(work: &mut Work) -> Result<(), PrepareError> {
    let Some(drums) = work.top_named(&["drums", "drum kit"]).filter(|id| work.is_folder(*id)) else {
        return Ok(());
    };
    let kit = work.golden.mix.kit.clone();
    for piece in &kit.pieces {
        let Some(at) = work
            .descendants(drums)
            .into_iter()
            .find(|id| work.track(*id).name.trim().eq_ignore_ascii_case(&piece.name) && work.is_folder(*id))
        else {
            continue;
        };
        if work.child_named(at, &kit.sum).is_some() {
            continue;
        }
        let mics = work.children(Some(at));
        let sum = work.add(&kit.sum, at)?;
        for mic in &mics {
            work.move_into(*mic, sum)?;
        }
        let is_sample = drums::layer;
        if !mics.iter().any(|m| is_sample(&work.track(*m).name)) {
            let sample = work.add(&kit.sample, sum)?;
            // After the last trigger.
            if let Some(last) = mics.iter().rposition(|m| work.is_trigger(&work.track(*m).name)) {
                let mut order: Vec<(TrackId, Option<TrackId>)> = work
                    .tracks()
                    .iter()
                    .map(|t| (t.id, t.parent))
                    .filter(|(t, _)| *t != sample)
                    .collect();
                let after = order
                    .iter()
                    .rposition(|(t, _)| *t == mics[last] || work.state.tracks.is_within(*t, mics[last]))
                    .expect("there");
                order.insert(after + 1, (sample, Some(sum)));
                work.reorder(&order)?;
            }
        }
        let sources: Vec<TrackId> = mics
            .iter()
            .copied()
            .filter(|m| {
                !work.is_folder(*m)
                    && !work.is_trigger(&work.track(*m).name)
                    && !is_sample(&work.track(*m).name)
                    && !is_one_note(&work.track(*m).name)
            })
            .collect();
        let note_parent = if piece.one_note.beside_sum { at } else { sum };
        let note = work.add(&piece.one_note.name, note_parent)?;
        if piece.one_note.fed_by == "sum" {
            work.send(sum, note, Tap::PostFader, Channels::STEREO)?;
        } else {
            for source in &sources {
                work.send(*source, note, Tap::PostFader, Channels::STEREO)?;
            }
        }
        let verb = work.add("Verb", at)?;
        for (n, name) in piece.verb.iter().enumerate() {
            let id = work.add(name, verb)?;
            work.send(sum, id, Tap::PostFader, Channels::STEREO)?;
            if n > 0 {
                work.set_muted(id, true)?;
            }
        }
    }
    Ok(())
}

fn is_one_note(name: &str) -> bool {
    let name = name.trim();
    name.eq_ignore_ascii_case("fund") || name.eq_ignore_ascii_case("sub")
}

/// 4e. The vocal returns, at the end of the top-level Vocals, fed by every
/// lead.
fn vox_fx(work: &mut Work) -> Result<(), PrepareError> {
    let spec = work.golden.mix.vox_fx.clone();
    let Some(vocals) = work.top_named(&["vocals"]).filter(|id| work.is_folder(*id)) else {
        return Ok(());
    };
    if work.child_named(vocals, &spec.folder).is_some() {
        return Ok(());
    }
    let leads: Vec<TrackId> = work
        .children(Some(vocals))
        .into_iter()
        .filter(|id| !work.track(*id).name.to_uppercase().starts_with("VOX "))
        .collect();
    let folder = work.add(&spec.folder, vocals)?;
    for bank in &spec.banks {
        let parent = match &bank.folder {
            Some(name) => work.add(name, folder)?,
            None => folder,
        };
        for name in &bank.returns {
            let id = work.add(name, parent)?;
            for lead in &leads {
                work.send(*lead, id, Tap::PostFader, Channels::STEREO)?;
            }
            let start = spec
                .start
                .iter()
                .find(|s| bank.folder.as_deref() == Some(s.folder.as_str()) && s.name == *name);
            match start {
                Some(start) => work.set_gain(id, db_to_gain(start.level_db))?,
                None => {
                    work.set_gain(id, db_to_gain(spec.quiet_db))?;
                    work.set_muted(id, true)?;
                }
            }
        }
    }
    Ok(())
}

/// 4f. Each piece's gate keyed by its triggers: each trigger unmuted, its
/// parent send off, a pre-FX send from it into the piece's (and its one-note
/// tracks') sidechain.
fn key_gates(work: &mut Work) -> Result<(), PrepareError> {
    let Some(drums) = drums(work) else { return Ok(()) };
    let gates = work.golden.mix.gates.clone();
    let sum = work.golden.mix.kit.sum.clone();
    let key = Channels {
        start: gates.key_start,
        count: gates.key_count,
    };
    let pieces: Vec<TrackId> = work
        .descendants(drums)
        .into_iter()
        .filter(|id| {
            work.is_folder(*id) && !work.is_trigger(&work.track(*id).name) && !work.track(*id).name.trim().eq_ignore_ascii_case(&sum)
        })
        .collect();
    for piece in pieces {
        let sum_of = work.child_named(piece, &sum);
        let near: Vec<TrackId> = work
            .children(Some(piece))
            .into_iter()
            .chain(sum_of.map(|s| work.children(Some(s))).unwrap_or_default())
            .collect();
        let triggers: Vec<TrackId> = near.iter().copied().filter(|id| work.is_trigger(&work.track(*id).name)).collect();
        let notes: Vec<TrackId> = near
            .iter()
            .copied()
            .filter(|id| !work.is_folder(*id) && is_one_note(&work.track(*id).name))
            .collect();
        for trigger in triggers {
            if work.keys(trigger) {
                continue;
            }
            work.set_muted(trigger, false)?;
            for child in work.children(Some(trigger)) {
                work.set_muted(child, false)?;
            }
            work.set_parent_send(trigger, false)?;
            for to in std::iter::once(piece).chain(notes.iter().copied()) {
                work.send(trigger, to, Tap::PreFx, key)?;
            }
        }
    }
    Ok(())
}

/// The piece a track is under (the nearest folder not called Sum), lower case.
fn piece_of(work: &Work, id: TrackId) -> String {
    let sum = work.golden.mix.kit.sum.to_lowercase();
    work.path(id)
        .iter()
        .rev()
        .skip(1)
        .find(|p| p.trim().to_lowercase() != sum)
        .map(|p| p.trim().to_lowercase())
        .unwrap_or_default()
}

/// The gate threshold from `keys`' triggers (them, or what's in them).
fn threshold(work: &Work, keys: &[TrackId]) -> Option<f64> {
    let gates = &work.golden.mix.gates;
    let staging = &work.golden.mix.gain_staging;
    let mut levels = Vec::new();
    for track in work
        .tracks()
        .iter()
        .filter(|t| !work.is_folder(t.id) && (keys.contains(&t.id) || t.parent.is_some_and(|p| keys.contains(&p))))
    {
        let mut points = Vec::new();
        let mut step = 0.0;
        for item in work.items(track.id) {
            if let Some(audio) = work.heard.item(item.id) {
                step = f64::from(staging.block) / f64::from(audio.rate);
                let gain = audio_gain(&item);
                points.extend(audio.peaks(staging.block).into_iter().map(|p| p * gain));
            }
        }
        if let Some(hits) = listen::level(&points, step, staging) {
            levels.push((hits, listen::floor_db(&points, gates.floor_percentile)));
        }
    }
    listen::gate_threshold(&levels, gates)
}

/// A one-note track's fundamental: from its key's hits, over what feeds it.
fn fundamental_of(work: &Work, trigger: TrackId, feeds: &[TrackId], low: f64, high: f64) -> Option<f64> {
    let found = &work.golden.mix.one_note.fundamental;
    let items: Vec<(f64, Vec<f64>, f64)> = work
        .items(trigger)
        .iter()
        .filter_map(|item| {
            let audio = work.heard.item(item.id)?;
            Some((
                item.position,
                listen::resampled(&audio.mono(), f64::from(audio.rate), found.rate),
                audio_gain(item),
            ))
        })
        .collect();
    let hits = listen::hits(&items, found.rate, found);
    let sources: Vec<Vec<f64>> = feeds
        .iter()
        .filter_map(|id| {
            let strip = work.state.mixer.strip(*id);
            let sign = if strip.inverted { -1.0 } else { 1.0 };
            Some(
                work.played(*id, found.rate, true)?
                    .into_iter()
                    .map(|s| s * strip.gain * sign)
                    .collect(),
            )
        })
        .collect();
    listen::fundamental(&hits, &sources, low, high, found)
}

fn is_bus_track(work: &Work, name: &str) -> bool {
    let lower = name.trim().to_lowercase();
    work.golden
        .buses
        .iter()
        .any(|b| b.name.eq_ignore_ascii_case(name.trim()) || b.aliases.iter().any(|a| a.eq_ignore_ascii_case(name.trim())))
        || lower.ends_with(" bus")
        || lower == "bus"
        || lower.contains("headphone")
}

/// 4g. The chains: every track with none gets its own.
fn chains(work: &mut Work) -> Result<(), PrepareError> {
    let mix = work.golden.mix.clone();
    let process = mix.process.folder.to_lowercase();
    for track in work.tracks() {
        let id = track.id;
        let path: Vec<String> = work.path(id).iter().map(|p| p.trim().to_lowercase()).collect();
        let name = path.last().cloned().unwrap_or_default();
        let folder = work.is_folder(id);
        // A drum piece's own returns are set every time: their reverb and fader.
        if let [.., piece, verb, ret] = path.as_slice()
            && verb == "verb"
            && !path.contains(&process)
            && let Some(each) = mix
                .drum_returns
                .iter()
                .find(|r| r.piece.as_deref() == Some(piece.as_str()) && r.name == *ret)
        {
            if !work.has_fx(id) {
                work.add_fxs(id, &each.fx)?;
            }
            if let Some(db) = each.fader_db {
                work.set_gain(id, db_to_gain(db))?;
            }
            continue;
        }
        if work.has_fx(id) {
            continue;
        }
        if !folder && is_one_note(&name) {
            one_note(work, id, &piece_of(work, id))?;
            continue;
        }
        let keys = work.keyed_by(id);
        if !keys.is_empty() {
            let gate = if name == "snare" { &mix.gates.snare } else { &mix.gates.other };
            let threshold = threshold(work, &keys);
            let mut fx = gate.clone();
            fx.set.push((
                "Threshold".into(),
                format!("{:.1} dB", threshold.unwrap_or(mix.gates.default_threshold_db)),
            ));
            work.add_fx(id, &fx, threshold.is_some(), &|text| text.to_string())?;
            work.add_fxs(id, &mix.chains.tone)?;
            continue;
        }
        if path.len() >= 2 && !path.contains(&process) {
            let parent = &path[path.len() - 2];
            if let Some(each) = mix
                .returns
                .iter()
                .find(|r| r.folder.as_deref() == Some(parent.as_str()) && r.name == name)
            {
                work.add_fxs(id, &each.fx)?;
                continue;
            }
        }
        if path.contains(&process) {
            continue;
        }
        let referenced = path.iter().any(|p| mix.chains.referenced.contains(p));
        let group = folder && !referenced && path.len() <= 2 && !work.is_trigger(&name) && !mix.chains.not_groups.contains(&name);
        if is_bus_track(work, &track.name) || group {
            work.add_fxs(id, &mix.chains.bus)?;
            continue;
        }
        if !folder && !referenced && !work.is_trigger(&name) && work.has_items(id) {
            let stereo = path.iter().any(|p| p == "vocals")
                && work
                    .items(id)
                    .iter()
                    .all(|item| work.heard.item(item.id).is_some_and(|a| a.channels() == 2))
                && !work.items(id).is_empty();
            if stereo {
                let mic = mix.chains.mic.clone();
                work.add_fxs(id, std::slice::from_ref(&mic))?;
            }
            work.add_fxs(id, &mix.chains.tone)?;
        }
    }
    Ok(())
}

/// A one-note track's chain: a band-pass at the drum's fundamental, gated
/// by its trigger, at its fader; or the same four bypassed when either
/// can't be found.
fn one_note(work: &mut Work, id: TrackId, piece: &str) -> Result<(), PrepareError> {
    let spec = work.golden.mix.one_note.clone();
    let name = work.track(id).name.trim().to_lowercase();
    let kind = if name == "sub" || piece.contains("kick") {
        "kick"
    } else if piece.contains("snare") {
        "snare"
    } else {
        "tom"
    };
    let range = spec
        .ranges
        .iter()
        .find(|r| r.piece == kind)
        .expect("the file has a range for each piece");
    let keys = work.keyed_by(id);
    let mut feeds = Vec::new();
    for feed in work.fed_by(id) {
        if work.is_folder(feed) {
            feeds.extend(
                work.children(Some(feed))
                    .into_iter()
                    .filter(|c| !work.is_folder(*c) && !work.is_trigger(&work.track(*c).name) && !is_one_note(&work.track(*c).name)),
            );
        } else {
            feeds.push(feed);
        }
    }
    let hz = keys
        .first()
        .and_then(|trigger| fundamental_of(work, *trigger, &feeds, range.low, range.high));
    let threshold = threshold(work, &keys);
    let (Some(hz), Some(threshold)) = (hz, threshold) else {
        work.notes.push(format!(
            "{}: no fundamental or threshold found, its chain bypassed",
            work.path(id).join("/")
        ));
        for fx in &spec.fx {
            work.add_fx(
                id,
                &Fx {
                    set: Vec::new(),
                    rest_off: None,
                    ..fx.clone()
                },
                false,
                &|text| text.to_string(),
            )?;
        }
        return Ok(());
    };
    work.notes.push(format!(
        "{}: fundamental {hz:.1} Hz, gate {threshold:.1} dB",
        work.path(id).join("/")
    ));
    let (q, release) = (range.q.clone(), range.release.clone());
    let filled = move |text: &str| {
        text.replace("{hz}", &format!("{hz:.1}"))
            .replace("{q}", &q)
            .replace("{threshold}", &format!("{threshold:.1}"))
            .replace("{release}", &release)
    };
    for fx in &spec.fx {
        let on = fx.on && (fx.on_for.is_empty() || fx.on_for.iter().any(|p| p == kind));
        work.add_fx(id, fx, on, &filled)?;
    }
    work.set_gain(id, db_to_gain(spec.fader_db))
}

/// 5. The top level in the template's order: `first`, the instruments,
///    `last`; anything else after the instruments, as it was.
fn order_top(work: &mut Work) -> Result<(), PrepareError> {
    let order = work.golden.mix.order.clone();
    let rank = |name: &str| -> (usize, usize) {
        let at = |list: &[String]| list.iter().position(|n| n.eq_ignore_ascii_case(name.trim()));
        if let Some(n) = at(&order.first) {
            (0, n)
        } else if let Some(n) = at(&order.instruments) {
            (1, n)
        } else if let Some(n) = at(&order.last) {
            (3, n)
        } else {
            (2, 0)
        }
    };
    let mut tops = work.children(None);
    tops.sort_by_key(|id| rank(&work.track(*id).name));
    let mut wanted: Vec<(TrackId, Option<TrackId>)> = Vec::new();
    for top in tops {
        wanted.push((top, None));
        for inside in work
            .tracks()
            .iter()
            .filter(|t| t.id != top && work.state.tracks.is_within(t.id, top))
        {
            wanted.push((inside.id, inside.parent));
        }
    }
    work.reorder(&wanted)
}

#[cfg(test)]
mod tests;
