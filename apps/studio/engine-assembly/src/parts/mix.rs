//! The live graph's own state: the mix that follows the project, its live inputs and outputs, and how it's wired.
//!
//! Part of [`Engine`]: moved out of `lib.rs` as it was (see the crate's
//! README for what goes where).

#[allow(unused_imports)]
use crate::*;
mod document;
pub(crate) mod monitor;
#[allow(unused_imports)]
use account::Accounts as _;
use effect_making::LivePatches as _;
use plugin_host::TimelineFeed as _;
#[allow(unused_imports)]
use room::RoomStore as _;
#[allow(unused_imports)]
use session::SessionHost as _;
#[allow(unused_imports)]
use set_playback::SetPlayback as _;

/// What a hosted plug-in says of itself, asked with the mix let go.
pub(crate) struct PluginSays {
    /// In frames.
    pub(crate) latency: u32,
    /// It plays its timeline's notes itself.
    pub(crate) claims: bool,
    /// It crashed: nothing is heard of it any more.
    pub(crate) crashed: bool,
}

/// Already comped audio waiting for a turn. Replaced under the mix lock
/// by every new follow, so an edit can never be overwritten by an old job.
#[derive(Default)]
pub(crate) struct Remaining {
    pub(crate) pending: BTreeMap<TrackId, Vec<item::Item>>,
    complete: std::collections::BTreeSet<TrackId>,
    song: Option<(tempo_map::TempoMap, timebase::Timebases, item::ItemEnvelopes)>,
}

impl Remaining {
    fn next(&self, at: f64) -> Option<TrackId> {
        // Start with the track whose first uncovered piece is soonest.
        self.pending
            .iter()
            .map(|(track, items)| {
                let due = items
                    .iter()
                    .filter(|i| i.position >= at + 2.)
                    .map(|i| i.position)
                    .fold(f64::INFINITY, f64::min);
                (*track, due)
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|pair| pair.0)
    }
}

impl Mix {
    /// One track per turn so a new Play or Seek can take the lock next.
    pub(crate) fn next_audio(&mut self) -> bool {
        let Some(at) = self.opening_at else { return false };
        let Some(track) = self.remaining.next(at) else {
            self.opening_at = None;
            self.remaining = Remaining::default();
            return false;
        };
        self.remaining.complete.insert(track);
        if let Some(items) = self.remaining.pending.remove(&track)
            && let Some(player) = self.players.get(&(track, audio_item::KIND))
            && let Some((tempo, timebases, envelopes)) = &self.remaining.song
        {
            player.follow(
                &items.iter().collect::<Vec<_>>(),
                &Song {
                    tempo,
                    timebases,
                    envelopes,
                },
            );
            if let Some((start, _)) = self.looping {
                player.land_loop(start);
            }
        }
        true
    }

    pub(crate) fn prioritize(&mut self, seconds: f64, store: &media_store::FileStore) {
        let mut urgent = std::collections::HashSet::new();
        let Some(previous) = self.opening_at else { return };
        if previous == seconds {
            return;
        }
        self.opening_at = Some(seconds);
        let Some((tempo, timebases, envelopes)) = &self.remaining.song else {
            return;
        };
        let song = Song {
            tempo,
            timebases,
            envelopes,
        };
        for (track, items) in &self.remaining.pending {
            if let Some(player) = self.players.get(&(*track, audio_item::KIND)) {
                let near: Vec<_> = items.iter().filter(|i| opening_audio(i.position, i.length, seconds)).collect();
                urgent.extend(
                    near.iter()
                        .filter_map(|item| audio_item::AudioItem::from_data(&item.data))
                        .map(|audio| audio.source),
                );
                player.follow(&near, &song);
            }
        }
        store.prefer(&urgent);
    }
}

/// The graph, and the processors in it by what each is for.
pub(crate) struct Mix {
    /// Told which inputs are armed.
    pub(crate) recorder: Arc<recorder::Recorder>,
    pub(crate) resident: Option<realtime_thread::resident::Budget>,
    /// The song is on another machine, whose mix it is: none here.
    pub(crate) elsewhere: bool,
    pub(crate) transport_clock: transport_engine::TransportController,
    pub(crate) previous: Option<Box<document::Last>>,
    /// While a song opens for a window: where its audio is given from
    /// first, till its players have the rest.
    pub(crate) opening_at: Option<f64>,
    /// How many songs opened so: what's left of one isn't the next one's.
    pub(crate) opening: u64,
    pub(crate) remaining: Remaining,
    pub(crate) preparing: Option<super::prepare::Loader>,
    pub(crate) discovered: bool,
    pub(crate) graph: GraphController,
    /// Tracks' MIDI inputs: the taps made, and the ports they read.
    pub(crate) live: Live,
    /// Leading over MIDI: where to, and the clock node's ends once made.
    pub(crate) lead: Lead,
    pub(crate) kinds: std::sync::Arc<ItemKinds>,
    pub(crate) anticipated: Option<Box<document::Anticipated>>,
    /// The graph as last applied (`project-graph`'s description), and the
    /// node each role is.
    pub(crate) applied: Description<Role>,
    pub(crate) nodes: BTreeMap<Role, NodeId>,
    /// The master's fader, into the outlet.
    pub(crate) master: Fader,
    /// Whether each item's data plays (`ItemKinds::plays` reads it whole),
    /// by its shared map: worked out once a map (a setlist's songs, made
    /// ready, ahead), the copy kept so the address stays its own.
    pub(crate) checked: std::collections::HashMap<usize, (String, item::KindData, bool)>,
    /// Silent while the transport follows an outside player over MIDI:
    /// it plays the sound, Studio the lights (the transport link's follow).
    pub(crate) following: bool,
    /// How songs are heard: [`setlist::Hearing::Reference`] is reference
    /// mode, a playback session: the graph made of each song's references
    /// alone with no effect on anything (`reference_playback::reference_playback`),
    /// the click silent. The engine's, never a song's.
    pub(crate) hearing: setlist::Hearing,
    /// [`Mix::hearing`], for whoever reads it without the mix's lock (the
    /// window, every frame): that lock is held while the mix follows an
    /// edit, which may open media.
    pub(crate) hearing_now: Arc<Mutex<setlist::Hearing>>,
    /// The mix against its reference: with it on, the graph follows
    /// `reference_compare::heard`, the reference alone. The engine's, never
    /// a song's.
    pub(crate) compared: reference_compare::Compared,
    /// Whether the song goes through its mastering section, and how.
    pub(crate) mastering: super::mastering::Mastered,
    /// [`Mix::compared`], for whoever reads it without the mix's lock.
    pub(crate) compared_now: Arc<Mutex<reference_compare::Compared>>,
    /// Another app on this computer plays the song's sound: nothing of it is
    /// made here ([`crate::Config::heard_beside`]).
    pub(crate) heard_beside: bool,
    /// The project last followed in reference mode, and what was heard of
    /// it: made again only when the project changes.
    pub(crate) heard: Option<(ProjectState, Option<Arc<ProjectState>>)>,
    /// The piano the song's chart is played on, if it is: a track of its
    /// own in what's heard, never in the project.
    pub(crate) chart_piano: Option<chart_playback::ChartPiano>,
    /// The clips launched from the song's grid (`parts::clips`).
    pub(crate) clips: clip_launch::Launcher,
    /// The items an editor has heard alone; none: all.
    pub(crate) alone: Vec<item::ItemId>,
    /// The notes held by hand while they're edited.
    pub(crate) held: super::audition::Held,
    /// On while the transport follows an outside player (any source): its
    /// play rate is a correction, so the audio players keep pitch at it.
    /// A person's own play rate moves pitch with speed, or stretches when
    /// the transport preserves pitch.
    pub(crate) keep_pitch: audio_item_player::KeepPitch,
    /// A set's tempo was nudged: another speed isn't heard as pitch.
    pub(crate) nudged: bool,
    /// The stems a set mutes and trims, over the open song's own mix
    /// ([`strip_fader::Settings::live`]).
    pub(crate) stems: Vec<setlist::StemMix>,
    /// Hears takes and plays them tuned: the audio players', and the
    /// mixdown's copies'.
    pub(crate) tuner: TunerRef,
    /// The transport chases a leader over the show link (`Engine::chase`):
    /// its rate is a correction, kept from pitch as a followed clock's is.
    pub(crate) chasing: bool,
    /// The reference monitor (this device's setting): in reference mode,
    /// heard or silent, and on which output pair.
    pub(crate) monitor: audio_device::ReferenceMonitor,
    /// The click, on the project's tempo map.
    pub(crate) metronome: metronome::MetronomeController,
    pub(crate) faders: BTreeMap<TrackId, Fader>,
    /// Each track's pre-FX volume and pan, while it has an envelope on one.
    pub(crate) pre_faders: BTreeMap<TrackId, Fader>,
    /// Each trimmed track's trim (a fader of its own at the centre: one
    /// gain both sides, ramped as a fader is).
    pub(crate) trims: BTreeMap<TrackId, Fader>,
    pub(crate) phases: BTreeMap<project_graph::PhaseRun, effect_slot::phase::Controller>,
    /// Each send's level and pan, applied (a fader of its own).
    pub(crate) sends: BTreeMap<routing::SendId, Fader>,
    /// Every strip's meter, as readers read them.
    pub(crate) meters: Meters,
    pub(crate) players: BTreeMap<(TrackId, &'static str), Box<dyn ItemPlayer>>,
    /// A setlist's songs' players made ready, parked (not run): by song
    /// (its folder), each track's and kind's node and follower, following
    /// that song's items. Going to a song takes its set in whole, the song
    /// left's set goes back here, so nothing is made or followed again on
    /// a switch. Lighting players aren't among them (they share one source:
    /// `parked_lights`).
    pub(crate) ready: BTreeMap<std::path::PathBuf, Players>,
    /// Lighting players of tracks the song open has no lighting on, kept
    /// parked rather than removed (making one starts its tick thread).
    pub(crate) parked_lights: BTreeMap<TrackId, (NodeId, Box<dyn ItemPlayer>)>,
    /// The song coming in, as the setlist goes to it: the next follow
    /// takes its players from `ready`.
    pub(crate) coming: Option<std::path::PathBuf>,
    /// The song open, its players kept ready when it's left.
    pub(crate) open_song: Option<std::path::PathBuf>,
    /// What the lighting stage was last made of (patch, fixtures, show).
    /// The stage of a song rolled into, made while the one before plays out.
    pub(crate) lit_next: Option<LitNext>,
    pub(crate) lit_from: Option<(patch::Patch, fixture::FixtureLibrary, show::ShowDocument)>,
    /// The effect library the stage lays under the show's own effects
    /// ([`Engine::open_effect_library`]), and how many times it has
    /// changed: the stage is made again when that isn't what it was made at.
    pub(crate) effect_library: Option<Arc<Traced<effect_library_folder::FolderLibrary>>>,
    pub(crate) effects_changed: u64,
    pub(crate) lit_at: u64,
    /// The folder of the song open (`Engine::media_in`), and its analysis
    /// as last read from beside it: what per-frame effects hear.
    pub(crate) song_folder: Option<std::path::PathBuf>,
    pub(crate) kept_analysis: crate::song_analysis::KeptAnalysis,
    /// The setlist's songs whose lights are built ahead: built again when
    /// the effect library changes what they play.
    pub(crate) cooked_ahead: Option<super::setlists::Cooking>,
    /// The players just swapped in: they follow their song already, so the
    /// follow that swapped them doesn't send them anything again.
    pub(crate) swapped: std::collections::BTreeSet<(TrackId, &'static str)>,
    /// A song came in: the next commit is held, released with the locate
    /// that lands it (`GraphController::commit_held`, `release_at`), so the
    /// graph, its players and the playhead change on one block.
    pub(crate) switching: bool,
    /// The nodes ending what MIDI sources that left had sounding, each with
    /// whether it has: taken away at the change after.
    pub(crate) letting_go: Vec<(NodeId, Arc<std::sync::atomic::AtomicBool>)>,
    /// The set rolls on into the song open now while the one before plays
    /// out: the faders they share stay where that one has them until it
    /// has ended ([`Mix::levels_land`]).
    pub(crate) levels_wait: bool,
    /// The effects whose plug-in crashed as it was made and was made once
    /// more ([`Mix::make_crashed_again`]).
    pub(crate) tried_again: std::collections::BTreeSet<Effect>,
    /// What the song playing out still uses, let go of as it ends.
    pub(crate) leaving: Vec<Leaving>,
    /// Plug-ins whose nodes are gone from the graph, to be let go of.
    pub(crate) released: Vec<InstanceId>,
    /// What lighting items play against (the patch, fixture types, the
    /// show's cue lists), set from the project before players follow.
    pub(crate) lighting: LightingSource,
    /// What its safety rules had held at the last report.
    pub(crate) safety_told: show_cook::tick::SafetyTotals,
    /// The lighting outlet whose universes are sent, once the graph has one.
    pub(crate) lights: dmx_outlet::Source,
    /// Each track's video outlet, as a display reads it.
    pub(crate) pictures: Pictures,
    /// The rate the click instrument is made for.
    pub(crate) rate: SampleRate,
    /// Every effect node in the graph: a block of a plain chain, or a
    /// whole chain (`project_graph::effects`).
    pub(crate) effects: BTreeMap<Effect, EffectNode>,
    /// The effects nobody hears now (`quiet`), as last followed; the ones
    /// unheard for [`quiet::QUIET_AFTER`], to be parked; and the ones parked.
    pub(crate) unheard: std::collections::BTreeSet<Effect>,
    /// In a render's copy, the whole song's strikes: the copy has only the
    /// items near what it renders.
    pub(crate) strikes: Strikes,
    pub(crate) quiet: std::collections::BTreeSet<Effect>,
    pub(crate) parked_effects: BTreeMap<Effect, NodeId>,
    /// The effect parameters a hand holds, by block and place: played over
    /// their envelopes till it lets go ([`Mix::hold_parameter`]).
    pub(crate) hands: automate::Hands,
    /// The state each hosted plug-in now being made again had ([`Mix::carry`]).
    pub(crate) carried: BTreeMap<Effect, String>,
    /// What makes hosted plug-ins' sound, when a host runs. Shared with
    /// the mixdown, whose copies of the song host instances of their own.
    pub(crate) hosting: Option<Arc<Hosting>>,
    /// Tracks whose hosted plug-in claimed its timeline's playback
    /// (`host-timeline/1`): their MIDI items aren't sent to it as events.
    pub(crate) claimed: std::collections::BTreeSet<TrackId>,
    /// What each hosted plug-in said of that when last asked.
    pub(crate) claims: BTreeMap<InstanceId, bool>,
    /// The hosted effects that claimed it.
    pub(crate) claimed_by: std::collections::BTreeSet<Effect>,
    /// The loop the transport plays round, while it does (seconds): what a
    /// hosted plug-in's timeline says of it (`timeline-notes.draft/1`).
    pub(crate) looping: Option<(f64, f64)>,
    /// The song's chords as last read, and what from: what an effect that
    /// follows them is given.
    pub(crate) chords: Option<(ChordsFrom, Vec<pitch_correction::ChordSpan>)>,
    /// The built-in effects the app gave the engine (`register_effects`):
    /// none until it does. Shared with the mixdown too.
    pub(crate) built_ins: crate::effects::BuiltInsRef,
    /// What effects are made for: the longest block, and its channels.
    pub(crate) max_frames: u32,
    pub(crate) channels: u16,
    /// How this engine renders: a render's copy offline, whatever the
    /// engine it copies (and shares its plug-in host with) does.
    pub(crate) rendering: effect_making::Rendering,
    /// Changes made but not yet handed to the real-time side.
    pub(crate) uncommitted: bool,
    /// The device's input, as each track's input node reads it.
    pub(crate) input: device_input::InputReader,
    /// Each monitored track's input node, told which channel and when it's heard.
    pub(crate) monitoring: monitor::Monitoring,
    pub(crate) inputs: BTreeMap<TrackId, device_input::TrackInputController>,
    /// The open live taps (`listen.open_live_tap`), each placed by
    /// `project_graph::place_taps` on every follow.
    pub(crate) taps: BTreeMap<project_graph::TapPlace, taps::Tapped>,
    /// How many effects have been made, ever: one made again (a processor
    /// changed, a chain run as one changed) counts again; a value moved
    /// live doesn't.
    pub(crate) made_effects: u64,
    /// The load going on: each effect and instrument made, or not, is told it.
    pub(crate) loading: crate::load_feed::Feed,
    /// Buffer Guard's shared state, when the engine has it: whether it's
    /// on, and the print of the tracks ahead.
    pub(crate) guard: Option<Arc<crate::guard::Shared>>,
    pub(crate) editions: crate::guard::Editions,
    /// The nodes asked to be rendered ahead, as last committed.
    pub(crate) ahead: std::collections::BTreeSet<Role>,
    /// Why the graph couldn't be built whole, the last time it couldn't.
    pub(crate) fault: Option<String>,
    /// Why the last Signal fx with patches the graph tried to make wasn't.
    pub(crate) rig_unmade: Option<String>,
}

/// What a song's chords are read from.
#[derive(PartialEq)]
pub(crate) struct ChordsFrom {
    chart: song_chart::SongChart,
    item: Option<item::KindData>,
    tempo: tempo_map::TempoMap,
    key: song_key::SongKey,
}

/// One effect node in the graph.
pub(crate) struct EffectNode {
    sampler_placement: Option<Arc<effect_making::SamplerPlacement>>,
    pending_insert: Option<Arc<std::sync::atomic::AtomicBool>>,
    pub(crate) ticket: Option<Arc<super::prepare::Ticket>>,
    pub(crate) compressor_meters: Option<effect_making::CompressorMeters>,
    pub(crate) feeds: Option<effect_making::EffectFeeds>,
    /// The blocks a whole chain runs, whose feeds are in its own; none for
    /// one block's node.
    pub(crate) blocks: Vec<String>,
    /// The block its effect was made from (its processor and state), its
    /// values as last followed.
    pub(crate) made: signal::Block,
    /// The channels it runs over: its chain's, if it takes sound, and the
    /// ones its sidechain hears there ([`Mix::laid`]).
    pub(crate) laid: Laid,
    /// Bypass and wet; none for an effect that couldn't be made.
    pub(crate) controller: Option<EffectSlotController>,
    pub(crate) parameters: effects::Parameters,
    /// Its effect's latency (as its values last asked, or a hosted
    /// instance's as its host reports it): what the graph compensates
    /// while the slot is on; none while it's bypassed.
    pub(crate) latency: u32,
    /// A playing bypass lane may turn a dry slot on at any sample.
    bypass_lane: bool,
    /// Once used during a pass, keep compensating until a stopped boundary.
    held_delay: bool,
    /// Whether its slot is on, as last followed.
    pub(crate) on: bool,
    /// Frees what its audio side has finished with (on the report timer).
    pub(crate) collect: effects::Collect,
    /// What takes its block's new state while it plays.
    pub(crate) take_state: Option<effect_making::TakeState>,
    /// What strikes its keys by hand.
    pub(crate) strike: Option<effect_making::Strike>,
    /// It has just taken one: its latency may be another.
    restated: bool,
    /// What takes the song's chords, and whether it has them.
    pub(crate) chords: Option<effect_making::TakeChords>,
    pub(crate) chords_given: bool,
    /// The envelopes on its parameters, as last sent to its slot.
    pub(crate) lanes: Vec<(u32, Vec<curve::Point>)>,
    /// What swings them, as last sent.
    pub(crate) routes: Vec<effect_slot::Routed>,
    /// Its parameters, in its own order (`ids` are theirs).
    pub(crate) listed: Vec<parameters::Parameter>,
    /// Its parameters' ids in its own order (a hosted plug-in's stable ids,
    /// a built-in's names): what an envelope's address is resolved to its
    /// place with.
    pub(crate) ids: Vec<parameters::ParameterId>,
    /// A whole chain's: its blocks' parameters, as it numbers them.
    pub(crate) in_chain: Vec<effect_making::ChainParameter>,
    /// Its hosted instance, released when the slot goes.
    pub(crate) instance: Option<InstanceId>,
    /// A hosted instance's sound in and out, watched for silence put out
    /// while it hears sound (a plug-in with no licence): said once, on the
    /// report timer ([`Engine::report`]).
    pub(crate) silence: Option<silence_watch::SilenceWatch>,
    pub(crate) status: EffectStatus,
    /// A Signal fx holding patches (a live rig): their control, followed
    /// live as its profile is edited (`crate::rig::follow_state`).
    pub(crate) patches: Option<Arc<crate::rig::RigPatches>>,
    /// Those patches kept in time with the other tracks; none before
    /// they're first followed ([`Mix::follow_rigs`]).
    lined_up: Option<bool>,
    /// A hosted instance's own state, just kept in the document from it
    /// ([`Writing::plugin_states`](super::writing::Writing::plugin_states)): when its block's state comes to be
    /// this, it's the instance's already, so nothing is loaded.
    pub(crate) kept: Option<String>,
    /// What the editor started with, in the document and as the instance
    /// writes it. Loading a preset or undoing sets a new starting point.
    pub(crate) opened: Option<(Option<String>, String)>,
    /// What each value its block sets, or an envelope moves, was in a hosted
    /// instance before that, by the block's key: what it goes back to when
    /// neither does any longer (an undo, the envelope removed).
    pub(crate) before: BTreeMap<String, parameters::Normalized>,
    /// The parameters of a hosted instance envelopes moved as last
    /// followed, by the block's key.
    pub(crate) automated: std::collections::BTreeSet<String>,
}

/// How an effect lies on its chain: over how many channels, and for one
/// wider than a pair, its pins and where its sidechain listens.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Laid {
    width: u16,
    pins: Option<signal::Pins>,
    key: Option<(u32, u32)>,
    /// One of its routes follows its sidechain, which it has for that even
    /// where its effect takes none.
    listens: bool,
}

impl Laid {
    fn wide(&self) -> bool {
        self.width > 2
    }
}

impl EffectNode {
    fn compensated(&self) -> u32 {
        if self.on || self.bypass_lane || self.held_delay {
            self.latency
        } else {
            0
        }
    }

    /// Play `lanes` on its slot, swung by `routes`, sent when they changed: a
    /// hosted plug-in is told its ramps in steps, not on every frame.
    fn play(&mut self, (lanes, routes): Played) {
        let changed = lanes != self.lanes || routes != self.routes;
        let Some(controller) = self.controller.as_ref().filter(|_| changed) else {
            return;
        };
        let made = effect_slot::Lanes::new(lanes.clone()).swung(routes.clone());
        controller.play(match self.instance {
            Some(_) => made.stepped(effect_slot::HOSTED_STEP),
            None => made,
        });
        self.lanes = lanes;
        self.routes = routes;
    }

    /// What its parameter at `place` is set to on `block` (0 to 1), under
    /// anything that moves it: a hosted plug-in's own value where its block
    /// sets none is what it was before that.
    fn set_to(&self, block: &signal::Block, place: u32) -> Option<f64> {
        if self.instance.is_some() {
            let key = place.to_string();
            let set = block.params.get(&key).copied();
            return set.or_else(|| self.before.get(&key).map(|was| was.get()));
        }
        let parameter = self.listed.get(place as usize)?;
        let plain = block.held(&self.listed, place as usize).unwrap_or(parameter.default);
        Some(parameter.normalize(plain).get())
    }

    /// A hosted `instance` about to be given `values`, and `automated` by
    /// envelopes: what those newly so are now is remembered.
    fn remember(
        &mut self,
        values: &effect_making::Values,
        automated: &std::collections::BTreeSet<String>,
        instance: InstanceId,
        host: &plugin_host::PluginHostRef,
    ) {
        let EffectNode { ids, before, .. } = self;
        for key in values.keys().chain(automated) {
            if before.contains_key(key) {
                continue;
            }
            if let Some(was) = parameter_of(ids, key).and_then(|id| host.value(instance, id).ok()) {
                before.insert(key.clone(), was);
            }
        }
    }

    /// Those neither in `values` nor `automated` any longer go back to what
    /// they were in the hosted `instance`.
    fn give_back(
        &mut self,
        values: &effect_making::Values,
        automated: &std::collections::BTreeSet<String>,
        instance: InstanceId,
        host: &plugin_host::PluginHostRef,
    ) {
        let EffectNode { ids, before, .. } = self;
        before.retain(|key, was| {
            let set = values.contains_key(key) || automated.contains(key);
            if let Some(id) = parameter_of(ids, key).filter(|_| !set) {
                // One it refuses stays as it was.
                let _ = host.set_value(instance, id, *was);
            }
            set
        });
    }
}

/// The one of a hosted plug-in's parameters (`ids`) a block's `key` names.
fn parameter_of(ids: &[parameters::ParameterId], key: &str) -> Option<parameters::ParameterId> {
    ids.get(project_graph::effects::numbered(key)? as usize).cloned()
}

/// What a slot plays: its lanes, and what swings them.
type Played = (Vec<(u32, Vec<curve::Point>)>, Vec<effect_slot::Routed>);

/// The envelopes that play on effect `id`.
fn envelopes_of(project: &ProjectState, id: Effect, node: &EffectNode) -> Vec<(u32, Vec<curve::Point>)> {
    match id {
        Effect::Block(block) => automate::effect_lanes(project, block, &node.ids, &node.listed),
        Effect::Chain(_) => automate::chain_lanes(project, &node.in_chain),
    }
}

/// `envelopes`, effect `id`'s, under the hands on it.
fn held_over(envelopes: Vec<(u32, Vec<curve::Point>)>, id: Effect, hands: &automate::Hands) -> Vec<(u32, Vec<curve::Point>)> {
    match id {
        Effect::Block(block) => automate::under_hands(envelopes, hands.get(&block)),
        Effect::Chain(_) => envelopes,
    }
}

/// What swings effect `id`.
fn routes_of(project: &ProjectState, id: Effect, node: &EffectNode) -> Vec<effect_slot::Routed> {
    match id {
        Effect::Block(block) => automate::routes(project, block, &node.ids),
        Effect::Chain(_) => Vec::new(),
    }
}

/// `envelopes`, effect `id`'s, under the hands on it, swung by `routes`:
/// a parameter with neither an envelope nor a hand on it swings around what
/// it's set to.
fn swung(
    project: &ProjectState,
    id: Effect,
    node: &EffectNode,
    envelopes: Vec<(u32, Vec<curve::Point>)>,
    routes: Vec<effect_slot::Routed>,
    hands: &automate::Hands,
) -> Played {
    let block = project_graph::effects::find(&project.effects, id).map(|run| run.block);
    let lanes = automate::with_bases(envelopes, &routes, |place| node.set_to(block.as_deref()?, place));
    (held_over(lanes, id, hands), routes)
}

/// What effect `id` plays, under the hands on it.
fn lanes_of(project: &ProjectState, id: Effect, node: &EffectNode, hands: &automate::Hands) -> Played {
    swung(
        project,
        id,
        node,
        envelopes_of(project, id, node),
        routes_of(project, id, node),
        hands,
    )
}

impl Mix {
    /// A hand on `parameter` of `block`: held at a value (normalized) over
    /// its envelope, or left to the plug-in's own window ([`automate::Hands`]);
    /// none: let go of. A hosted plug-in keeps the last value it's told, so
    /// one nothing automates isn't held: letting go couldn't put it back.
    pub(crate) fn hold_parameter(
        &mut self,
        writing: &super::writing::Writing,
        project: &ProjectState,
        block: u64,
        parameter: &parameters::ParameterId,
        held: Option<Option<f64>>,
    ) {
        let id = Effect::Block(block);
        let Some(node) = self.effects.get_mut(&id) else {
            self.hands.remove(&block);
            return;
        };
        let Some(place) = automate::place_of(parameter, &node.ids) else {
            return;
        };
        let on_it = self.hands.entry(block).or_default();
        let previous = on_it.get(&place).copied();
        match held {
            Some(value) => {
                let automated = node.instance.is_none() || node.lanes.iter().any(|(lane, _)| *lane == place) || on_it.contains_key(&place);
                if automated {
                    on_it.insert(place, value);
                }
            }
            None => {
                on_it.remove(&place);
            }
        }
        let current = on_it.get(&place).copied();
        if on_it.is_empty() {
            self.hands.remove(&block);
        }
        if !self.parked_effects.contains_key(&id) {
            let lanes = lanes_of(project, id, node, &self.hands);
            node.play(lanes);
            if previous != current {
                writing.hand_edit(self, Role::Effect(id), previous.is_none() || current.is_none());
            }
        }
    }

    /// Every parameter a hand holds let go of: each plays its envelope, or
    /// is at its own value, again.
    pub(crate) fn free_parameters(&mut self, project: &ProjectState) {
        for block in std::mem::take(&mut self.hands).into_keys() {
            let id = Effect::Block(block);
            if self.parked_effects.contains_key(&id) {
                continue;
            }
            if let Some(node) = self.effects.get_mut(&id) {
                let lanes = lanes_of(project, id, node, &self.hands);
                node.play(lanes);
            }
        }
    }
}

/// Whether a block's `state` is one a hosted instance is given live
/// ([`PluginHost::load_state`](plugin_host::PluginHost::load_state)) rather
/// than made again with: its own bytes (base64).
fn hosted_state(state: Option<&str>) -> Option<Vec<u8>> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.decode(state?).ok()
}

/// A stage made ahead, with what it was made of and the effect library's count.
pub(crate) struct LitNext {
    from: (patch::Patch, fixture::FixtureLibrary, show::ShowDocument),
    at: u64,
    stage: show_cook::Stage,
}

/// What a node taken out of the graph leaves on the control side.
pub(crate) enum Leaving {
    Tap(midi_ports::live::TapId),
    Out(midi_ports::live::OutId),
    Input(device_input::TrackInputController),
    Instance(InstanceId),
    Lights,
    Picture(TrackId),
}

/// Tracks' MIDI inputs: the control side of the audio thread's MIDI in.
pub(crate) struct Live {
    pub(crate) control: midi_ports::live::MidiInControl,
    pub(crate) ports: Option<Arc<midi_ports::MidiPorts>>,
    pub(crate) taps: BTreeMap<TrackId, (midi_ports::live::TapId, midi_ports::live::Route, Arc<std::sync::atomic::AtomicU8>)>,
    /// Tracks' MIDI outputs: each one's ring, where it sends, and where to
    /// tell it another.
    pub(crate) outs: BTreeMap<
        TrackId,
        (
            midi_ports::live::OutId,
            midi_ports::track_out::Sending,
            rtrb::Producer<midi_ports::track_out::Sending>,
        ),
    >,
    /// The patches the set puts its synths on, in place of the song's.
    pub(crate) patches: Vec<setlist::PatchOverride>,
    /// A recording is under way: an armed track on auto hears its input
    /// (the recording contract's `hears_input`), stopped or playing.
    pub(crate) recording: bool,
    /// What each tap's node holds.
    pub(crate) held: BTreeMap<TrackId, Arc<held_notes::Shared>>,
}

impl Live {
    /// What a track's input takes: the MIDI port it keeps (`mixer::MidiPort`),
    /// or where it keeps none the n-th input the computer lists (REAPER's
    /// device number); the virtual keyboard; none every input. One that
    /// isn't there, or isn't open, takes nothing.
    pub(crate) fn route(&self, mixer: &mixer::Mixer, track: TrackId) -> midi_ports::live::Route {
        let (device, channel) = match mixer.strip(track).input {
            Some(mixer::Input::Midi { device, channel }) => (device, channel),
            _ => (None, None),
        };
        let port = mixer.ports(track).input.as_ref();
        let slot = device.map(|n| {
            self.ports
                .as_ref()
                .and_then(|ports| crate::parts::midi::input_slot(ports, n, port))
                .unwrap_or(usize::MAX)
        });
        midi_ports::live::Route { slot, channel }
    }

    /// When a track's input is heard: only armed (the owner's rule,
    /// `mixer::Strip::hears_input`); then always when monitoring is on, on
    /// auto while stopped or recording (tape style).
    pub(crate) fn heard(strip: &mixer::Strip, recording: bool) -> midi_ports::live::Heard {
        use midi_ports::live::Heard;
        match strip.monitoring {
            _ if !strip.armed => Heard::Never,
            mixer::Monitoring::On => Heard::Always,
            mixer::Monitoring::Auto if recording => Heard::Always,
            mixer::Monitoring::Auto => Heard::WhileStopped,
            mixer::Monitoring::Off => Heard::Never,
        }
    }

    pub(crate) fn tap(&mut self, track: TrackId, project: &ProjectState) -> Option<midi_ports::live::LiveInput> {
        let strip = project.mixer.strip(track);
        let route = self.route(&project.mixer, track);
        let (tap, node, hearing) = self.control.tap(route, Live::heard(&strip, self.recording))?;
        self.taps.insert(track, (tap, route, hearing));
        self.held.insert(track, node.held());
        Some(node)
    }

    /// What ends the notes held on `track`'s input as it leaves the graph.
    fn let_go(&mut self, track: TrackId) -> Option<(Box<dyn processor::Processor>, Arc<std::sync::atomic::AtomicBool>)> {
        let (node, done) = held_notes::LetGo::new(self.held.remove(&track)?);
        Some((Box::new(node), done))
    }

    /// Where a track's MIDI goes out: the port it keeps, or where it keeps
    /// none the n-th output the computer lists (REAPER's device number);
    /// one that isn't there, or isn't open, nowhere.
    pub(crate) fn sending(&self, project: &ProjectState, track: TrackId) -> midi_ports::track_out::Sending {
        use midi_ports::track_out::Sending;
        let mixer = &project.mixer;
        let Some(mixer::MidiOutput { device, channel }) = mixer.strip(track).midi_output else {
            return Sending::default();
        };
        let slot = self.ports.as_ref().and_then(|ports| {
            let listed = crate::parts::midi::listed_ports(&ports.listed());
            let port = listed.output(device, mixer.ports(track).output.as_ref())?;
            ports
                .output_slot(&midi_device::PortId(port.id.clone()))
                .and_then(|slot| u16::try_from(slot).ok())
        });
        let opening = match (&self.ports, slot) {
            (Some(ports), Some(slot)) => ports.opening(usize::from(slot)),
            _ => 0,
        };
        let mut patches = [None; 16];
        if let Some(track) = project.tracks.get(track).filter(|_| !self.patches.is_empty()) {
            for patch in self.patches.iter().filter(|patch| patch.is(&track.name)) {
                let on = patch.channel.or(channel).unwrap_or(1).clamp(1, 16);
                patches[usize::from(on - 1)] = Some(midi_ports::Patch::new(patch.bank, patch.program));
            }
        }
        Sending {
            slot,
            opening,
            channel,
            patches,
        }
    }

    pub(crate) fn out(&mut self, track: TrackId, project: &ProjectState) -> Option<midi_ports::track_out::TrackOut> {
        let sending = self.sending(project, track);
        let (out, to) = self.control.out()?;
        let (node, tell) = midi_ports::track_out::track_out(to, sending);
        self.outs.insert(track, (out, sending, tell));
        Some(node)
    }

    /// Each tap's route and hearing, and each output's port, as its strip
    /// says now.
    pub(crate) fn follow(&mut self, project: &ProjectState) {
        let outs: Vec<TrackId> = self.outs.keys().copied().collect();
        for track in outs {
            let sending = self.sending(project, track);
            let Some((_, held, tell)) = self.outs.get_mut(&track) else {
                continue;
            };
            if *held != sending && tell.push(sending).is_ok() {
                *held = sending;
            }
        }
        let tracks: Vec<TrackId> = self.taps.keys().copied().collect();
        for track in tracks {
            let strip = project.mixer.strip(track);
            let route = self.route(&project.mixer, track);
            let Some((tap, held, hearing)) = self.taps.get_mut(&track) else {
                continue;
            };
            midi_ports::live::set_heard(hearing, Live::heard(&strip, self.recording));
            if *held != route && self.control.route(*tap, route) {
                *held = route;
            }
        }
    }
}

/// The track whose chain holds effect `id`, if a track's.
/// A hosted plug-in that has heard sound and put out only silence for
/// [`silence_watch::SAY_AFTER_SECONDS`] or more: most often one with no
/// licence on this computer, or a trial that ended.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct SilentPlugin {
    /// The track whose chain holds it (none on the master's, an input's or an item's).
    pub track: Option<TrackId>,
    pub track_name: Option<String>,
    /// Its plug-in (`vst3:…`, `clap:…`) and its block's name.
    pub plugin: String,
    pub name: String,
    /// How long it has put out silence since it first heard sound.
    pub seconds: f64,
}

impl Mix {
    /// Every hosted plug-in silent while it hears sound, as it is now.
    pub(crate) fn silent_plugins(&self, project: &ProjectState) -> Vec<SilentPlugin> {
        let rate = f64::from(self.rate.hz());
        self.effects
            .iter()
            .filter_map(|(id, node)| {
                let seconds = node.silence.as_ref()?.silent_seconds(rate);
                (seconds >= silence_watch::SAY_AFTER_SECONDS).then(|| silent_plugin(project, *id, node, seconds))
            })
            .collect()
    }

    /// What the lighting safety rules held since the last report, as
    /// metrics; nothing when they held nothing.
    pub(crate) fn report_light_safety(&mut self) {
        let (_, ever) = self.lighting.safety();
        let was = std::mem::replace(&mut self.safety_told, ever);
        // A player gone takes its count with it: never less than none.
        let since = |now: u64, was: u64| now.saturating_sub(was);
        let (flashes, stopped, dark) = (
            since(ever.strobe_limited, was.strobe_limited),
            since(ever.stopped, was.stopped),
            since(ever.darkened, was.darkened),
        );
        if flashes + stopped + dark > 0 {
            tracing::info!(
                { telemetry::metric::LIGHT_FLASHES_HELD } = flashes,
                { telemetry::metric::LIGHT_HEADS_STOPPED } = stopped,
                { telemetry::metric::LIGHT_HEADS_DARK } = dark,
                "lighting safety report"
            );
        }
    }

    /// Say each hosted plug-in newly found silent while it hears sound, once.
    pub(crate) fn say_silent_plugins(&self, project: &ProjectState) {
        let rate = f64::from(self.rate.hz());
        for (id, node) in &self.effects {
            let Some(silent) = node.silence.as_ref().and_then(|watch| watch.verdict(rate)) else {
                continue;
            };
            let said = silent_plugin(project, *id, node, silent.seconds);
            tracing::warn!(
                plugin = %said.plugin,
                name = %said.name,
                track = said.track_name.as_deref().unwrap_or("-"),
                seconds = said.seconds,
                "a plug-in puts out only silence while it hears sound: is it licensed on this computer (a trial that ended mutes it)?"
            );
        }
    }
}

fn silent_plugin(project: &ProjectState, id: Effect, node: &EffectNode, seconds: f64) -> SilentPlugin {
    let track = track_of(project, id);
    SilentPlugin {
        track,
        track_name: track.and_then(|track| project.tracks.get(track).map(|found| found.name.clone())),
        plugin: node.made.kind.processor().to_string(),
        name: node.made.name.clone(),
        seconds,
    }
}

/// `settings`, a track's, with what a set does to its stem.
fn with_stems(
    stems: &[setlist::StemMix],
    project: &ProjectState,
    track: TrackId,
    settings: strip_fader::Settings,
) -> strip_fader::Settings {
    let Some(name) = project.tracks.get(track).map(|track| &track.name).filter(|_| !stems.is_empty()) else {
        return settings;
    };
    match stems.iter().find(|mix| mix.is(name)) {
        Some(mix) => strip_fader::Settings {
            silent: settings.silent || mix.muted,
            live: 10f64.powf(mix.trim_db() / 20.0),
            ..settings
        },
        None => settings,
    }
}

fn track_of(project: &ProjectState, id: Effect) -> Option<TrackId> {
    match project_graph::effects::find(&project.effects, id)?.owner {
        effect_chains::Owner::Track(track) => Some(track),
        effect_chains::Owner::Input(_)
        | effect_chains::Owner::Item(_)
        | effect_chains::Owner::Master
        | effect_chains::Owner::Monitoring
        | effect_chains::Owner::Mastering => None,
    }
}

/// A song's players made ready: each track's and kind's node and follower.
pub(crate) type Players = BTreeMap<(TrackId, &'static str), (NodeId, Box<dyn ItemPlayer>)>;

/// `items` of a song made ready, their media named from its own `folder`: the
/// store finds a relative name from the song open's, which isn't this one yet.
/// The folder as the setlist names it, as its media was loaded from: through
/// a link, another path is another file to the store.
fn from_folder(mut items: Vec<item::Item>, folder: &std::path::Path) -> Vec<item::Item> {
    for item in items.iter_mut().filter(|item| item.kind == audio_item::KIND) {
        audio_item::change_sources(&mut item.data, |source| {
            std::path::Path::new(source)
                .is_relative()
                .then(|| folder.join(source).to_string_lossy().into_owned())
        });
    }
    items
}

/// Keep the pieces already sounding, including a clip which spans the
/// whole interval. Apply this after takes, comping and crossfades.
fn opening_audio(start: f64, duration: f64, at: f64) -> bool {
    start < at + 2.0 && start + duration > at
}

#[test]
fn opening_audio_keeps_the_playhead_and_two_seconds_ahead() {
    assert!(opening_audio(0.0, 65.0, 60.0));
    assert!(opening_audio(61.999, 2.0, 60.0));
    assert!(!opening_audio(0.0, 60.0, 60.0));
    assert!(!opening_audio(62.0, 1.0, 60.0));
}

/// What `track`'s player of `kind` follows in `project`: nothing when the
/// track is muted with its fader; else each item through its takes and the
/// track's lanes, cut by the kind's own rule (audio crossfades, notes are cut
/// at the edge; the others play whatever is chosen), the ones that play.
fn followed(
    project: &ProjectState,
    (track, kind): (TrackId, &str),
    plays: &[Plays],
    kinds: &ItemKinds,
    checked: &mut std::collections::HashMap<usize, (String, item::KindData, bool)>,
    strikes: &Strikes,
) -> Vec<item::Item> {
    pieces(project, (track, kind), plays, kinds, checked, strikes, project.items.on(track))
}

/// What each sampler that follows an edit's hits plays, worked out before.
pub(crate) type Strikes = BTreeMap<TrackId, Vec<item::Item>>;

/// What `track`'s sampler plays, where it follows an edit's hits.
fn strikes_on(project: &ProjectState, track: TrackId) -> Option<Vec<item::Item>> {
    let (id, block) = project_graph::sampler_hits(project, track)?;
    let strikes = project
        .editing
        .group(editing::EditGroupId(id))
        .map(|group| editing_engine::reinforcement::for_player(&project.items, group, track, &block.params));
    Some(strikes.unwrap_or_default())
}

/// The strikes of the whole of `project`, for a copy that has only some of
/// its items: where a hit is heard and how hard it is struck go by all the
/// others, and by mics that needn't be heard.
pub(crate) fn strikes_in(project: &ProjectState) -> Strikes {
    let tracks = project.tracks.all().iter().map(|track| track.id);
    tracks.filter_map(|track| Some((track, strikes_on(project, track)?))).collect()
}

fn pieces<'a>(
    project: &ProjectState,
    (track, kind): (TrackId, &str),
    plays: &[Plays],
    kinds: &ItemKinds,
    checked: &mut std::collections::HashMap<usize, (String, item::KindData, bool)>,
    strikes: &Strikes,
    items: impl Iterator<Item = &'a item::Item>,
) -> Vec<item::Item> {
    let muted = plays
        .iter()
        .find(|plays| plays.kind == kind)
        .is_some_and(|plays| project_graph::muted_with_its_fader(project, track, plays));
    if muted {
        return Vec::new();
    }
    if kind == midi_item::KIND
        && let Some(strikes) = strikes.get(&track).cloned().or_else(|| strikes_on(project, track))
    {
        return strikes;
    }
    // A patch change the track names a program for is MIDI to its instrument.
    let programs = kind == midi_item::KIND && !project.note_maps.programs(track).is_empty();
    let on_track = items.filter(|item| item.kind == kind || (programs && item.kind == patch_change::KIND));
    let lanes = project.compings.get(Owner::Track(track));
    let takes = |item| project.compings.get(Owner::Item(item));
    let sounding: Vec<item::Item> = match kind {
        audio_item::KIND => audio_item::comp::pieces(on_track, lanes, takes),
        midi_item::KIND => {
            let song = item::Song::new(&project.tempo, &project.timebases);
            let chase = project.midi_chase;
            on_track
                .flat_map(|whole| {
                    let program = (whole.kind == patch_change::KIND).then(|| patch_change_local::as_program(project, whole));
                    let mut whole = match program {
                        Some(None) => return Vec::new(),
                        Some(Some(program)) => std::borrow::Cow::Owned(program),
                        None => as_named(project, whole),
                    };
                    if chase != midi_item::Chase::default() {
                        chase.write_into(&mut whole.to_mut().data);
                    }
                    let cut = audio_item::comp::pieces_uncrossed([&*whole], lanes, takes).into_iter();
                    cut.map(|piece| midi_item_player::piece_of(&whole, piece, &song))
                        .collect::<Vec<_>>()
                })
                .collect()
        }
        lighting_item::KIND => lit(project, track, on_track),
        _ => on_track.cloned().collect(),
    };
    sounding.into_iter().filter(|item| item_plays(checked, kinds, item)).collect()
}

/// What plays of a track's lighting `items`: the takes chosen of them, cut
/// and crossed as recordings are, each with its pinned clips where their
/// recordings are and its cue lists' steps the cues they come to.
pub(crate) fn lit<'a>(project: &ProjectState, track: TrackId, items: impl Iterator<Item = &'a item::Item>) -> Vec<item::Item> {
    let around = lighting_item::Around {
        items: &project.items,
        tempo: &project.tempo,
        lists: &project.show.lists,
    };
    let lanes = project.compings.get(Owner::Track(track));
    let takes = |item| project.compings.get(Owner::Item(item));
    let resolved = |piece: item::Item| {
        let hung = match lighting_item::resolved(&piece, around) {
            std::borrow::Cow::Owned(item) => Some(item),
            std::borrow::Cow::Borrowed(_) => None,
        };
        hung.unwrap_or(piece)
    };
    audio_item::comp::pieces(items, lanes, takes).into_iter().map(resolved).collect()
}

/// A MIDI item as its instrument is sent it: a row of its names can play
/// another note than it's written on.
fn as_named<'a>(project: &ProjectState, item: &'a item::Item) -> std::borrow::Cow<'a, item::Item> {
    let map = project.note_maps.resolve(item.id, item.track, None);
    let played = map
        .filter(|(_, map)| map.rows.iter().any(|row| row.plays.is_some()))
        .and_then(|(_, map)| note_map::convert::played(map, &midi_item::MidiItem::of(item)?));
    match played {
        Some(played) => std::borrow::Cow::Owned(item::Item {
            data: played.write_into(&item.data),
            ..item.clone()
        }),
        None => std::borrow::Cow::Borrowed(item),
    }
}

#[test]
fn a_named_row_sends_the_note_it_plays_and_the_document_keeps_its_own() {
    let mut content = midi_item::MidiItem::new();
    content.notes.insert(midi_item::NoteId(1), midi_item::Note::new(0, 240, 36, 100));
    let row = note_map::Row {
        plays: Some(48),
        ..note_map::Row::named(36, "Low")
    };
    let map = note_map::NoteMap {
        name: "Pads".into(),
        rows: vec![row],
        ..note_map::NoteMap::default()
    };
    let project = ProjectState::from(project::Parts {
        tracks: vec![track::Track::new(TrackId(1), "Pads").into()],
        items: vec![content.item(item::ItemId(1), TrackId(1), 0.0, 2.0)],
        note_maps: note_map::NoteMaps::from_maps([(note_map::MapOwner::Track(TrackId(1)), map)]),
        ..project::Parts::default()
    });
    let item = project.items.get(item::ItemId(1)).expect("the item");
    let pitch = |item: &item::Item| midi_item::MidiItem::of(item).expect("MIDI").notes[&midi_item::NoteId(1)].pitch;
    assert_eq!((pitch(&as_named(&project, item)), pitch(item)), (48, 36));
}

/// Whether `item` plays, from `checked` when its data's map was checked
/// before (as this kind), else checked now and kept. Kept for a few
/// hundred thousand maps at most, then begun again.
fn item_plays(
    checked: &mut std::collections::HashMap<usize, (String, item::KindData, bool)>,
    kinds: &ItemKinds,
    item: &item::Item,
) -> bool {
    let key = item.data.address();
    if let Some((kind, data, plays)) = checked.get(&key)
        && *kind == item.kind
        && data.shares(&item.data)
    {
        return *plays;
    }
    let plays = kinds.plays(item);
    if checked.len() >= 200_000 {
        checked.clear();
    }
    checked.insert(key, (item.kind.clone(), item.data.clone(), plays));
    plays
}

/// Add the engine's own processors, through the graph's meters, and
/// connect them as `project-graph`'s fixed part says. Returns the node each
/// is.
pub(crate) fn wire(
    graph: &mut GraphController,
    transport: transport_engine::TransportProcessor,
    metronome: metronome::MetronomeProcessor,
    master: strip_fader::StripFaderProcessor,
    meters: &Meters,
    rate: f64,
) -> Result<BTreeMap<Role, NodeId>, GraphError> {
    // The master's meter measures loudness always (LUFS, true peak).
    let (master_meter, master_meter_processor) = strip_meter::StripMeter::with_loudness(rate);
    meters.set_master(master_meter);
    let nodes = BTreeMap::from([
        (Role::Transport, graph.add(transport)?),
        (Role::Metronome, graph.add(metronome)?),
        (Role::Master, graph.add(master)?),
        (Role::Outlet, graph.add_outlet::<Audio>()?),
        (Role::MasterMeter, graph.add(master_meter_processor)?),
    ]);
    for connection in project_graph::fixed().connections() {
        graph.connect(nodes[&connection.from], connection.output, nodes[&connection.to], connection.input)?;
    }
    // The tracks rendered ahead are told where they are by a timeline made
    // for them (Buffer Guard), not the transport's.
    graph.set_substitute(nodes[&Role::Transport])?;
    graph.commit()?;
    Ok(nodes)
}

/// Which input a track's input node takes and when it's heard, as its
/// strip says: always when monitoring is on; on auto (armed), while
/// recording, else while stopped (tape style, as a MIDI input's).
pub(crate) fn input_hearing(strip: &mixer::Strip, recording: bool) -> device_input::Hearing {
    use device_input::Heard;
    let (channel, pair) = match strip.input {
        Some(mixer::Input::Audio { channel }) => (channel, false),
        Some(mixer::Input::Stereo { channel }) => (channel, true),
        _ => (0, false),
    };
    // Only armed (`mixer::Strip::hears_input`).
    let heard = match strip.monitoring {
        _ if !strip.armed => Heard::Never,
        mixer::Monitoring::On => Heard::Always,
        mixer::Monitoring::Auto if recording => Heard::Always,
        mixer::Monitoring::Auto => Heard::WhileStopped,
        mixer::Monitoring::Off => Heard::Never,
    };
    device_input::Hearing { channel, pair, heard }
}

fn follows_playback(project: &ProjectState, owner: effect_chains::Owner, block: &signal::Block) -> bool {
    use effect_chains::Owner;
    let playback = match owner {
        Owner::Track(track) => !project.mixer.strip(track).hears_input(false, false),
        Owner::Master | Owner::Mastering | Owner::Item(_) => true,
        Owner::Monitoring | Owner::Input(_) => false,
    };
    let signal::BlockKind::Signal(name) = &block.kind else {
        return false;
    };
    playback
        && matches!(
            name.as_str(),
            "eq" | "comp"
                | "saturation"
                | "gate"
                | "limiter"
                | "master-limiter"
                | "de-esser"
                | "transient"
                | "bass-channel"
                | "bass-enhancer"
                | "pitch-correction"
                | "drum-trigger"
                | "pitch"
                | "reverb"
        )
}

impl Mix {
    /// Each track input node's channel and hearing, as its strip says now.
    #[tracing::instrument(skip_all, name = "mix.follow_inputs")]
    pub(crate) fn follow_inputs(&mut self, project: &ProjectState) {
        for (track, controller) in &self.inputs {
            controller.follow(input_hearing(&project.mixer.strip(*track), self.live.recording));
        }
        let armed = project.mixer.strips().filter(|(_, strip)| strip.records());
        // One with no input chosen records the first.
        self.recorder
            .listen_to(armed.map(|(_, strip)| strip.input.unwrap_or(mixer::Input::Audio { channel: 0 })));
    }

    /// Each hosted effect's state as its host saves it now, by node: what
    /// a copy of the song loads into instances of its own.
    pub(crate) fn plugin_states(&self) -> Vec<(Effect, plugin_host::State)> {
        let Some(hosting) = &self.hosting else { return Vec::new() };
        self.effects
            .iter()
            .filter_map(|(id, node)| Some((*id, hosting.host.save_state(node.instance?).ok()?)))
            .collect()
    }

    /// Hosted plug-ins' latencies as their host reports them now: one that
    /// restarted for a new latency while it played (nothing in the project
    /// changed) is compensated from the commit here, its new instance
    /// playing from that block (`clap-host`'s swap waits for the grant).
    ///
    /// `now` is what [`ask_plugins`](crate::Engine::ask_plugins) was told,
    /// asked without the mix held.
    pub(crate) fn follow_hosted_latencies(&mut self, now: &BTreeMap<InstanceId, PluginSays>) {
        for (id, node) in &mut self.effects {
            let Some(said) = node.instance.and_then(|instance| now.get(&instance)) else {
                continue;
            };
            node.latency = said.latency;
            let compensated = node.compensated();
            if let Some(at) = self.nodes.get(&Role::Effect(*id))
                && self.graph.latency_of(*at) != Some(compensated)
                && self.graph.set_latency(*at, compensated).is_ok()
            {
                self.uncommitted = true;
            }
        }
        // And a rig's, whose look-ahead was turned on its own screen.
        self.follow_rigs();
        if self.uncommitted && self.commit() {
            self.uncommitted = false;
        }
    }

    /// A bypass during playback kept the dry path aligned. Only retire
    /// that delay before a fresh start, after the previous tail.
    pub(crate) fn settle_bypass(&mut self) {
        for (id, node) in &mut self.effects {
            if !node.held_delay {
                continue;
            }
            node.held_delay = false;
            if node.compensated() == 0
                && let Some(at) = self.nodes.get(&Role::Effect(*id))
                && self.graph.latency_of(*at) != Some(0)
                && self.graph.set_latency(*at, 0).is_ok()
            {
                self.uncommitted = true;
            }
        }
        self.follow_monitor_delays();
        if self.uncommitted && self.commit() {
            self.uncommitted = false;
        }
    }

    /// Let go of the song: it's played on another machine.
    pub(crate) fn go_elsewhere(&mut self) {
        self.follow(&ProjectState::default());
        self.elsewhere = true;
    }

    /// What's opened next is played here again.
    pub(crate) fn come_home(&mut self) {
        self.elsewhere = false;
    }

    /// Follow the project as it's heard ([`Mix::hearing`]): in reference
    /// mode its references alone.
    #[tracing::instrument(skip_all, name = "mix.follow")]
    pub(crate) fn follow(&mut self, project: &ProjectState) {
        if self.elsewhere {
            return;
        }
        match self.as_heard(project) {
            Some(heard) => self.follow_heard(&heard),
            None => self.follow_heard(project),
        }
        if let Some((start, _)) = self.looping {
            self.players.values().for_each(|player| player.land_loop(start));
        }
    }

    /// Whether only some of the project is played: its references alone
    /// ([`Mix::hearing`]), or none of its sound ([`Mix::heard_beside`]).
    pub(crate) fn hears_a_part(&self) -> bool {
        self.heard_beside || self.hearing.is_reference()
    }

    /// Whether items of `kind` make sound (audio, MIDI): what reference
    /// mode leaves out of every track but the references.
    pub(crate) fn sounds(kinds: &ItemKinds, kind: &str) -> bool {
        kinds.players().any(|part| {
            part.kind() == kind
                && part.outputs().iter().any(|port| {
                    matches!(
                        project_graph::Destination::of(port.kind),
                        Some(project_graph::Destination::Fader | project_graph::Destination::Midi)
                    )
                })
        })
    }

    /// What's heard of `project`: in reference mode a playback session, its
    /// references alone and no effect anywhere; with its chart played
    /// ([`Mix::chart_piano`]), the piano's track beside its own; with clips
    /// launched, those in place of their tracks' items; with an
    /// editor's items soloed, every other muted (each kept
    /// while the project is the same); nothing that sounds while another app
    /// plays it ([`Mix::heard_beside`]); `None` when it's heard as it is.
    fn as_heard(&mut self, project: &ProjectState) -> Option<Arc<ProjectState>> {
        if self.heard_beside {
            if self.heard.as_ref().is_none_or(|(from, _)| from != project) {
                let silent = self.heard_ahead(project).map(Arc::new);
                self.heard = Some((project.clone(), silent));
            }
            return self.heard.as_ref().and_then(|(_, silent)| silent.clone());
        }
        let compared = reference_compare::following(self.compared, project);
        if compared != self.compared {
            self.set_compared(compared);
        }
        let against = self.hearing.is_reference() || self.compared.on;
        if !against && self.chart_piano.is_none() && self.clips.is_idle() && !self.hears_alone(project) {
            self.heard = None;
            return None;
        }
        if let Some((from, heard)) = &self.heard
            && from == project
        {
            return heard.clone();
        }
        if !against {
            let heard = self.with_additions(project).map(Arc::new);
            self.heard = Some((project.clone(), heard.clone()));
            return heard;
        }
        if !self.hearing.is_reference() {
            let heard = reference_compare::heard(project, &self.compared).map(Arc::new);
            if heard.is_none() {
                // The reference is gone (another song opened): the mix.
                self.set_compared(reference_compare::Compared {
                    on: false,
                    ..self.compared
                });
            }
            let heard = heard.or_else(|| self.with_additions(project).map(Arc::new));
            self.heard = Some((project.clone(), heard.clone()));
            return heard;
        }
        let kinds = &self.kinds;
        let mut playback = reference_playback::reference_playback(project, |kind| Self::sounds(kinds, kind), self.hearing.guide());
        if let Some(first) = self.monitor.outputs {
            // The monitor's pair: the master out there alone.
            playback.mixer.master_outputs = vec![mixer::MasterOutput {
                outputs: routing::Channels {
                    start: first.saturating_sub(1),
                    count: 2,
                },
                ..mixer::MasterOutput::default()
            }];
        }
        let heard = Some(Arc::new(playback));
        self.heard = Some((project.clone(), heard.clone()));
        heard
    }

    /// `project` with its launched clips and its chart played, and an
    /// editor's items heard alone.
    fn with_additions(&self, project: &ProjectState) -> Option<ProjectState> {
        let launched = self.clips.heard(project);
        let charted = self.with_chart(launched.as_ref().unwrap_or(project)).or(launched);
        if !self.hears_alone(project) {
            return charted;
        }
        Some(self.with_alone(charted.unwrap_or_else(|| project.clone())))
    }

    /// `project` with its chart's piano beside its own tracks, when it's
    /// played and there's a chart.
    fn with_chart(&self, project: &ProjectState) -> Option<ProjectState> {
        chart_playback::with_piano(project, self.chart_piano.as_ref()?)
    }

    /// Play the song's chart by `piano` from now, or not at all.
    pub(crate) fn play_chart(&mut self, piano: Option<chart_playback::ChartPiano>, project: &ProjectState) {
        if self.chart_piano == piano {
            return;
        }
        // Its level is its fader's. Anything else is in the players of the
        // songs made ready, made as the chart was played then.
        let but_level =
            |piano: &Option<chart_playback::ChartPiano>| piano.clone().map(|piano| chart_playback::ChartPiano { gain: 1.0, ..piano });
        if but_level(&self.chart_piano) != but_level(&piano) {
            self.forget_players();
        }
        self.chart_piano = piano;
        self.heard = None;
        self.follow(project);
    }

    /// Hear `clips` from the grid from now, in place of what their tracks play.
    pub(crate) fn launch(&mut self, clips: clip_launch::Launcher, project: &ProjectState) {
        if self.clips == clips {
            return;
        }
        self.clips = clips;
        self.heard = None;
        self.follow(project);
    }

    /// The reference monitor as `monitor` says, `project` followed again
    /// with it (the reference's graph made again for another pair).
    pub(crate) fn monitor(&mut self, monitor: audio_device::ReferenceMonitor, project: &ProjectState) {
        if self.monitor == monitor {
            return;
        }
        self.monitor = monitor;
        self.heard = None;
        self.follow(project);
    }

    /// Hear the mix against its reference as `compared` says, from now.
    pub(crate) fn compare(&mut self, compared: reference_compare::Compared, project: &ProjectState) {
        if self.compared == compared {
            return;
        }
        let heard = self.compared.on || compared.on;
        self.set_compared(compared);
        if heard {
            self.follow(project);
        }
    }

    fn set_compared(&mut self, compared: reference_compare::Compared) {
        self.compared = compared;
        self.meters.measure_master_aside(compared.on);
        *self.compared_now.lock().unwrap_or_else(PoisonError::into_inner) = compared;
        self.heard = None;
    }

    /// Hear songs `by` from now: the song open followed again as it's now
    /// heard, the songs made ready let go (made as they were heard).
    pub(crate) fn hear(&mut self, by: setlist::Hearing, project: &ProjectState) {
        if self.hearing == by {
            return;
        }
        self.hearing = by;
        *self.hearing_now.lock().unwrap_or_else(PoisonError::into_inner) = by;
        self.heard = None;
        self.forget_players();
        self.follow(project);
    }

    /// Follow `project` as heard: make the graph `project-graph` describes
    /// for it (only what changed), tell each fader its track's mix and
    /// each player its items.
    #[tracing::instrument(skip_all, name = "mix.follow_heard")]
    fn follow_heard(&mut self, project: &ProjectState) {
        let mut files = crate::freeze::Files::default();
        let original = project;
        let frozen = crate::freeze::playback_for_mix(project, self.song_folder.as_deref(), &mut files);
        let project = frozen.as_ref().unwrap_or(project);
        // What the rig does when the transport stops (#1159): the lighting
        // outlet applies it from the stop's block, for every output.
        self.lights.set_on_stop(project.safety.on_stop);
        // A setlist's song coming in: its players swapped in, ready.
        if let Some(coming) = self.coming.take() {
            self.swap_players(coming, project);
        }
        let plays: Vec<Plays> = self
            .kinds
            .players()
            .map(|part| Plays {
                kind: part.kind(),
                outputs: part.outputs(),
            })
            .collect();
        let hosting = self.hosting.as_deref();
        let built_ins = &self.built_ins;
        let takes = |block: &signal::Block| Some(effects::takes(block, built_ins, hosting));
        let midi_out = |block: &signal::Block| effects::midi_out(block, built_ins);
        let key_in = |block: &signal::Block| effects::key_in(block, built_ins, hosting);
        let live_in = |block: &signal::Block| effects::live_in(block, built_ins, hosting);
        let makes = Makes {
            players: &plays,
            effect: &takes,
            midi_out: &midi_out,
            key_in: &key_in,
            live_in: &live_in,
        };
        let item_players = project_graph::ItemPlayers::new(project);
        let mut next = tracing::info_span!("mix.describe")
            .in_scope(|| item_players.describe(project, &makes, self.rendering == effect_making::Rendering::Live));
        // The open live taps, by edges off the strips' nodes.
        project_graph::place_taps(&mut next, project, &makes, self.taps.keys().copied());
        if let Some(how) = self.mastering.placed() {
            project_graph::place_mastering(&mut next, project, &makes, how);
        }
        // Leading a clock is the computer's setting, not the project's.
        if self.lead.leading.clock.is_some() || self.lead.leading.mtc.is_some() {
            next.connect_ordered(Role::Transport, "timeline", Role::ClockOut, "timeline");
        }
        self.give_states(project);
        // An effect given another processor (or state) is made again; so
        // is one run in a chain of its block whenever the block changes
        // (its values are in the chain it was made from), and one whose
        // chain is of another width now, or on a wide one whose pins or key
        // changed.
        let remade: Vec<Role> = self
            .effects
            .iter()
            .filter(|(id, node)| {
                project_graph::effects::find(&project.effects, **id).is_some_and(|run| {
                    let alone =
                        |block: &signal::Block| (!effects::by_its_processor(block, &self.built_ins)).then(|| effects::chain_of_one(block));
                    // A rig's profile edited keeps its patches: followed live below.
                    let live = matches!(&run.block.kind, signal::BlockKind::Signal(name) if name == "saturation")
                        || (node.patches.is_some() && crate::rig::same_patches(node.made.state.as_deref(), run.block.state.as_deref()));
                    // A hosted plug-in's new state is given to it live, below.
                    let given = node.instance.is_some() && hosted_state(run.block.state.as_deref()).is_some();
                    self.preparing
                        .as_ref()
                        .and_then(|loader| loader.arrival.as_ref())
                        .is_some_and(|(slot, _)| slot == *id)
                        || run.block.kind.processor() != node.made.kind.processor()
                        || (run.block.state != node.made.state && !live && !given)
                        || alone(&run.block) != alone(&node.made)
                        || self.laid(project, run.owner, &run.block) != node.laid
                })
            })
            .map(|(id, _)| Role::Effect(*id))
            .collect();
        if !remade.is_empty() {
            self.carry(&remade, project);
            let gone = Changes {
                remove: remade,
                add: Vec::new(),
                disconnect: Vec::new(),
                connect: Vec::new(),
            };
            if let Err(why) = self.change(&gone, project) {
                self.fault(&why);
            }
            self.applied = self.applied.with(&gone);
            self.uncommitted = true;
        }
        let changes = self.applied.diff(&next);
        // Until the song rolled into lands, only what's its alone follows it.
        let made = self.levels_wait.then(|| {
            let effect = |role: &Role| match role {
                Role::Effect(id) => Some(*id),
                _ => None,
            };
            changes.add.iter().filter_map(effect).collect::<std::collections::BTreeSet<_>>()
        });
        if self.loading.loading() {
            self.plan_effects(&changes.add, project);
        }
        if !changes.is_empty() {
            // The graph grows to fit (it is never full); anything else
            // refused is a fault in what the engine was asked to build:
            // kept for the app to show, never a panic of the engine.
            if let Err(why) = self.change(&changes, project) {
                self.fault(&why);
            }
            self.applied = next;
            self.uncommitted = true;
        }
        self.follow_monitors(project);
        self.follow_rigs();
        self.follow_sides(project);
        // Busy only while the real-time side hasn't run since several
        // changes; what's staged goes with the next commit.
        if self.uncommitted && self.commit() {
            self.uncommitted = false;
        }
        self.follow_quiet(project);
        if made.is_none() {
            self.live.follow(project);
            self.follow_inputs(project);
            self.follow_levels(project);
        }
        let by_track = document::ByTrack::new(project);
        self.follow_values(project, &plays, made.as_ref(), &by_track, &item_players);
        // An edit may have given a rig its first look-ahead: somebody
        // playing through it is given a way past it.
        if self.a_rig_holds_somebody_up() {
            self.follow_monitors(project);
            self.follow_rigs();
            if self.uncommitted && self.commit() {
                self.uncommitted = false;
            }
        }
        self.release_gone();
        // An item edit on a processed track can change several player schedules.
        // The single-player shortcut is only valid on unpartitioned songs.
        self.previous = (self.heard.is_none() && made.is_none() && item_players.is_empty()).then(|| {
            Box::new(document::Last {
                preview: None,
                by_track,
                original: original.clone(),
                frozen,
                files,
            })
        });
    }

    /// Each effect that takes a new state while it plays is given its
    /// block's. One that refuses it still has the old one, so it is made
    /// again.
    fn give_states(&mut self, project: &ProjectState) {
        for (id, node) in &mut self.effects {
            let Some(take) = &node.take_state else { continue };
            let Some(run) = project_graph::effects::find(&project.effects, *id) else {
                continue;
            };
            if run.block.kind.processor() == node.made.kind.processor()
                && run.block.state != node.made.state
                && take(run.block.state.as_deref())
            {
                node.made.state.clone_from(&run.block.state);
                node.restated = true;
            }
        }
    }

    /// Every effect's values, the lighting and the players' items, as
    /// `project` has them. Given `made` (a song rolled into, the one before
    /// playing out), of what both have nothing: the effects made for the
    /// new one, and its players.
    fn follow_values(
        &mut self,
        project: &ProjectState,
        plays: &[Plays],
        made: Option<&std::collections::BTreeSet<Effect>>,
        by_track: &document::ByTrack,
        item_players: &project_graph::ItemPlayers,
    ) {
        for (run, control) in &mut self.phases {
            if let Some((on, db, lanes)) = run.settings(project, strips::played) {
                control.follow(on, db, lanes);
            }
        }
        let shared = |id: &Effect| made.is_some_and(|made| !made.contains(id));
        let rolling = self.transport_clock.sent().playing;
        let effects_span = tracing::info_span!("mix.effects", effects = self.effects.len()).entered();
        for (id, node) in &mut self.effects {
            if shared(id) {
                continue;
            }
            let Some(run) = project_graph::effects::find(&project.effects, *id) else {
                continue;
            };
            if let Some(controller) = &node.controller {
                if self.rendering == effect_making::Rendering::Live {
                    controller.playback_learning(follows_playback(project, run.owner, &node.made));
                }
                controller.collect();
            }
            let mut told = false;
            // A hosted plug-in's state changed (an undo, a preset, another
            // copy's edit): given to it as it runs, before its values and
            // envelopes, which it would put back. One it just gave the
            // document is its own already.
            let mut loaded = false;
            if let (Some(instance), Some(hosting)) = (node.instance, &self.hosting)
                && run.block.state != node.made.state
                && let Some(bytes) = hosted_state(run.block.state.as_deref())
            {
                if node.kept != run.block.state {
                    let wanted = run.block.kind.processor();
                    let playing = hosting.host.instance(instance).map_or_else(|_| wanted.clone(), |now| now.plugin);
                    match hosting.host.load_state(instance, effects::state_for(&wanted, &playing, bytes)) {
                        Ok(()) => {
                            loaded = true;
                            told = true;
                            node.before.clear();
                            node.automated.clear();
                        }
                        Err(why) => {
                            tracing::warn!(node = ?id, plugin = %playing, %why, "a plug-in refused its state: it plays on as it was")
                        }
                    }
                    if node.opened.is_some() {
                        use base64::Engine as _;
                        node.opened = hosting
                            .host
                            .save_state(instance)
                            .ok()
                            .map(|state| (run.block.state.clone(), base64::engine::general_purpose::STANDARD.encode(state.0)));
                    }
                } else {
                    // The window already set these. An envelope still owes
                    // its parameter the value from before it took over.
                    node.before.retain(|key, _| node.automated.contains(key));
                }
                node.kept = None;
                node.made.state.clone_from(&run.block.state);
                node.made.params.clear();
                if let Some(controller) = &node.controller {
                    controller.touch();
                }
            }
            let envelopes = match &node.controller {
                Some(_) => envelopes_of(project, *id, node),
                None => Vec::new(),
            };
            let routes = routes_of(project, *id, node);
            node.held_delay = rolling && node.compensated() != 0;
            node.bypass_lane = envelopes.iter().any(|(place, _)| *place == effect_slot::BYPASS_LANE);
            let hosted = node.instance.zip(self.hosting.as_ref());
            let automated: std::collections::BTreeSet<String> = match hosted {
                Some(_) => {
                    let swung = routes.iter().map(|routed| routed.lane);
                    let moved = envelopes.iter().map(|(place, _)| *place).chain(swung);
                    moved
                        .filter(|place| *place < effect_slot::DEPTH_LANES)
                        .map(|place| place.to_string())
                        .collect()
                }
                None => std::collections::BTreeSet::new(),
            };
            let moved = automated != node.automated;
            let hosted = hosted.filter(|_| moved || run.block.params != node.made.params);
            // Before its envelopes move them.
            if let Some((instance, hosting)) = hosted {
                node.remember(&run.block.params, &automated, instance, &hosting.host);
            }
            // Its automation, sent when it changed. At rest it takes none: it
            // goes when it's heard again.
            if !self.parked_effects.contains_key(id) {
                let lanes = swung(project, *id, node, envelopes, routes, &self.hands);
                if loaded && lanes.0 == node.lanes {
                    // The same, but told again over the state just loaded.
                    node.lanes.clear();
                }
                node.play(lanes);
            }
            if let Some((instance, hosting)) = hosted {
                node.give_back(&run.block.params, &automated, instance, &hosting.host);
            }
            // An envelope gone from a value the block sets: that value again.
            let uncovered = node
                .automated
                .iter()
                .any(|key| !automated.contains(key) && run.block.params.contains_key(key));
            if moved {
                node.automated = automated;
                // What it's given back wakes it.
                if let Some(controller) = &node.controller {
                    controller.touch();
                }
            }
            if uncovered || std::mem::take(&mut node.restated) || run.block.params != node.made.params {
                told = true;
                let mut values = std::borrow::Cow::Borrowed(&run.block.params);
                if !node.automated.is_empty() {
                    values.to_mut().retain(|key, _| !node.automated.contains(key));
                }
                if let Some(latency) = (node.parameters)(&values) {
                    node.latency = latency;
                }
                // New values wake an effect asleep.
                if let Some(controller) = &node.controller {
                    controller.touch();
                }
                node.made.params.clone_from(&run.block.params);
            }
            // A rig's profile edited: its patches follow, nothing made again
            // (a patch the audio side hasn't taken yet: the next follow).
            if let Some(control) = &node.patches
                && run.block.state != node.made.state
                && crate::rig::follow_state(control.as_ref(), node.made.state.as_deref(), run.block.state.as_deref())
            {
                node.made.state.clone_from(&run.block.state);
            }
            if let Some(patches) = &node.patches {
                node.latency = if node.lined_up == Some(true) { patches.holds_back() } else { 0 };
            }
            // A hosted plug-in's latency is its own, and may be another now
            // (one that changes it by itself is asked on the report timer).
            if told
                && let (Some(instance), Some(hosting)) = (node.instance, &self.hosting)
                && let Ok(now) = hosting.host.instance(instance)
            {
                node.latency = now.latency.0;
            }
            if let Some(pending) = &node.pending_insert {
                pending.store(run.on, std::sync::atomic::Ordering::Relaxed);
            }
            node.on = run.on;
            let compensated = node.compensated();
            if let Some(controller) = &node.controller {
                controller.follow_compensated(run.on, run.wet, compensated);
            }
            if let Some(at) = self.nodes.get(&Role::Effect(*id))
                && self.graph.latency_of(*at) != Some(compensated)
                && self.graph.set_latency(*at, compensated).is_ok()
            {
                self.uncommitted = true;
            }
        }
        drop(effects_span);
        self.follow_rigs();
        self.follow_monitor_delays();
        if self.uncommitted && self.commit() {
            self.uncommitted = false;
        }
        let envelopes = strips::item_envelopes(project);
        let song = Song {
            tempo: &project.tempo,
            timebases: &project.timebases,
            envelopes: &envelopes,
        };
        if self.players.keys().any(|(_, kind)| *kind == lighting_item::KIND) {
            // The stage made again only when what it's made of changed: set,
            // the whole show is built again (an edit to anything else, a
            // strip's volume, built it every time: 0.8 s on a light show).
            // On the paired venue's rig (features/lighting/WIRING.md): a
            // venue edited is a stage made again too.
            let rig = show_import::pairing::rig(project);
            let of_this = |(patch, fixtures, show): &(patch::Patch, fixture::FixtureLibrary, show::ShowDocument)| {
                *patch == *rig.patch && *fixtures == *rig.fixtures && *show == *rig.show
            };
            let same = self.lit_at == self.effects_changed && self.lit_from.as_ref().is_some_and(of_this);
            let ahead = self
                .lit_next
                .take()
                .filter(|next| next.at == self.effects_changed && of_this(&next.from));
            let made_here = (!same && ahead.is_none()).then(|| {
                let mut stage = show_cook::Stage::from_project(&rig.patch, &rig.fixtures, &rig.show);
                if let Some(library) = &self.effect_library {
                    library.0.with(|playing| lay_library(&mut stage, playing, library.0.last_good()));
                }
                stage
            });
            if made.is_some() {
                // The one before is still lit: made now, taken as it ends.
                self.lit_next = ahead.or_else(|| {
                    made_here.map(|stage| LitNext {
                        from: (
                            rig.patch.clone().into_owned(),
                            rig.fixtures.clone().into_owned(),
                            rig.show.clone().into_owned(),
                        ),
                        at: self.effects_changed,
                        stage,
                    })
                });
            } else if let Some(mut stage) = ahead.map(|next| next.stage).or(made_here).filter(|_| !same) {
                stage.music = self.music(project, stage.per_frame.is_some());
                self.lit_at = self.effects_changed;
                self.lighting.set(stage, &rig.show.lists);
                self.lit_from = Some((
                    rig.patch.clone().into_owned(),
                    rig.fixtures.clone().into_owned(),
                    rig.show.clone().into_owned(),
                ));
            } else {
                // The same stage: what its per-frame effects hear, if the
                // song's hits, sections or analysis changed.
                let music = self.music(project, self.lighting.get().stage.per_frame.is_some());
                self.lighting.set_music(music);
            }
            if made.is_none() {
                self.lighting.set_safety(&rig.safety);
                // What an on-stop leaves where it is: nothing, unless the rules
                // ask it to keep heads or limit where they point.
                self.lights.set_steady(super::lighting::steady_channels(&rig));
                let stage = self.lighting.get().stage.clone();
                let kept_out = show_cook::live_items::kept_out(&stage, &rig.safety);
                self.lights.set_heads(super::lighting::wire_heads(&stage, &kept_out));
                self.lights.set_dark(show_cook::live_items::dark(&stage, &rig.safety));
                self.lighting.set_desk(&rig.show.desk, &rig.show.palettes);
            }
        }
        // Every track's lighting player follows, then the show is built once.
        let hold = self.lighting.hold();
        let mut checked = std::mem::take(&mut self.checked);
        let swapped = std::mem::take(&mut self.swapped);
        if made.is_some() {
            // The lights follow only as the song lands.
            self.swapped = swapped.iter().copied().filter(|(_, kind)| *kind == lighting_item::KIND).collect();
        }
        self.read_claims(project);
        let following_span = tracing::info_span!("mix.followed").entered();
        let mut schedules = item_players.schedules();
        let following: Vec<_> = self
            .players
            .iter()
            .filter(|((id, kind), _)| !swapped.contains(&(*id, *kind)) && (made.is_none() || *kind != lighting_item::KIND))
            .map(|((id, kind), player)| {
                // A plug-in playing the track's notes from its timeline isn't
                // sent them too; live input still reaches it.
                let claimed = *kind == midi_item::KIND && self.claimed.contains(id);
                (
                    (*id, *kind, player),
                    if claimed {
                        Vec::new()
                    } else {
                        schedules.for_player(*id, kind, |track| {
                            pieces(
                                project,
                                (track, kind),
                                plays,
                                &self.kinds,
                                &mut checked,
                                &self.strikes,
                                by_track.on(project, track),
                            )
                        })
                    },
                )
            })
            .collect();
        if self.loading.loading() {
            // What the audio players are about to open: the load's media.
            let sounding = following
                .iter()
                .flat_map(|(_, items)| items)
                .filter(|item| item.kind == audio_item::KIND);
            let sources: Vec<_> = sounding
                .filter_map(|item| audio_item::AudioItem::from_data(&item.data))
                .map(|audio| audio.source)
                .collect();
            self.loading.plan_media(&sources);
        }
        drop(following_span);
        self.remaining.pending.clear();
        for ((id, kind, player), sounding) in following {
            let pending = kind == audio_item::KIND && !self.remaining.complete.contains(&id);
            let items: Vec<_> = sounding
                .iter()
                .filter(|item| !pending || self.opening_at.is_none_or(|at| opening_audio(item.position, item.length, at)))
                .collect();
            let deferred = items.len() != sounding.len();
            let _span = tracing::info_span!("mix.player", items = items.len()).entered();
            player.follow(&items, &song);
            if deferred {
                self.remaining.pending.insert(id, sounding);
            }
        }
        if self.opening_at.is_some() {
            self.remaining.song = Some((project.tempo.clone(), project.timebases.clone(), envelopes.clone()));
        }
        for (id, (_, player)) in &self.parked_lights {
            if made.is_none() && !self.players.contains_key(&(*id, lighting_item::KIND)) {
                player.follow(&[], &song);
            }
        }
        self.give_timelines(project, &song, plays, &mut checked, made);
        if made.is_none() {
            self.give_chords(project);
        }
        self.checked = checked;
        drop(hold);
    }

    /// The song's chords given to the effects that follow them, when they or
    /// the chords are new. The chart is read only while there is one.
    fn give_chords(&mut self, project: &ProjectState) {
        if self.effects.values().all(|node| node.chords.is_none()) {
            return;
        }
        let item = chart_editing::chart_item(project);
        let from = ChordsFrom {
            chart: project.chart.clone(),
            item: item.map(|item| item.data.clone()),
            tempo: project.tempo.clone(),
            key: project.key.clone(),
        };
        if self.chords.as_ref().is_none_or(|(read, _)| *read != from) {
            let item = item.and_then(|item| midi_item::MidiItem::from_data(&item.data));
            let spans = chart_reader::chords_written(&project.chart, item.as_ref(), Some(&project.tempo))
                .into_iter()
                .filter_map(|chord| {
                    let (root, notes) = chart_reader::chord_pitches(&chord.name, project.key.key_at(chord.start))?;
                    let chord_notes = pitch_correction::Chord {
                        root,
                        notes: pitch_correction::Notes(notes),
                    };
                    Some(pitch_correction::ChordSpan {
                        start: chord.start,
                        end: chord.end,
                        chord: chord_notes,
                    })
                })
                .collect();
            self.chords = Some((from, spans));
            self.effects.values_mut().for_each(|node| node.chords_given = false);
        }
        let Some((_, spans)) = &self.chords else { return };
        for node in self.effects.values_mut().filter(|node| !node.chords_given) {
            node.chords_given = node.chords.as_ref().is_none_or(|take| take(spans.clone()));
        }
    }

    /// Every hosted plug-in on a track given its track's timeline (its MIDI
    /// as it plays, whatever the claim; `host-timeline/1`). A timeline the
    /// same as the last moves nothing.
    fn give_timelines(
        &self,
        project: &ProjectState,
        song: &Song<'_>,
        plays: &[Plays],
        checked: &mut std::collections::HashMap<usize, (String, item::KindData, bool)>,
        made: Option<&std::collections::BTreeSet<Effect>>,
    ) {
        let Some(feed) = self.hosting.as_ref().and_then(|hosting| hosting.feed.as_ref()) else {
            return;
        };
        for (id, node) in &self.effects {
            if made.is_some_and(|made| !made.contains(id)) {
                continue;
            }
            let Some(instance) = node.instance else { continue };
            let timeline = track_of(project, *id).and_then(|track| {
                let items = followed(project, (track, midi_item::KIND), plays, &self.kinds, checked, &self.strikes);
                midi_item_player::timeline(&items.iter().collect::<Vec<_>>(), song)
            });
            // The song's: its regions, and the loop while it plays round.
            let qn = |seconds: f64| song.tempo.beats_at(time::Seconds(seconds)).0;
            let timeline = timeline.map(|timeline| plugin_host::TrackTimeline {
                loop_qn: self.looping.map(|(start, end)| (qn(start), qn(end))),
                regions: project
                    .marks
                    .regions()
                    .iter()
                    .map(|region| plugin_host::TimelineRegion {
                        start_qn: qn(region.start),
                        end_qn: qn(region.end),
                    })
                    .collect(),
                ..timeline
            });
            // A host that can't take it now is given it again on the next follow.
            let _ = feed.set_timeline(instance, timeline);
        }
    }

    /// The transport's loop now (seconds; `None` while it doesn't loop):
    /// whether that changed (the timelines are given again on the next
    /// follow).
    pub(crate) fn set_looping(&mut self, looping: Option<(f64, f64)>) -> bool {
        let changed = self.looping != looping;
        self.looping = looping;
        changed
    }

    /// A loop changes only the landing in each player and the boundaries
    /// given to hosted instruments. Use the song those players are playing.
    /// Document changes have their own follow under this same lock.
    pub(crate) fn follow_loop(&mut self, current: impl FnOnce() -> ProjectState) {
        let Some(last) = self.previous.as_ref().filter(|_| {
            self.coming.is_none() && self.swapped.is_empty() && self.opening_at.is_none() && !self.uncommitted && !self.loading.loading()
        }) else {
            return self.follow(&current());
        };
        if self.hosting.as_ref().is_some_and(|host| host.feed.is_some()) && self.effects.values().any(|node| node.instance.is_some()) {
            let project = last.frozen.as_ref().unwrap_or(&last.original);
            let song = Song {
                tempo: &project.tempo,
                timebases: &project.timebases,
                envelopes: &strips::item_envelopes(project),
            };
            let plays: Vec<_> = self
                .kinds
                .players()
                .map(|part| Plays {
                    kind: part.kind(),
                    outputs: part.outputs(),
                })
                .collect();
            let mut checked = std::mem::take(&mut self.checked);
            self.give_timelines(project, &song, &plays, &mut checked, None);
            self.checked = checked;
        }
        if let Some((start, _)) = self.looping {
            self.players.values().for_each(|player| player.land_loop(start));
        }
    }

    /// Which tracks' hosted plug-ins have claimed their timeline's playback
    /// now: whether that changed (the tracks' players then follow again).
    ///
    /// As each said when last asked (`said`, on the report timer); one just
    /// made is asked here.
    pub(crate) fn read_claims(&mut self, project: &ProjectState) -> bool {
        let Some(feed) = self.hosting.as_ref().and_then(|hosting| hosting.feed.clone()) else {
            return false;
        };
        let mut claimed_by = std::collections::BTreeSet::new();
        let mut said = BTreeMap::new();
        for (id, node) in &self.effects {
            let Some(instance) = node.instance else { continue };
            let claims = match self.claims.get(&instance) {
                Some(claims) => *claims,
                None => feed.playback_claimed(instance).unwrap_or(false),
            };
            said.insert(instance, claims);
            if claims {
                claimed_by.insert(*id);
            }
        }
        self.claims = said;
        let claimed: std::collections::BTreeSet<TrackId> = claimed_by.iter().filter_map(|id| track_of(project, *id)).collect();
        let changed = claimed != self.claimed;
        self.claimed = claimed;
        self.claimed_by = claimed_by;
        changed
    }

    /// The players of `song` (its folder as the disk names it; `folder` the
    /// same as the setlist names it, `project` its project) made ready:
    /// added to the graph parked, each following its items. Its media is
    /// loaded already (`prepare_song`). Nothing for the song open, or one
    /// ready already; lighting's are left to the switch.
    pub(crate) fn prepare_players(&mut self, song: std::path::PathBuf, folder: &std::path::Path, project: &ProjectState) {
        if self.open_song.as_ref() == Some(&song) || self.ready.contains_key(&song) {
            return;
        }
        let heard = self.heard_ahead(project);
        let project = heard.as_ref().unwrap_or(project);
        let plays: Vec<Plays> = self
            .kinds
            .players()
            .map(|part| Plays {
                kind: part.kind(),
                outputs: part.outputs(),
            })
            .collect();
        let envelopes = strips::item_envelopes(project);
        let tune = Song {
            tempo: &project.tempo,
            timebases: &project.timebases,
            envelopes: &envelopes,
        };
        let mut wanted: Vec<(TrackId, &'static str)> = Vec::new();
        for track in project.tracks.all() {
            for part in &plays {
                if part.kind != lighting_item::KIND && project_graph::plays_kind(project, track.id, part.kind) {
                    wanted.push((track.id, part.kind));
                }
            }
        }
        let mut checked = std::mem::take(&mut self.checked);
        let item_players = project_graph::ItemPlayers::new(project);
        wanted.extend(item_players.addresses().map(|address| (address, audio_item::KIND)));
        let mut schedules = item_players.schedules();
        let mut set = Players::new();
        for (track, kind) in wanted {
            let Some(part) = self.kinds.players().find(|part| part.kind() == kind) else {
                continue;
            };
            let (processor, player) = part.player();
            let Ok(node) = self.graph.add_boxed(processor) else { continue };
            // Parked from its first commit: made ready, never run until heard.
            let _ = self.graph.park(node, true);
            let mut sounding = from_folder(
                schedules.for_player(track, kind, |track| {
                    followed(project, (track, kind), &plays, &self.kinds, &mut checked, &self.strikes)
                }),
                folder,
            );
            // Its takes as recorded till they've been heard for it
            // ([`follow_prepared`](Self::follow_prepared)): asked for here
            // they'd be heard as the open song's, and kept in its folder.
            for item in &mut sounding {
                if let Some(tuning) = vocal_tuning::Tuning::from_data(&item.data).filter(vocal_tuning::Tuning::is_heard) {
                    item.data = vocal_tuning::Tuning { bypass: true, ..tuning }.write_into(&item.data);
                }
            }
            player.follow(&sounding.iter().collect::<Vec<_>>(), &tune);
            set.insert((track, kind), (node, player));
        }
        self.checked = checked;
        self.ready.insert(song, set);
        // Committed with the next change (the switch's, at the latest):
        // parked, nothing runs them before.
        self.uncommitted = true;
    }

    /// What was kept back while a song rolled in ([`Mix::levels_wait`]) is
    /// the open song's from here, and what only the one before used goes.
    pub(crate) fn levels_land(&mut self, project: &ProjectState) {
        self.levels_wait = false;
        // Its levels first: they're heard from here.
        let leaving = std::mem::take(&mut self.leaving);
        self.follow(project);
        for leaving in leaving {
            self.let_leave(leaving);
        }
        self.release_gone();
    }

    /// Have the plug-ins that crashed made again at the next
    /// [`follow`](Self::follow): whether there are any. One that goes on
    /// crashing is blocked by its host, and isn't made.
    pub(crate) fn make_crashed_again(&mut self, now: &BTreeMap<InstanceId, PluginSays>) -> bool {
        let mut any = false;
        self.tried_again.retain(|id| self.effects.contains_key(id));
        // Not while a song is rolled into: the next report has them.
        for (id, node) in self.effects.iter_mut().filter(|_| !self.levels_wait) {
            // Crashed since, or as its song came in: that one is tried once
            // more, as its host doesn't count it towards blocking it.
            let crashed = match &node.status {
                EffectStatus::Unavailable {
                    why: effect_making::Unmade::Host { error },
                } => matches!(error, plugin_host::PluginError::Crashed { .. }) && self.tried_again.insert(*id),
                _ => node
                    .instance
                    .and_then(|instance| now.get(&instance))
                    .is_some_and(|said| said.crashed),
            };
            if crashed {
                tracing::warn!(effect = %node.made.kind.processor(), "a plug-in crashed: made again");
                node.made.kind = signal::BlockKind::Signal(String::new());
                any = true;
            }
        }
        any
    }

    /// The plug-ins of nodes gone from the graph let go of, on a thread of
    /// its own: each waits for its plug-in to close. Kept while the graph
    /// without them isn't the one playing yet.
    pub(crate) fn release_gone(&mut self) {
        if self.uncommitted || self.graph.is_holding() {
            return;
        }
        let gone = std::mem::take(&mut self.released);
        let Some(host) = self.hosting.as_ref().map(|hosting| Arc::clone(&hosting.host)) else {
            return;
        };
        if gone.is_empty() {
            return;
        }
        let release = move || {
            // The block playing now may be the last with them.
            std::thread::sleep(std::time::Duration::from_millis(200));
            for instance in gone {
                // A host that lost it has nothing to free.
                let _ = host.release(instance);
            }
        };
        if let Err(why) = std::thread::Builder::new().name("plug-ins let go".into()).spawn(release) {
            tracing::warn!(%why, "no thread to let plug-ins go: they stay loaded");
        }
    }

    /// `leaving` let go of: now, or, the song before playing out, as it ends.
    fn leave(&mut self, leaving: Leaving) {
        if self.levels_wait {
            self.leaving.push(leaving);
        } else {
            self.let_leave(leaving);
        }
    }

    fn let_leave(&mut self, leaving: Leaving) {
        match leaving {
            Leaving::Tap(tap) => {
                self.live.control.untap(tap);
            }
            Leaving::Out(out) => {
                self.live.control.unout(out);
            }
            // Silent at once: the node leaves the graph at the commit's
            // block, which Buffer Guard may take a while to reach (it plays
            // what it rendered ahead first).
            Leaving::Input(controller) => controller.follow(device_input::Hearing {
                channel: 0,
                pair: false,
                heard: device_input::Heard::Never,
            }),
            // Once the graph without it is committed ([`release_gone`](Self::release_gone)).
            Leaving::Instance(instance) => self.released.push(instance),
            // Unless the song come to has made its own since.
            Leaving::Lights if !self.nodes.contains_key(&Role::LightingOutlet) => self.lights.set(None),
            Leaving::Picture(track) if !self.nodes.contains_key(&Role::VideoOutlet(track)) => {
                self.pictures.lock().unwrap_or_else(PoisonError::into_inner).remove(&track);
            }
            Leaving::Lights | Leaving::Picture(_) => {}
        }
    }

    /// The click, the master and every track's fader, trim and sends, as
    /// `project` has them.
    /// Do not let an unfinished insert leak dry audio through the track,
    /// a pre-fader send or a sidechain. Bypassed inserts can still pass.
    pub(crate) fn loading_strips(&self, project: &ProjectState) -> (std::collections::BTreeSet<TrackId>, bool) {
        let mut tracks = std::collections::BTreeSet::new();
        let mut master = false;
        for (id, node) in &self.effects {
            if !matches!(&node.status, EffectStatus::Unavailable {why} if why.is_scanning()) {
                continue;
            }
            let Some(run) = project_graph::effects::find(&project.effects, *id).filter(|run| run.on) else {
                continue;
            };
            match run.owner {
                effect_chains::Owner::Track(track) | effect_chains::Owner::Input(track) => {
                    tracks.insert(track);
                }
                effect_chains::Owner::Item(item) => {
                    if let Some(found) = project.items.get(item) {
                        tracks.insert(found.track);
                    }
                }
                effect_chains::Owner::Master | effect_chains::Owner::Monitoring | effect_chains::Owner::Mastering => master = true,
            }
        }
        (tracks, master)
    }

    /// A missing insert already has the right ports and pass-through
    /// processor. Release its temporary silence permanently, including on
    /// later bypass changes, and refresh any muted tracks, sends and master.
    pub(super) fn finish_missing(&mut self, project: &ProjectState, slots: &[Effect], rebuilding: bool) {
        for &id in slots {
            let Some(node) = self.effects.get_mut(&id) else { continue };
            if let Some(waiting) = node.pending_insert.take() {
                waiting.store(false, std::sync::atomic::Ordering::Relaxed);
            }
            let why = effects::Unmade::Host {
                error: plugin_host::PluginError::NoSuchPlugin {
                    id: node.made.kind.processor().to_string(),
                },
            };
            if let Some(run) = project_graph::effects::find(&project.effects, id) {
                let (stage, shown) = loaded_as(&node.made, &self.built_ins, self.hosting.as_deref(), run.owner, project);
                self.loading
                    .problem_once(stage, &shown, loading::ProblemKind::Unavailable, why.to_string());
                self.loading.item_once(stage, &shown, 0);
            }
            node.status = EffectStatus::Unavailable { why };
        }
        if !rebuilding {
            self.follow_levels(project);
            self.follow_sides(project);
        }
    }

    /// The set's stems so, from now; a song rolled in has them as it lands.
    pub(crate) fn mix_stems(&mut self, stems: &[setlist::StemMix], project: &ProjectState) {
        if self.stems == stems {
            return;
        }
        self.stems = stems.to_vec();
        if !self.levels_wait {
            self.follow(project);
        }
    }

    /// The set's own patches for its synths, from now; a song rolled in has
    /// them as it lands.
    pub(crate) fn play_patches(&mut self, patches: &[setlist::PatchOverride], project: &ProjectState) {
        if self.live.patches == patches {
            return;
        }
        self.live.patches = patches.to_vec();
        if !self.levels_wait {
            self.live.follow(project);
        }
    }

    fn follow_levels(&mut self, project: &ProjectState) {
        let (loading, waiting) = self.loading_strips(project);
        self.metronome.follow(&project.tempo);
        // Reference mode is the references alone: no click.
        self.metronome
            .silence(self.following || self.heard_beside || self.hearing == setlist::Hearing::Reference);
        let mut master = strips::master_settings(project);
        master.silent |= waiting || self.following || (self.hearing.is_reference() && !self.monitor.on);
        self.master.follow(master, strips::master_lanes(project));
        for (id, fader) in &mut self.faders {
            let mut settings = with_stems(&self.stems, project, *id, strips::track_settings(project, *id));
            settings.silent |= loading.contains(id);
            fader.follow_track(settings, project, *id);
        }
        for (id, fader) in &mut self.pre_faders {
            fader.follow(strips::PRE_FX, strips::pre_fx_lanes(project, *id));
        }
        for (id, trim) in &mut self.trims {
            trim.follow(strips::trim_settings(project, *id), strip_fader::Lanes::default());
        }
        for (id, send) in &mut self.sends {
            let mut settings = strips::send_settings(project, *id);
            settings.silent |= project.routing.send(*id).is_some_and(|route| loading.contains(&route.from));
            send.follow(settings, strips::send_lanes(project, *id));
        }
    }

    /// Whether the song in `folder` has its players made ready, or is in
    /// the session open: it comes in whole on one block, the song open playing until then.
    pub(crate) fn is_ready(&self, folder: &std::path::Path) -> bool {
        let ready = |folder: &std::path::Path| self.ready.contains_key(folder) || self.open_song.as_deref() == Some(folder);
        ready(folder) || folder.canonicalize().is_ok_and(|disk| ready(&disk))
    }

    /// `project` made ready as it will be heard: in reference mode, its
    /// references alone; none of its sound while another app plays it;
    /// otherwise with its chart, when charts are played.
    fn heard_ahead(&self, project: &ProjectState) -> Option<ProjectState> {
        if self.heard_beside {
            Some(reference_playback::without_its_sound(project, |kind| {
                Self::sounds(&self.kinds, kind)
            }))
        } else if self.hearing.is_reference() {
            Some(reference_playback::reference_playback(
                project,
                |kind| Self::sounds(&self.kinds, kind),
                self.hearing.guide(),
            ))
        } else {
            self.with_chart(project)
        }
    }

    /// `song`'s audio players made ready told again what to play: its tuned
    /// takes have been heard since. Nothing once it's come in.
    pub(crate) fn follow_prepared(&mut self, song: &std::path::Path, folder: &std::path::Path, project: &ProjectState) {
        let Some(set) = self.ready.get(song) else { return };
        let heard = self.heard_ahead(project);
        let project = heard.as_ref().unwrap_or(project);
        let plays: Vec<Plays> = self
            .kinds
            .players()
            .map(|part| Plays {
                kind: part.kind(),
                outputs: part.outputs(),
            })
            .collect();
        let envelopes = strips::item_envelopes(project);
        let tune = Song {
            tempo: &project.tempo,
            timebases: &project.timebases,
            envelopes: &envelopes,
        };
        let mut checked = std::mem::take(&mut self.checked);
        let item_players = project_graph::ItemPlayers::new(project);
        let mut schedules = item_players.schedules();
        for ((track, kind), (_, player)) in set.iter().filter(|((_, kind), _)| *kind == audio_item::KIND) {
            let sounding = from_folder(
                schedules.for_player(*track, kind, |track| {
                    followed(project, (track, kind), &plays, &self.kinds, &mut checked, &self.strikes)
                }),
                folder,
            );
            player.follow(&sounding.iter().collect::<Vec<_>>(), &tune);
        }
        self.checked = checked;
    }

    /// The players of `song` (its folder as the disk names it) made ready,
    /// or kept since it was left, let go.
    pub(crate) fn forget_players_of(&mut self, song: &std::path::Path) {
        let Some(set) = self.ready.remove(song) else { return };
        let project = ProjectState::default();
        let nothing = Song::new(&project.tempo, &project.timebases);
        for (_, (node, player)) in set {
            // What it held of its files goes now, itself at the commit.
            player.follow(&[], &nothing);
            let _ = self.graph.remove(node);
        }
        self.uncommitted = true;
        if self.commit() {
            self.uncommitted = false;
        }
    }

    /// Every song's players made ready let go (another setlist opened).
    pub(crate) fn forget_players(&mut self) {
        for (_, set) in std::mem::take(&mut self.ready) {
            for (_, (node, _)) in set {
                // Parked, so connected to nothing that runs; gone at the commit.
                let _ = self.graph.remove(node);
            }
        }
        self.uncommitted = true;
    }

    /// The song `coming` (its folder as the disk names it) is about to open
    /// in place of `project`: what plays of `project`'s items goes. Nothing
    /// when it's the song open already.
    pub(crate) fn leave_song(&mut self, coming: &std::path::Path, project: &ProjectState) {
        if self.open_song.as_deref() != Some(coming) {
            self.forget_items(project);
        }
    }

    /// Every player but lighting's (they play no files, and a rig shouldn't
    /// go dark for it) told it has nothing to play: what it held open of the
    /// last song is let go, and the next follow tells it the next one's. The
    /// graph stays as it is: with no block run, only so many changes to it
    /// may wait ([`GraphError::Busy`]), and one more left the song unheard.
    fn forget_items(&self, project: &ProjectState) {
        let envelopes = strips::item_envelopes(project);
        let nothing = Song {
            tempo: &project.tempo,
            timebases: &project.timebases,
            envelopes: &envelopes,
        };
        for ((_, kind), player) in &self.players {
            if *kind != lighting_item::KIND {
                player.follow(&[], &nothing);
            }
        }
    }

    /// `coming`'s players in for the song open's: the song open's parked,
    /// cut from everything, and kept ready for its coming back; the
    /// incoming set unparked, connected by the description that follows.
    #[tracing::instrument(skip_all, name = "mix.swap_players")]
    fn swap_players(&mut self, coming: std::path::PathBuf, project: &ProjectState) {
        let leaving = self.open_song.replace(coming.clone());
        let Some(incoming) = self.ready.remove(&coming) else {
            // Not made ready: its own are made by the follow under way. The
            // last song's go first, or one of the same recording name would
            // keep the other folder's.
            if leaving.as_ref() != Some(&coming) {
                self.forget_items(project);
            }
            return;
        };
        let mut gone: Vec<Role> = Vec::new();
        let mut cut: Vec<graph::Connection<Role>> = Vec::new();
        let mut kept = Players::new();
        let outgoing: Vec<(TrackId, &'static str)> = self
            .players
            .keys()
            .copied()
            .filter(|(_, kind)| *kind != lighting_item::KIND)
            .collect();
        self.tidy_let_go();
        for key in outgoing {
            let role = Role::Player { track: key.0, kind: key.1 };
            self.let_go(role, &[]);
            let (Some(node), Some(player)) = (self.nodes.remove(&role), self.players.remove(&key)) else {
                continue;
            };
            for connection in self.applied.connections().iter().filter(|c| c.from == role || c.to == role) {
                let (from, to) = (
                    if connection.from == role {
                        Some(node)
                    } else {
                        self.nodes.get(&connection.from).copied()
                    },
                    if connection.to == role {
                        Some(node)
                    } else {
                        self.nodes.get(&connection.to).copied()
                    },
                );
                let (Some(from), Some(to)) = (from, to) else { continue };
                // Refused only for a connection the graph doesn't have: nothing to cut.
                let _ = self.graph.disconnect(from, connection.output, to, connection.input);
                cut.push(*connection);
            }
            let _ = self.graph.park(node, true);
            gone.push(role);
            kept.insert(key, (node, player));
        }
        self.applied = self.applied.with(&Changes {
            remove: gone,
            add: Vec::new(),
            disconnect: cut,
            connect: Vec::new(),
        });
        if let Some(leaving) = leaving {
            // In place of a set made ready before it was opened by hand.
            for (_, (node, _)) in self.ready.insert(leaving, kept).into_iter().flatten() {
                let _ = self.graph.remove(node);
            }
        } else {
            for (_, (node, _)) in kept {
                let _ = self.graph.remove(node);
            }
        }
        for (key, (node, player)) in incoming {
            let role = Role::Player { track: key.0, kind: key.1 };
            let _ = self.graph.park(node, false);
            self.nodes.insert(role, node);
            self.players.insert(key, player);
            self.swapped.insert(key);
            self.applied.node_ordered(role);
        }
        self.uncommitted = true;
        self.switching = true;
    }

    /// Commit what's staged: held when a song came in (the first commit
    /// since; any after it wait behind it). Whether it went.
    #[tracing::instrument(skip_all, name = "mix.commit")]
    fn commit(&mut self) -> bool {
        if !self.inputs.is_empty() {
            self.graph.prepare_live_ports();
        }
        if std::mem::take(&mut self.switching) {
            return self.graph.commit_held().is_ok();
        }
        self.graph.commit().is_ok()
    }

    /// Every item of `project` checked ahead (a setlist's song made ready).
    pub(crate) fn check_items(&mut self, project: &ProjectState) {
        let mut checked = std::mem::take(&mut self.checked);
        for item in project.items.all() {
            item_plays(&mut checked, &self.kinds, item);
        }
        self.checked = checked;
    }

    /// The graph couldn't be built as the project describes: said on the
    /// span and kept for the app ([`crate::Engine::graph_fault`]); the
    /// engine plays on with what was built.
    pub(crate) fn fault(&mut self, why: &GraphError) {
        tracing::error!(%why, "the project's graph could not be built whole");
        self.fault = Some(why.to_string());
    }

    /// A visible face reads the processor's current state. Keep its strip
    /// and downstream paths on the heard block while its taps are open.
    pub(crate) fn live_tracks(&self, project: &ProjectState) -> std::collections::BTreeSet<TrackId> {
        let tapped = self
            .taps
            .keys()
            .filter_map(|place| match place.strip {
                project_graph::TapStrip::Track(track) => Some(track),
                project_graph::TapStrip::Master => None,
            })
            .collect();
        crate::guard::live_tracks(project, &tapped)
    }

    /// Buffer Guard: each node asked ahead or live as the live set says
    /// now (none ahead while it's off), and the print of the tracks ahead.
    #[tracing::instrument(skip_all, name = "mix.follow_sides")]
    pub(crate) fn follow_sides(&mut self, project: &ProjectState) {
        let on = self
            .guard
            .as_ref()
            .is_some_and(|guard| guard.on.load(std::sync::atomic::Ordering::Relaxed));
        let samplers =
            self.rendering == effect_making::Rendering::Live && self.effects.values().any(|node| node.sampler_placement.is_some());
        let live = if on || samplers {
            self.live_tracks(project)
        } else {
            Default::default()
        };
        if samplers {
            for (id, node) in &self.effects {
                if let Some(placement) = &node.sampler_placement {
                    let playable = !crate::guard::asked_ahead(&Role::Effect(*id), project, &live)
                        || track_of(project, *id).is_some_and(|track| project.mixer.strip(track).armed);
                    placement.set_live(playable);
                }
            }
        }
        let Some(guard) = &self.guard else { return };
        let (ahead, print) = if on {
            let ahead: std::collections::BTreeSet<Role> = self
                .nodes
                .keys()
                .filter(|role| crate::guard::asked_ahead(role, project, &live))
                .copied()
                .collect();
            (ahead, self.editions.observe(project, &live))
        } else {
            self.editions.clear();
            (std::collections::BTreeSet::new(), 0)
        };
        use std::sync::atomic::Ordering::{AcqRel, Acquire, Release};
        // A new live set's print waits for its run (`guard::Shared::pending`).
        if ahead != self.ahead || guard.pending_set.load(Acquire) {
            guard.pending.store(print, Release);
            guard.pending_set.store(true, Release);
        } else if guard.print.swap(print, AcqRel) != print
            && let Some(thread) = guard.waker.get()
        {
            // An edit to what is rendered ahead: heard at once.
            thread.unpark();
        }
        for (id, node) in &self.effects {
            if let Some(flag) = &node.sampler_placement {
                flag.ahead.store(ahead.contains(&Role::Effect(*id)), Release);
            }
        }
        if ahead == self.ahead {
            return;
        }
        for (role, node) in &self.nodes {
            let _ = self.graph.set_ahead(*node, ahead.contains(role));
        }
        self.ahead = ahead;
        self.uncommitted = true;
    }

    /// The effects nobody hears now, kept; any heard again taken out of
    /// the park at once (and any made again since it was parked, parked
    /// again). Whether some are newly unheard: [`quiet`](Self::quiet_after)
    /// parks them once they've stayed so.
    #[tracing::instrument(skip_all, name = "mix.follow_quiet")]
    pub(crate) fn follow_quiet(&mut self, project: &ProjectState) -> bool {
        self.unheard = crate::quiet::unheard_effects(project, self.effects.keys());
        let unheard = &self.unheard;
        self.quiet.retain(|effect| unheard.contains(effect));
        self.apply_quiet();
        self.unheard.iter().any(|effect| !self.quiet.contains(effect))
    }

    /// Of `waited` (unheard a while ago), the ones still unheard, parked.
    pub(crate) fn quiet_after(&mut self, waited: &std::collections::BTreeSet<Effect>) {
        let still: Vec<Effect> = waited.intersection(&self.unheard).copied().collect();
        self.quiet.extend(still);
        self.apply_quiet();
    }

    /// Each effect node parked when it's quiet, out of the park when not.
    fn apply_quiet(&mut self) {
        let mut changed = false;
        // A node made again since it was parked isn't parked.
        let nodes = &self.nodes;
        self.parked_effects
            .retain(|effect, node| nodes.get(&Role::Effect(*effect)) == Some(node));
        for effect in self.effects.keys() {
            let Some(&node) = self.nodes.get(&Role::Effect(*effect)) else {
                continue;
            };
            let park = self.quiet.contains(effect);
            if park != self.parked_effects.contains_key(effect) && self.graph.rest(node, park).is_ok() {
                changed = true;
                if park {
                    self.parked_effects.insert(*effect, node);
                } else {
                    self.parked_effects.remove(effect);
                }
            }
        }
        if changed {
            self.uncommitted = true;
            if self.commit() {
                self.uncommitted = false;
            }
        }
    }

    /// A locate to `seconds` is about to be made while playing: every
    /// player reads what the first moments there need (`ItemPlayer::land`).
    pub(crate) fn land(&self, seconds: f64) {
        let serial = || {
            for player in self.players.values() {
                player.land(seconds);
            }
        };
        if cfg!(target_family = "wasm") || self.players.len() < 32 {
            return serial();
        }
        let players: Vec<_> = self
            .players
            .iter()
            .filter(|((_, kind), _)| *kind == audio_item::KIND)
            .map(|(_, player)| player)
            .collect();
        // A setlist can hand the same prepared window to several tracks.
        // Preserve the original writer order in that case.
        let mut owners = std::collections::HashMap::new();
        for (index, player) in players.iter().enumerate() {
            if !player.claim_landing(&mut |window| *owners.entry(window).or_insert(index) == index) {
                return serial();
            }
        }
        if owners.len() < 8 {
            return serial();
        }

        // This is the control side, before moving the transport. Bound
        // concurrent file reads and leave device workers out of the wait.
        let next = std::sync::atomic::AtomicUsize::new(0);
        let read = || {
            while let Some(player) = players.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                player.land(seconds);
            }
        };
        std::thread::scope(|scope| {
            for _ in 0..3 {
                // If the OS declines a helper the caller drains the rest.
                let _ = std::thread::Builder::new().name("media-landing".into()).spawn_scoped(scope, read);
            }
            read();
        });
        for ((_, kind), player) in &self.players {
            if *kind != audio_item::KIND {
                player.land(seconds);
            }
        }
    }

    /// The MIDI source `role` is about to leave the graph: what it has
    /// sounding ended in its place, in the same commit, wherever it goes but
    /// what leaves with it (`leaving`).
    fn let_go(&mut self, role: Role, leaving: &[Role]) {
        let ends = match role {
            Role::Player { track, kind } => self.players.get(&(track, kind)).and_then(|player| player.let_go()),
            Role::MidiInput(track) => self.live.let_go(track),
            // A MIDI effect: what it started, its own to end.
            Role::Effect(slot) => self
                .effects
                .get(&slot)
                .and_then(|node| node.controller.as_ref()?.holds())
                .map(|held| {
                    let (node, done) = held_notes::LetGo::new(held);
                    (Box::new(node) as Box<dyn processor::Processor>, done)
                }),
            _ => None,
        };
        let Some((node, done)) = ends else { return };
        let heard_by: Vec<(NodeId, &'static str)> = self
            .applied
            .connections()
            .iter()
            .filter(|connection| connection.from == role && !leaving.contains(&connection.to))
            .filter_map(|connection| Some((*self.nodes.get(&connection.to)?, connection.input)))
            .collect();
        if heard_by.is_empty() {
            return;
        }
        // No room for it: what it would end rings on, and nothing else is lost.
        let Ok(node) = self.graph.add_boxed(node) else { return };
        // Rendered ahead where the instrument is: live, it would hold that
        // live too.
        let _ = self.graph.set_ahead(node, true);
        for (to, input) in heard_by {
            let _ = self.graph.connect(node, "out", to, input);
        }
        self.letting_go.push((node, done));
    }

    fn tidy_let_go(&mut self) {
        let graph = &mut self.graph;
        self.letting_go.retain(|(node, done)| {
            let done = done.load(std::sync::atomic::Ordering::Acquire);
            if done {
                let _ = graph.remove(*node);
            }
            !done
        });
    }

    /// Make `changes`: break, remove, add, connect.
    #[tracing::instrument(skip_all, name = "mix.change")]
    pub(crate) fn change(&mut self, changes: &Changes<Role>, project: &ProjectState) -> Result<(), GraphError> {
        self.release_changed_monitors(changes)?;
        // One refused leaves the rest to be made: what can play, plays.
        let mut refused: Option<GraphError> = None;
        for connection in &changes.disconnect {
            if let (Some(&from), Some(&to)) = (self.nodes.get(&connection.from), self.nodes.get(&connection.to))
                && let Err(why) = self.graph.disconnect(from, connection.output, to, connection.input)
            {
                refused.get_or_insert(why);
            }
        }
        self.tidy_let_go();
        for role in &changes.remove {
            self.let_go(*role, &changes.remove);
            // A lighting player kept parked, not removed (its tick thread).
            if let Role::Player { track, kind } = *role
                && kind == lighting_item::KIND
                && let (Some(node), Some(player)) = (self.nodes.remove(role), self.players.remove(&(track, kind)))
            {
                // Cut from everything first: a node removed takes its
                // connections with it, a node parked doesn't.
                for connection in self.applied.connections().iter().filter(|c| c.from == *role || c.to == *role) {
                    let other = if connection.from == *role { connection.to } else { connection.from };
                    let Some(&other) = self.nodes.get(&other) else { continue };
                    let (from, to) = if connection.from == *role { (node, other) } else { (other, node) };
                    // Refused only when it isn't connected: nothing to cut.
                    let _ = self.graph.disconnect(from, connection.output, to, connection.input);
                }
                if let Err(why) = self.graph.park(node, true) {
                    refused.get_or_insert(why);
                }
                self.parked_lights.insert(track, (node, player));
                continue;
            }
            if let Some(node) = self.nodes.remove(role)
                && let Err(why) = self.graph.remove(node)
            {
                refused.get_or_insert(why);
            }
            match *role {
                Role::Fader(track) => {
                    self.faders.remove(&track);
                }
                Role::PreFx(track) => {
                    self.pre_faders.remove(&track);
                }
                Role::Phase(run) => {
                    self.phases.remove(&run);
                }
                Role::Trim(track) => {
                    self.trims.remove(&track);
                }
                Role::MidiInput(track) => {
                    if let Some((tap, _, _)) = self.live.taps.remove(&track) {
                        self.leave(Leaving::Tap(tap));
                    }
                }
                Role::Input(track) => {
                    if let Some(controller) = self.inputs.remove(&track) {
                        self.leave(Leaving::Input(controller));
                    }
                }
                // Its entry went when it closed: nothing holds its ring but the reader's.
                Role::LiveTap(_) => {}
                Role::MidiOutput(track) => {
                    if let Some((out, _, _)) = self.live.outs.remove(&track) {
                        self.leave(Leaving::Out(out));
                    }
                }
                Role::ClockOut => {
                    if let Some((out, _)) = self.lead.node.take() {
                        self.live.control.unout(out);
                    }
                }
                Role::Player { track, kind } => {
                    self.players.remove(&(track, kind));
                }
                Role::Effect(slot) => {
                    let removed = self.effects.remove(&slot);
                    if removed.as_ref().is_some_and(|node| node.ticket.is_some())
                        && let Some(loader) = &self.preparing
                    {
                        loader.changed.notify_all();
                    }
                    let instance = removed.and_then(|node| node.instance);
                    if let Some(instance) = instance {
                        self.leave(Leaving::Instance(instance));
                    }
                }
                Role::LightingOutlet => self.leave(Leaving::Lights),
                Role::Send(send) => {
                    self.sends.remove(&send);
                }
                Role::Meter(track) => self.meters.remove(track),
                Role::Mastered => self.mastering.taken_out(),
                Role::Transport
                | Role::Metronome
                | Role::Master
                | Role::Hardware { .. }
                | Role::Outlet
                | Role::MasterMeter
                | Role::MidiOutlet(_)
                | Role::Click(_) => {}
                Role::VideoOutlet(track) => self.leave(Leaving::Picture(track)),
            }
        }
        for role in &changes.add {
            match self.make(*role, project) {
                Ok(node) => {
                    self.nodes.insert(*role, node);
                }
                Err(why) => {
                    refused.get_or_insert(why);
                }
            }
        }
        for connection in &changes.connect {
            if let (Some(&from), Some(&to)) = (self.nodes.get(&connection.from), self.nodes.get(&connection.to))
                && let Err(why) = self.graph.connect(from, connection.output, to, connection.input)
            {
                refused.get_or_insert(why);
            }
        }
        refused.map_or(Ok(()), Err)
    }

    /// Make the processor for `role` and add it to the graph.
    pub(crate) fn make(&mut self, role: Role, project: &ProjectState) -> Result<NodeId, GraphError> {
        match role {
            Role::Fader(track) => {
                let (fader, processor) = StripFader::new(strip_fader::Settings::SILENT, self.rate);
                self.faders.insert(track, Fader::new(fader));
                self.graph.add(processor)
            }
            Role::PreFx(track) => {
                let (fader, processor) = StripFader::new(strips::PRE_FX, self.rate);
                self.pre_faders.insert(track, Fader::new(fader));
                self.graph.add(processor)
            }
            Role::Phase(run) => {
                let (controller, processor) = effect_slot::phase::PhaseMix::new(self.rate);
                self.phases.insert(run, controller);
                self.graph.add(processor)
            }
            Role::Mastered => {
                let (controller, processor) = effect_slot::mastering::MasteringMatch::new(self.rate);
                self.mastering.put_in(controller);
                self.graph.add(processor)
            }
            Role::Trim(track) => {
                let (trim, processor) = StripFader::new(strips::trim_settings(project, track), self.rate);
                self.trims.insert(track, Fader::new(trim));
                self.graph.add(processor)
            }
            Role::Meter(track) => {
                let (meter, processor) = strip_meter::StripMeter::new();
                self.meters.insert(track, meter);
                self.graph.add(processor)
            }
            Role::Hardware {
                start, count, gain_bits, ..
            } => self.graph.add_device_output(start, count, f32::from_bits(gain_bits)),
            Role::Send(send) => {
                let (fader, processor) = StripFader::new(strips::send_settings(project, send), self.rate);
                self.sends.insert(send, Fader::new(fader));
                self.graph.add(processor)
            }
            Role::ClockOut => {
                let (out, to) = self.live.control.out().ok_or(GraphError::Full {
                    capacity: midi_ports::live::OUTS,
                })?;
                let (node, tell) = midi_ports::lead::clock_out(to, self.lead.leading);
                self.lead.node = Some((out, tell));
                self.graph.add(node)
            }
            Role::MidiOutput(track) => {
                let node = self.live.out(track, project).ok_or(GraphError::Full {
                    capacity: midi_ports::live::OUTS,
                })?;
                self.graph.add(node)
            }
            Role::MidiInput(track) => {
                let node = self.live.tap(track, project).ok_or(GraphError::Full {
                    capacity: midi_ports::live::TAPS,
                })?;
                self.graph.add(node)
            }
            Role::LiveTap(place) => {
                let tapped = self.taps.get_mut(&place).expect("a tap is placed only while it's open");
                let (node, reader) = live_tap::live_tap(tapped.keep);
                tapped.reader = Some(reader);
                if tapped.aligned {
                    self.graph.add_aligned(Box::new(node))
                } else {
                    self.graph.add(node)
                }
            }
            Role::Input(track) => {
                let hearing = input_hearing(&project.mixer.strip(track), self.live.recording);
                let (controller, node) = device_input::TrackInput::new(self.input.clone(), hearing);
                self.inputs.insert(track, controller);
                self.graph.add(node)
            }
            Role::Player { track, kind } if kind == lighting_item::KIND && self.parked_lights.contains_key(&track) => {
                let (node, player) = self.parked_lights.remove(&track).expect("looked for above");
                self.players.insert((track, kind), player);
                self.graph.park(node, false)?;
                Ok(node)
            }
            Role::Player { track, kind } => {
                if kind == lighting_item::KIND {
                    let name = project
                        .tracks
                        .get(track)
                        .map_or_else(|| "a track".to_owned(), |track| track.name.clone());
                    self.loading.item_once(loading::Stage::Lighting, &format!("Lighting on {name}"), 0);
                }
                let part = self
                    .kinds
                    .players()
                    .find(|part| part.kind() == kind)
                    .expect("a player is described only for a kind that has one");
                let (processor, player) = part.player();
                self.players.insert((track, kind), player);
                self.graph.add_boxed(processor)
            }
            Role::MidiOutlet(_) => self.graph.add_outlet::<Midi>(),
            // The universes it holds are offered to the DMX output.
            Role::LightingOutlet => {
                let (outlet, processor) = dmx_outlet::DmxOutlet::pair();
                self.lights.set(Some(outlet));
                self.graph.add(processor)
            }
            // Its frames, kept stamped for a display (`Engine::picture_at`).
            Role::VideoOutlet(track) => {
                let (showing, outlet) = video_outlet::VideoOutlet::pair();
                self.pictures.lock().unwrap_or_else(PoisonError::into_inner).insert(track, showing);
                self.graph.add(outlet)
            }
            Role::Click(_) => self.graph.add(ClickInstrument::new(self.rate)),
            Role::Transport | Role::Metronome | Role::Master | Role::Outlet | Role::MasterMeter => {
                unreachable!("the engine's own processors are made once, by `wire`")
            }
            Role::Effect(id) => {
                let run = project_graph::effects::find(&project.effects, id)
                    .expect("an effect is described only for a node the project's chains have");
                let owner = run.owner;
                let block = run.block.into_owned();
                let hosting = self.hosting.as_deref();
                let laid = self.laid(project, owner, &block);
                // A hosted plug-in runs with a main as wide as its track's own channels, when it can.
                let channels = match project.effects.chain(owner) {
                    Some(chain) if laid.wide() => chain.inputs,
                    _ => 2,
                };
                // Made again as it was, with what its own window did since its block's state.
                let written = block.state.clone();
                let block = match self.carried.remove(&id) {
                    Some(state) => signal::Block {
                        state: Some(state),
                        ..block
                    },
                    None => block,
                };
                let blocks = match id {
                    Effect::Block(_) => Vec::new(),
                    Effect::Chain(owner) => {
                        let lanes = project.effects.chain(owner).into_iter().flat_map(|chain| &chain.lanes);
                        lanes.flat_map(|lane| &lane.blocks).map(|block| block.id.clone()).collect()
                    }
                };
                let making = effects::Making {
                    rate: self.rate,
                    max_frames: self.max_frames,
                    channels,
                    rendering: self.rendering,
                };
                self.made_effects += 1;
                let mut patches = None;
                let sampler_placement = project_graph::sampled(&block).then(|| {
                    let placement = Arc::new(effect_making::SamplerPlacement::default());
                    if self.rendering == effect_making::Rendering::Live {
                        placement.set_live(
                            track_of(project, id)
                                .is_none_or(|track| project.mixer.strip(track).armed || project.live_tracks.is_live(track)),
                        );
                    }
                    placement
                });
                let instrument = sampler_placement
                    .as_ref()
                    .and_then(|flag| self.built_ins.for_sampler(Arc::clone(flag)));
                let mut ticket = None;
                let arrived = self
                    .preparing
                    .as_mut()
                    .and_then(|loader| loader.arrival.take_if(|(slot, _)| *slot == id));
                let made = if let Some((_, made)) = arrived {
                    made
                } else if crate::rig::holds_patches(&block) {
                    let made =
                        realtime_thread::resident::preparing(self.resident.clone(), || crate::rig::make(&block, &self.built_ins, making))
                            .map(|(control, made)| {
                                patches = Some(control);
                                made
                            });
                    self.rig_unmade = made.as_ref().err().map(ToString::to_string);
                    made
                } else if (self.opening_at.is_some() || self.discovered)
                    && written == block.state
                    && let (Some(loader), Some(host)) = (&self.preparing, &self.hosting)
                    && let Some(job) = loader.start(id, &block, making, &self.built_ins, host)
                {
                    ticket = Some(job);
                    Err(effects::Unmade::Host {
                        error: plugin_host::PluginError::Scanning {
                            id: block.kind.processor().to_string(),
                        },
                    })
                } else {
                    realtime_thread::resident::preparing(self.resident.clone(), || {
                        effects::make_caught(&block, instrument.as_ref().unwrap_or(&self.built_ins), hosting, making)
                    })
                };
                let (stage, shown) = loaded_as(&block, &self.built_ins, hosting, run.owner, project);
                match &made {
                    Ok(_) => {
                        let unread = super::outside::unread(&block, &self.built_ins, hosting.map(|hosting| &hosting.host));
                        if !unread.is_empty() {
                            let why = unread.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ");
                            tracing::warn!(node = ?id, %why, "values of an effect left out");
                            self.loading.problem_once(stage, &shown, loading::ProblemKind::Unreadable, why);
                        }
                        self.loading.item_once(stage, &shown, 0);
                    }
                    // Waiting on the scan isn't a problem: it's loaded when found.
                    Err(why) if why.is_scanning() => {}
                    Err(why) => {
                        self.loading
                            .problem_once(stage, &shown, loading::ProblemKind::Unavailable, why.to_string());
                        self.loading.item_once(stage, &shown, 0);
                    }
                }
                let (processor, node) = match made {
                    Ok(made) => {
                        let latency = processor::Processor::latency(&*made.processor);
                        // Hosted: the plug-in's own ids, as its host lists them;
                        // built in: its contract's.
                        let in_chain = match id {
                            Effect::Chain(_) => effects::in_chain(&block, &self.built_ins),
                            Effect::Block(_) => Vec::new(),
                        };
                        let listed = match (made.instance, hosting) {
                            (Some(instance), Some(hosting)) => hosting.host.parameters(instance).unwrap_or_default(),
                            _ => effects::parameters_of(&block, &self.built_ins).unwrap_or_default(),
                        };
                        let ids = listed.iter().map(|parameter| parameter.id.clone()).collect();
                        // A hosted plug-in's sound watched: one that hears sound and
                        // answers with silence is said (no licence, a trial ended).
                        // Only what comes with a licence: not a JSFX (text, free),
                        // which may silence its sound by design (a drum trigger).
                        let licensed = matches!(
                            block.kind.processor().format,
                            plugin_host::Format::Clap
                                | plugin_host::Format::Vst3
                                | plugin_host::Format::Vst
                                | plugin_host::Format::Au
                                | plugin_host::Format::Lv2
                        );
                        let (silence, effect) = match made.instance {
                            Some(_) if licensed => {
                                let watch = silence_watch::SilenceWatch::new();
                                (
                                    Some(watch.clone()),
                                    Box::new(silence_watch::Watched::new(made.processor, watch)) as Box<dyn processor::Processor>,
                                )
                            }
                            _ => (None, made.processor),
                        };
                        let (controller, mut processor) =
                            EffectSlot::with_most_latency(effect, self.rate, self.channels, run.on, run.wet, made.most_latency);
                        // A device may process the graph as soon as commit
                        // returns, before follow_values reaches this insert.
                        if self.rendering == effect_making::Rendering::Live {
                            processor.prepare_after_stop(&block.id);
                            controller.playback_learning(follows_playback(project, owner, &block));
                        }
                        let status = EffectStatus::Ready {
                            name: processor::Processor::name(&processor),
                            latency,
                        };
                        let processor = if laid.listens { processor.with_a_key() } else { processor };
                        let processor = if laid.wide() { processor.over_a_wide_chain() } else { processor };
                        (
                            Box::new(processor) as Box<dyn processor::Processor>,
                            EffectNode {
                                sampler_placement,
                                laid,
                                pending_insert: None,
                                ticket: None,
                                // Its values follow (a chain of it alone holds its own).
                                made: match effects::by_its_processor(&block, &self.built_ins) {
                                    true => signal::Block {
                                        params: BTreeMap::new(),
                                        state: written,
                                        ..block
                                    },
                                    false => signal::Block { state: written, ..block },
                                },
                                controller: Some(controller),
                                parameters: made.parameters,
                                latency,
                                bypass_lane: false,
                                held_delay: false,
                                on: run.on,
                                compressor_meters: made.compressor_meters,
                                feeds: made.feeds,
                                blocks,
                                collect: made.collect,
                                take_state: made.state,
                                strike: made.strike,
                                restated: false,
                                chords: made.chords,
                                chords_given: false,
                                lanes: Vec::new(),
                                routes: Vec::new(),
                                listed,
                                ids,
                                in_chain,
                                instance: made.instance,
                                silence,
                                status,
                                patches,
                                lined_up: None,
                                kept: None,
                                opened: None,
                                before: BTreeMap::new(),
                                automated: std::collections::BTreeSet::new(),
                            },
                        )
                    }
                    Err(mut why) => {
                        // Not found yet: its plug-in is asked for before the
                        // rest, and it's made again when the scan has it.
                        if ticket.is_some() {
                            tracing::debug!(node = ?id, "waiting for sandboxed insert");
                        } else if why.is_scanning() {
                            tracing::debug!(node = ?id, effect = %block.kind.processor(), "effect waiting on the plug-in scan: waiting for the scan to finish");
                            if let Some(catalog) = hosting.and_then(|hosting| hosting.catalog.as_deref()) {
                                catalog.want(if block.name.is_empty() { &shown } else { &block.name });
                            }
                        } else {
                            tracing::warn!(node = ?id, effect = %block.kind.processor(), %why, "effect unavailable");
                        }
                        // The two inputs of a mic are capsules, not stereo.
                        // Keep the failure visible, and let the usual slot
                        // handle bypass, wet and automation around the fallback.
                        let mut pending_insert = None;
                        let (processor, controller) = if let effect_making::Unmade::Failed { id, why } = &mut why
                            && id == "fts:mic-modeling"
                        {
                            why.push_str(". Using the front capsule on both sides");
                            let (control, slot) =
                                EffectSlot::new(Box::new(effect_slot::FrontCapsule), self.rate, self.channels, run.on, run.wet);
                            let slot = if laid.wide() { slot.over_a_wide_chain() } else { slot };
                            (Box::new(slot) as Box<dyn processor::Processor>, Some(control))
                        } else {
                            let takes = effects::takes(&block, &self.built_ins, hosting);
                            let keyed = effects::key_in(&block, &self.built_ins, hosting);
                            if why.is_scanning() {
                                let enabled = Arc::new(std::sync::atomic::AtomicBool::new(run.on));
                                let stand_in = if takes == project_graph::Takes::Notes {
                                    effect_slot::Unavailable::notes()
                                } else if keyed {
                                    effect_slot::Unavailable::keyed(takes.midi())
                                } else {
                                    effect_slot::Unavailable::new(takes.audio(), takes.midi())
                                };
                                let processor = stand_in.waiting(enabled.clone());
                                pending_insert = Some(enabled);
                                (Box::new(processor) as Box<dyn processor::Processor>, None)
                            } else {
                                (effects::unavailable(takes, keyed), None)
                            }
                        };
                        (
                            processor,
                            EffectNode {
                                sampler_placement: None,
                                laid,
                                pending_insert,
                                ticket,
                                made: signal::Block { state: written, ..block },
                                controller,
                                parameters: Box::new(|_| None),
                                latency: 0,
                                bypass_lane: false,
                                held_delay: false,
                                on: run.on,
                                compressor_meters: None,
                                feeds: None,
                                blocks: Vec::new(),
                                collect: Box::new(|| {}),
                                take_state: None,
                                strike: None,
                                restated: false,
                                chords: None,
                                chords_given: false,
                                lanes: Vec::new(),
                                routes: Vec::new(),
                                listed: Vec::new(),
                                ids: Vec::new(),
                                in_chain: Vec::new(),
                                instance: None,
                                silence: None,
                                status: EffectStatus::Unavailable { why },
                                patches: None,
                                lined_up: None,
                                kept: None,
                                opened: None,
                                before: BTreeMap::new(),
                                automated: std::collections::BTreeSet::new(),
                            },
                        )
                    }
                };
                // On a chain wider than a pair: over all its channels, by its pins.
                // A plain pass-through leaves every channel as it was.
                let processor = if node.laid.wide() {
                    let pins = match &node.laid.pins {
                        Some(pins) if node.controller.is_some() => (pins.inputs.clone(), pins.outputs.clone()),
                        _ => Default::default(),
                    };
                    let pins = effect_slot::PinMap {
                        inputs: pins.0,
                        outputs: pins.1,
                        key: node.laid.key,
                    };
                    let format = processor::Format {
                        max_frames: self.max_frames,
                        channels: self.channels,
                        events: crate::EVENTS_PER_BLOCK,
                    };
                    let most = processor.latency().max(self.rate.hz());
                    Box::new(effect_slot::WideSlot::new(
                        processor,
                        node.laid.width,
                        &project_graph::LANES,
                        &pins,
                        &format,
                        most,
                    )) as Box<dyn processor::Processor>
                } else {
                    processor
                };
                self.effects.insert(id, node);
                self.graph.add_boxed(processor)
            }
        }
    }
}

impl Mix {
    /// How `block` of `owner`'s chain lies on it now.
    fn laid(&self, project: &ProjectState, owner: effect_chains::Owner, block: &signal::Block) -> Laid {
        let width = project_graph::width_of(project, owner);
        let listens = effects::follows_its_key(block);
        if width <= 2 || !effects::takes(block, &self.built_ins, self.hosting.as_deref()).audio() {
            return Laid {
                width: 2,
                listens,
                ..Laid::default()
            };
        }
        let key = project_graph::key_of(project, owner, block);
        Laid {
            width,
            pins: block.pins.clone(),
            key: key.map(|channels| (channels.start, channels.count)),
            listens,
        }
    }

    /// The hosted plug-ins of `remade` that are made again only because their
    /// chain changed under them: their own state kept for the new one.
    fn carry(&mut self, remade: &[Role], project: &ProjectState) {
        use base64::Engine as _;
        let Some(hosting) = self.hosting.as_deref() else { return };
        for role in remade {
            let Role::Effect(id) = role else { continue };
            let Some((node, run)) = self.effects.get(id).zip(project_graph::effects::find(&project.effects, *id)) else {
                continue;
            };
            let same = run.block.kind.processor() == node.made.kind.processor() && run.block.state == node.made.state;
            if let Some(state) = node
                .instance
                .filter(|_| same)
                .and_then(|instance| hosting.host.save_state(instance).ok())
            {
                self.carried.insert(*id, base64::engine::general_purpose::STANDARD.encode(state.0));
            }
        }
    }

    /// How many effects and instruments `adding` makes: the load's totals.
    fn plan_effects(&self, adding: &[Role], project: &ProjectState) {
        let hosting = self.hosting.as_deref();
        let (mut effects, mut instruments) = (0, 0);
        for role in adding {
            let Role::Effect(id) = role else { continue };
            let Some(run) = project_graph::effects::find(&project.effects, *id) else {
                continue;
            };
            match loaded_as(&run.block, &self.built_ins, hosting, run.owner, project).0 {
                loading::Stage::Instruments => instruments += 1,
                _ => effects += 1,
            }
        }
        self.loading.plan_effects(effects, instruments);
    }

    /// What the song's per-frame effects hear, when it `plays` any: its
    /// hits, sections and levels ([`crate::song_analysis::music`]), with
    /// the analysis kept beside it.
    fn music(&mut self, project: &ProjectState, plays: bool) -> Option<Arc<show_cook::per_frame::Music>> {
        if !plays {
            return None;
        }
        let analysed = match &self.song_folder {
            Some(folder) => crate::song_analysis::kept_analysis(folder, project, &mut self.kept_analysis),
            None => None,
        };
        Some(Arc::new(crate::song_analysis::music(project, analysed.as_deref())))
    }
}

/// The stage making `block` is part of (an instrument: it takes MIDI
/// alone) and what a person calls it: `Pro-Q 4 on Vocals`.
fn loaded_as(
    block: &signal::Block,
    built_ins: &effects::BuiltInsRef,
    hosting: Option<&effects::Hosting>,
    owner: effect_chains::Owner,
    project: &ProjectState,
) -> (loading::Stage, String) {
    let stage = match effects::takes(block, built_ins, hosting) {
        project_graph::Takes::Midi => loading::Stage::Instruments,
        project_graph::Takes::Audio
        | project_graph::Takes::AudioAndMidi
        | project_graph::Takes::AudioWithMidiTap
        | project_graph::Takes::Notes => loading::Stage::Effects,
    };
    let name = if block.name.is_empty() {
        block.kind.processor().id.clone()
    } else {
        block.name.clone()
    };
    let track = |id| {
        project
            .tracks
            .get(id)
            .map_or_else(|| "a track".to_owned(), |track| track.name.clone())
    };
    let on = match owner {
        effect_chains::Owner::Track(id) => track(id),
        effect_chains::Owner::Input(id) => format!("{}'s input", track(id)),
        effect_chains::Owner::Item(id) => project
            .items
            .get(id)
            .map_or_else(|| "an item".to_owned(), |item| format!("an item on {}", track(item.track))),
        effect_chains::Owner::Master => "the master".to_owned(),
        effect_chains::Owner::Monitoring => "the monitoring".to_owned(),
        effect_chains::Owner::Mastering => "the mastering section".to_owned(),
    };
    (stage, format!("{name} on {on}"))
}

/// The effect library laid over a stage: `effect_library_folder::show::lay`
/// (the web's Ignition engine lays it the same way).
pub(crate) use effect_library_folder::show::lay as lay_library;

#[cfg(test)]
mod tests {
    use super::lay_library;

    fn glow(level: &str) -> String {
        format!(
            "return {{ family = \"intensity\", about = \"a glow\", recipe = {{ steps = {{ {{ apply = {{ {{ Dimmer = {level} }} }}, ease = \"Linear\", transition = 0, width = 1 }} }}, target = {{ Group = \"Left\" }}, timing = {{ direction = \"Forward\", measure = 4, once = false, phase_offset_deg = 0, phase_spread_deg = 0, speed = {{ Master = \"Song\" }} }} }} }}"
        )
    }

    /// A show's own copy of a library effect gives way to the library's,
    /// and editing the library file changes what the show plays; an
    /// effect only the show has stays the show's.
    #[test]
    fn the_library_wins_over_a_show_copy_of_its_effect() {
        let mut library = light_effect_library::Library::default();
        assert_eq!(library.load("glow", &glow("0.4")), light_effect_library::Loaded::Ok);
        let mut copies = light_effect_library::Library::default();
        copies.load("glow", &glow("0.2"));
        copies.load("own glow", &glow("0.3"));
        let mut stage = show_cook::Stage::default();
        stage.profile.effects = copies.recipes();

        lay_library(&mut stage, &library, &Default::default());
        assert_eq!(
            stage.profile.effects.get("glow"),
            library.recipes().get("glow"),
            "the library's version plays"
        );
        assert_eq!(
            stage.profile.effects.get("own glow"),
            copies.recipes().get("own glow"),
            "the show's own effect stays"
        );

        library.load("glow", &glow("0.9"));
        let mut again = show_cook::Stage::default();
        again.profile.effects = copies.recipes();
        lay_library(&mut again, &library, &Default::default());
        assert_eq!(
            again.profile.effects.get("glow"),
            library.recipes().get("glow"),
            "the edit plays in every show"
        );
        assert_ne!(again.profile.effects.get("glow"), stage.profile.effects.get("glow"));
    }
}

#[cfg(test)]
mod loop_tests {
    use crate::{BufferGuard, Config, Engine, Output};
    use effect_chains::{EffectsAction, Owner};
    use item::{ItemAction, ItemId};
    use midi_item::{Body, CurveShape, Event, EventId, Message, MidiItem};
    use project::{Project, ProjectAction};
    use std::sync::{Arc, atomic::Ordering};
    use track::{Track, TrackAction, TrackId};
    use transport::{Transport, TransportAction::*};

    fn song(folder: &std::path::Path, guard: bool) -> Engine {
        // A real CLAP. Its left output reports the number of notes, its
        // right the revision of the timeline it sees on each audio block.
        let host = clap_host::ClapHost::new(clap_host::Setup {
            folders: vec![test_plugins::bundles().reading.clone()],
            helper: Some(test_plugins::binary("clap-host", "clap-scan")),
            editors: clap_host::main_thread::Editors::default(),
            actions: None,
            offline: true,
        });
        let sound = host.clone();
        let hosting = effect_making::Hosting {
            host: Arc::new(architect::Traced(host.clone())),
            sound: Box::new(move |instance, _, _| sound.processor(instance)),
            feed: Some(Arc::new(host)),
            reloading: None,
            catalog: None,
            prepare_apart: None,
            late_answers: None,
            rescan: None,
            offline_failure: None,
        };
        let engine = crate::start_hosting(
            Config {
                output: Output::Offline,
                block_frames: 128,
                buffer_guard: guard.then_some(BufferGuard { block: 512, window_ms: 10 }),
                ..Config::default()
            },
            Some(hosting),
        )
        .unwrap();
        engine.new_session(&folder.join("Song")).unwrap();
        let path = folder.join("tone.wav");
        let mut wav = hound::WavWriter::create(
            &path,
            hound::WavSpec {
                channels: 1,
                sample_rate: 48000,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            },
        )
        .unwrap();
        for f in 0..96000 {
            wav.write_sample((f as f32 * 0.031).sin() * 0.4).unwrap();
        }
        wav.finalize().unwrap();
        let track = TrackId(1);
        let mut clip = audio_item::AudioItem::new(path.display().to_string()).item(ItemId(1), track, 0., 1.5);
        clip.rate = 1.25;
        clip.preserve_pitch = true;
        let mut notes = MidiItem::new();
        // A controller lane keeps the note count zero even while the
        // plug-in's main thread is catching up with the audio thread.
        notes.events.insert(
            EventId(1),
            Event {
                at: 0,
                body: Body::Channel {
                    channel: 0,
                    message: Message::Controller { controller: 1, value: 100 },
                    shape: CurveShape::default(),
                },
            },
        );
        let instrument = TrackId(2);
        let id = plugin_host::PluginId::new(plugin_host::Format::Clap, test_plugins::TIMELINE);
        let block = signal::Block::new("1", signal::BlockKind::from_processor(&id, String::new()));
        engine
            .project
            .execute_all(vec![
                TrackAction::AddTrack {
                    track: Track::new(track, "Loop"),
                }
                .into(),
                ItemAction::AddItem { item: clip }.into(),
                TrackAction::AddTrack {
                    track: Track::new(instrument, "Timeline"),
                }
                .into(),
                mixer::MixerAction::SetVolume {
                    id: mixer::StripId::Track(instrument),
                    gain: 0.05,
                }
                .into(),
                ItemAction::AddItem {
                    item: notes.item(ItemId(2), instrument, 0., 1.5),
                }
                .into(),
                ProjectAction::Effects(EffectsAction {
                    owner: Owner::Track(instrument),
                    action: signal::ChainAction::AddBlock {
                        layer: signal::MAIN.into(),
                        block,
                        at: None,
                    },
                }),
            ])
            .unwrap();
        let body = serde_json::from_value(serde_json::json!({"action":"render_ahead.set_render_ahead","on":guard})).unwrap();
        engine
            .run(actions::Request {
                by: session::Author::LOCAL,
                action: actions::Action::from_value(body).unwrap(),
            })
            .unwrap();
        engine.report();
        let effects = engine.effects();
        assert!(effects.iter().any(|r| r.plays_from_timeline), "{effects:?}");
        engine.transport.execute(SetMetronome { on: false }).unwrap();
        engine
    }

    fn passes(guard: bool, full: bool) -> Vec<Vec<u8>> {
        let folder = tempfile::tempdir().unwrap();
        let engine = song(folder.path(), guard);
        let change = |action| {
            if full {
                engine.transport.execute(action).unwrap();
                let mut mix = engine.mix.lock().unwrap();
                if mix.set_looping(super::super::health::looping_of(&engine.transport.sent())) {
                    mix.follow(&engine.project.state());
                }
            } else {
                engine.move_transport(action).unwrap();
            }
        };
        let range = |a: u64, b: u64| {
            change(SetLoopRange {
                start: a as f64 / 48000.,
                end: b as f64 / 48000.,
            })
        };
        let mut audio = Vec::new();
        let mut render = |frames| {
            audio.push(engine.render_wav(frames).unwrap());
            if let Some(guard) = &engine.guard {
                // The device is stopped between gestures. The last reported fill
                // can predate its final block, and a rewind counts frames twice.
                // Clear only the meter. One report may already be in flight, so
                // require a second full report from the stationary playhead.
                let fill = &guard.counters.fill_frames;
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
                for _ in 0..2 {
                    fill.store(0, Ordering::Release);
                    while fill.load(Ordering::Acquire) < 512 {
                        assert!(std::time::Instant::now() < deadline, "Guard did not refill after {frames} frames");
                        std::thread::yield_now();
                    }
                }
            }
        };
        range(2048, 10240);
        change(SetLooping { on: true });
        engine.transport.execute(Play).unwrap();
        // Three complete wraps, then 2048 frames into the next pass.
        render(2048 + 3 * 8192 + 2048);
        let head = || engine.transport.state().position_at(engine.transport.now()).0;
        assert_eq!(head(), 4096);
        // Ahead of the playhead, around it, then wholly behind it.
        let followed = || {
            let mix = engine.mix.lock().unwrap();
            std::ptr::from_ref(mix.previous.as_deref().expect("a settled song"))
        };
        let last = followed();
        range(6144, 14336);
        if !full {
            assert_eq!(last, followed(), "the current mix stayed in place");
        }
        render(1024);
        range(4096, 12288);
        render(1024);
        range(1024, 5120);
        render(1024);
        // Edit and change the loop in the same block.
        range(1024, 9216);
        engine
            .project
            .execute_all(vec![
                mixer::MixerAction::SetVolume {
                    id: mixer::StripId::Track(TrackId(1)),
                    gain: 0.62,
                }
                .into(),
            ])
            .unwrap();
        render(4096);
        change(SetLooping { on: false });
        render(12288);
        assert!(head() > 9216);
        // The mono clip reaches both sides. Subtract it to hear the
        // instrument alone at the end of each pass, after Guard drains.
        for (number, wav) in (2..).zip(&audio) {
            let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).unwrap();
            assert_eq!(reader.spec().channels, 2);
            let samples = reader.samples::<f32>().map(Result::unwrap).collect::<Vec<_>>();
            let end = &samples[samples.len() - 256..];
            assert!(
                end.windows(3).any(|w| (w[0] - w[2]).abs() > 0.0001),
                "the stretched clip must sound"
            );
            let revision = (end[1] - end[0]) / 0.05;
            assert!(
                (revision - number as f32).abs() < 0.001,
                "expected timeline revision {number}, got {revision}"
            );
        }
        change(SetLooping { on: true });
        let (export, frames) = engine.render_song_wav().unwrap();
        assert!(frames > 48000, "the loop did not truncate the song");
        audio.push(export);
        audio
    }

    #[test]
    fn loop_landings_match_full_follows_across_three_wraps_and_live_changes() {
        for guard in [false, true] {
            let old = passes(guard, true);
            for (name, other) in [("full control", passes(guard, true)), ("direct", passes(guard, false))] {
                assert_eq!(old.len(), other.len());
                for (i, (a, b)) in old.iter().zip(&other).enumerate() {
                    assert!(
                        a == b,
                        "{name}, Guard {guard}, pass {i}, first differing byte {:?}",
                        a.iter().zip(b).position(|(x, y)| x != y)
                    );
                }
            }
        }
    }
}
