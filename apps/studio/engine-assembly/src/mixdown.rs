//! The engine's [`Mixdown`]: what renders and listens play the song
//! through. Each is a second engine on the offline output, built with the
//! same graph the engine plays, holding a copy of the project as it is
//! now: nothing it does reaches playback or the song.
//!
//! What's heard is set on the copy by the mixer's own rules: stems and a
//! solo by solo; a point by soloing its track, muting what it and what's
//! inside it send to anything outside it (a point is what the track puts
//! into its parent, as REAPER's stem is: not its sends' returns, which a
//! solo in place would let through), and making what comes after it plain
//! (every strip on its way to the master, its folders and the buses it
//! reaches the mix through, at unity, centred, balance at 0 dB, full
//! width, its fader's envelopes off, its effects out, the sends on the way
//! at unity; and for a
//! point before the fader, the track's fader too, and its effects from that
//! point on). What feeds the track still plays into it (the solo's `Feed`). `Input` and `PreFx` are the same
//! here: what's sent into a track and its children's sum aren't told apart
//! yet. A block inside Signal isn't tapped.

pub(crate) mod failures;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use effect_chains::{EffectsAction, Owner as Chain};
use mixer::{MasterWord, MixerAction, StripId};
use project::{Project, ProjectAction, ProjectRef, ProjectState};
use render::{Hears, Mixdown, Mixing, SongNow, Tap};
use session_history::SessionHistory;
use track::TrackId;
use transport::{TransportAction, TransportState};

use crate::{Config, EffectOff, Engine, Output};

/// The engine's mix for renders and listens.
pub struct EngineMixdown {
    pub(crate) device_busy: Arc<dyn Fn() -> bool + Send + Sync>,
    pub(crate) alerts: Arc<failures::Alerts>,
    /// The live engine's mix: its plug-in host and its instances' state,
    /// which a copy hosts and loads instances of its own from.
    pub(crate) mix: Arc<Mutex<crate::Mix>>,
    /// Blocks the copies' effects slept through, all told
    /// ([`crate::Engine::rendered_asleep`]).
    pub(crate) slept: Arc<std::sync::atomic::AtomicU64>,
    pub(crate) project: ProjectRef,
    pub(crate) session: SessionHistory,
    /// Where relative media is found: the live engine's.
    pub(crate) media_folder: Arc<Mutex<String>>,
    pub(crate) config: Config,
    /// Whether the song is the one the live engine plays, so its hosted
    /// instances' state is the copies' to load. A song that isn't open
    /// (`parts::songs`) loads only what its own project holds.
    pub(crate) live: bool,
}

/// FNV-1a over the project as JSON: changes with anything in it.
fn key_of(state: &ProjectState) -> u64 {
    let bytes = serde_json::to_vec(state).unwrap_or_default();
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

impl EngineMixdown {
    fn folder(&self) -> String {
        self.media_folder.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The song as it is now, kept: what's done to it, or which song is
    /// open, doesn't change what this plays.
    pub(crate) fn as_it_is(&self) -> SongAsItWas {
        let mut at = self.session.at();
        let state = self.project.state();
        // Edited as it was read: it may have that too.
        at.edited_since |= self.session.at() != at;
        let (plugins, tuner) = if self.live {
            let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
            (mix.plugin_states(), Some(mix.tuner.clone()))
        } else {
            (Vec::new(), None)
        };
        SongAsItWas {
            alerts: self.alerts.clone(),
            mix: Arc::clone(&self.mix),
            slept: Arc::clone(&self.slept),
            config: self.config,
            device_busy: self.device_busy.clone(),
            media: self.folder(),
            session: self.session.folder(),
            state,
            at,
            plugins,
            tuner,
            as_played: false,
            mastering: false,
        }
    }

    /// The song in `folder` as its document is now, open or not: only
    /// read, its media its folder's, its plug-ins as its project holds them
    /// (the engine's own are another song's for a moment as one is opened).
    ///
    /// # Errors
    ///
    /// Its session can't be read, or it was opened and left meanwhile.
    pub(crate) fn song_in(&self, folder: &Path) -> Result<SongAsItWas, String> {
        let is_open = || self.session.folder().is_some_and(|open| crate::parts::songs::same(&open, folder));
        for _ in 0..3 {
            let (state, at) = match self.session.song_state(folder).map_err(|why| why.to_string())? {
                Some(read) => read,
                None => {
                    let read = is_open().then(|| (self.project.state(), self.session.at()));
                    // Another opened meanwhile: that was its project.
                    let Some(read) = read.filter(|_| is_open()) else { continue };
                    read
                }
            };
            return Ok(SongAsItWas {
                alerts: self.alerts.clone(),
                mix: Arc::clone(&self.mix),
                slept: Arc::default(),
                config: self.config,
                device_busy: self.device_busy.clone(),
                media: folder.display().to_string(),
                session: Some(folder.to_path_buf()),
                state,
                at,
                plugins: Vec::new(),
                tuner: None,
                as_played: false,
                mastering: false,
            });
        }
        Err("it was being opened: try again".into())
    }
}

/// A song as it was at one moment: a [`Mixdown`] nothing changes.
#[derive(Clone)]
pub(crate) struct SongAsItWas {
    device_busy: Arc<dyn Fn() -> bool + Send + Sync>,
    pub(crate) alerts: Arc<failures::Alerts>,
    /// The live engine's mix, for its plug-in host.
    mix: Arc<Mutex<crate::Mix>>,
    slept: Arc<std::sync::atomic::AtomicU64>,
    config: Config,
    /// Where relative media is found.
    media: String,
    /// Its session's folder, when it has one.
    session: Option<PathBuf>,
    pub(crate) state: ProjectState,
    /// Where that is in its history.
    pub(crate) at: session_history::SongAt,
    /// What its instances held, for the copies' own.
    plugins: Vec<(crate::Effect, plugin_host::State)>,
    tuner: Option<crate::TunerRef>,
    /// In the sound card's own blocks, by as many workers as play it live:
    /// a measure of the work, not a render.
    pub(crate) as_played: bool,
    /// Whether the mix is rendered through the song's mastering section.
    pub(crate) mastering: bool,
}

impl SongAsItWas {
    /// The frames a copy renders at a time.
    pub(crate) fn block_frames(&self) -> u32 {
        if self.as_played {
            self.config.block_frames
        } else {
            self.config.block_frames.max(crate::OFFLINE_BLOCK_FRAMES)
        }
    }

    /// For a bounce: nothing soloed, and nothing that starts after the
    /// song's end (scraps kept past `=END`, which its tail would play).
    pub(crate) fn whole_mix(mut self, part_end: Option<f64>) -> SongAsItWas {
        let song = self.song();
        let end = part_end.unwrap_or_else(|| render::song_end(song.items_end, &song.marks));
        let mut changes = vec![ProjectAction::Mixer(MixerAction::ClearSolo)];
        let after = self.state.items.all().iter().filter(|item| item.position >= end);
        changes.extend(after.map(|item| ProjectAction::Item(item::ItemAction::RemoveItem { id: item.id })));
        // One the rules keep (locked, say): the solo cleared all the same.
        if let Ok(state) = self.state.apply_all(&changes).or_else(|_| self.state.apply_all(&changes[..1])) {
            self.state = state;
        }
        self
    }
}

/// Plain from `track` to the master, the way its sound goes there: each
/// strip on the way at unity, centred, its envelopes off and its effects
/// out, so what reaches the master is what the track puts out. A strip that
/// feeds its folder (or the master) goes there, its other ways out muted;
/// one that doesn't (`MAINSEND 0`: a stem folder reaching the mix through a
/// send to a bus) goes by its first unmuted send to a track, that send made
/// plain (unity, centred, post-fader, its envelopes off), its others muted
/// (a key, into channels 3 and up, is never the way: it's a sidechain).
/// The Coco mix's stems reach the master through a bus folder's send to a
/// BASS BUS, an INST BUS and a MIX BUS: only the folders above a track were
/// made plain, so each bus's trim ride (−1.2 dB in a verse) and MIX BUS's
/// effect were in every stem's point. The point's own sends out stay as
/// [`sends_out_muted`] left them, but for the one its sound goes by, and
/// every other send into a strip on the way is muted.
fn plain_route(state: &ProjectState, track: TrackId, actions: &mut Vec<ProjectAction>) {
    let mut strips = vec![(StripId::Master(MasterWord::Master), Chain::Master)];
    let mut seen = vec![track];
    let mut ways: Vec<routing::SendId> = Vec::new();
    let mut at = track;
    loop {
        let next = if state.routing.parent_send(at) {
            if at != track {
                mute_sends(state, at, None, actions);
            }
            state.tracks.get(at).and_then(|t| t.parent)
        } else {
            // Not a key (into channels 3 and up: a sidechain, never heard,
            // as the solo has it): the Coco mix's vocal folder keys eight
            // tracks before its send to the LEAD VOX BUS.
            let heard = |send: &&routing::Send| !matches!(send.to, routing::Destination::Track { channels, .. } if channels.start >= 2);
            let mut sends: Vec<&routing::Send> = state
                .routing
                .sends_from(at)
                .filter(|send| !send.muted && send.to_track_id().is_some())
                .filter(heard)
                .collect();
            sends.sort_by_key(|send| send.id.0);
            let Some(route) = sends.first() else {
                // Going nowhere (no parent send, no send that's heard): for
                // the point, to its folder or the master, as REAPER renders
                // a stem whatever comes after it. The Coco mix's vocal folder
                // cut from its bus went nowhere, and its singer's point was
                // silent.
                actions.push(ProjectAction::Routing(routing::RoutingAction::SetParentSend {
                    track: at,
                    on: true,
                }));
                if at != track {
                    mute_sends(state, at, None, actions);
                }
                let Some(parent) = state.tracks.get(at).and_then(|t| t.parent) else {
                    break;
                };
                if seen.contains(&parent) {
                    break;
                }
                seen.push(parent);
                strips.push((StripId::Track(parent), Chain::Track(parent)));
                at = parent;
                continue;
            };
            plain_send(state, route, actions);
            ways.push(route.id);
            if at == track {
                // `sends_out_muted` muted it with the rest of the point's.
                actions.push(ProjectAction::Routing(routing::RoutingAction::SetSendMute {
                    id: route.id,
                    muted: false,
                }));
            } else {
                mute_sends(state, at, Some(route.id), actions);
            }
            route.to_track_id()
        };
        // On to the master: done.
        let Some(next) = next else { break };
        if seen.contains(&next) {
            break;
        }
        seen.push(next);
        strips.push((StripId::Track(next), Chain::Track(next)));
        at = next;
    }
    // Nothing else comes in on the way: a send into a strip past the
    // track, from anything but the way itself, muted. (The Coco mix's
    // vocal folder keys the BGVs folder, so the solo has it feed, and a
    // feeder plays into every send it has: its send to a reverb on the
    // BGVs' way put the lead vocal in the backing vocal's point.)
    let on_the_way: Vec<TrackId> = seen.iter().copied().filter(|id| *id != track).collect();
    for send in state.routing.sends() {
        let into = send.to_track_id().is_some_and(|to| on_the_way.contains(&to));
        if into && !send.muted && !ways.contains(&send.id) && !inside(state, send.from, track) {
            actions.push(ProjectAction::Routing(routing::RoutingAction::SetSendMute {
                id: send.id,
                muted: true,
            }));
        }
    }
    // A muted folder silences what's inside whichever way it leaves, so the
    // ones around the way that aren't on it are opened too.
    for folder in seen.iter().flat_map(|id| folders_around(state, *id)) {
        let strip = StripId::Track(folder);
        if state.mixer.strip(folder).muted && !strips.iter().any(|(on_way, _)| *on_way == strip) {
            actions.push(ProjectAction::Mixer(MixerAction::SetMute { id: strip, muted: false }));
        }
    }
    for (strip, chain) in strips {
        plain_fader(state, strip, actions);
        effects_out(state, chain, 0, actions);
    }
}

/// The folders `track` is in, nearest first.
fn folders_around(state: &ProjectState, track: TrackId) -> impl Iterator<Item = TrackId> {
    let parent = |id: TrackId| state.tracks.get(id).and_then(|track| track.parent);
    core::iter::successors(parent(track), move |id| parent(*id))
}

/// Whether `track` is `folder` or inside it.
fn inside(state: &ProjectState, track: TrackId, folder: TrackId) -> bool {
    let mut at = Some(track);
    while let Some(id) = at {
        if id == folder {
            return true;
        }
        at = state.tracks.get(id).and_then(|t| t.parent);
    }
    false
}

/// `track`'s unmuted sends muted, but `keep`.
fn mute_sends(state: &ProjectState, track: TrackId, keep: Option<routing::SendId>, actions: &mut Vec<ProjectAction>) {
    for send in state.routing.sends_from(track) {
        if !send.muted && Some(send.id) != keep {
            actions.push(ProjectAction::Routing(routing::RoutingAction::SetSendMute {
                id: send.id,
                muted: true,
            }));
        }
    }
}

/// `send` passing its sound as it is: unity, centred, its polarity kept,
/// after the fader (the fader on the way is plain), its envelopes off.
fn plain_send(state: &ProjectState, send: &routing::Send, actions: &mut Vec<ProjectAction>) {
    use routing::RoutingAction::{SetSendLevel, SetSendPan, SetSendTap};
    for action in [
        SetSendLevel { id: send.id, gain: 1.0 },
        SetSendPan { id: send.id, pan: 0.0 },
        SetSendTap {
            id: send.id,
            tap: routing::Tap::PostFader,
        },
    ] {
        actions.push(ProjectAction::Routing(action));
    }
    for target in [
        automation::Target::SendVolume(send.id),
        automation::Target::SendPan(send.id),
        automation::Target::SendMute(send.id),
    ] {
        let address = target.address();
        for envelope in state.automation.envelopes() {
            if envelope.target == address {
                actions.push(ProjectAction::Automation(automation::AutomationAction::SetEnvelopeBypassed {
                    id: envelope.id,
                    bypassed: true,
                }));
            }
        }
    }
}

/// `strip`'s fader doing nothing: unity, centred, balance at 0 dB, full
/// width, its polarity as it is, not muted, and the envelopes that move it
/// (volume, trim, pan, width, mute) off.
fn plain_fader(state: &ProjectState, strip: StripId, actions: &mut Vec<ProjectAction>) {
    use parameters::{Holder, strip as of};
    for action in [
        // A fader the person locked is theirs to move; this is a copy.
        MixerAction::SetVolumeLocked {
            id: strip,
            locked: false,
            level: None,
        },
        MixerAction::SetVolume { id: strip, gain: 1.0 },
        MixerAction::SetPan { id: strip, pan: 0.0 },
        MixerAction::SetPanMode {
            id: strip,
            mode: Some(mixer::PanMode::Balance),
        },
        MixerAction::SetPanLaw { id: strip, law: Some(1.0) },
        MixerAction::SetWidth { id: strip, width: 1.0 },
        MixerAction::SetPolarity {
            id: strip,
            inverted: false,
        },
        MixerAction::SetMute { id: strip, muted: false },
    ] {
        actions.push(ProjectAction::Mixer(action));
    }
    let holder = match strip {
        StripId::Track(track) => Holder::Track(track.0),
        StripId::Master(_) => Holder::Master,
    };
    let fader = [of::VOLUME, of::TRIM_VOLUME, of::PAN, of::WIDTH, of::MUTE];
    for envelope in state.automation.envelopes() {
        if envelope.target.holder == holder
            && fader
                .iter()
                .any(|name| envelope.target.parameter == parameters::ParameterId::Name((*name).into()))
        {
            actions.push(ProjectAction::Automation(automation::AutomationAction::SetEnvelopeBypassed {
                id: envelope.id,
                bypassed: true,
            }));
        }
    }
}

/// Every send from `track` or a track inside it to a track outside it,
/// muted: what a point hears is what the track puts into its parent.
fn sends_out_muted(state: &ProjectState, track: TrackId, actions: &mut Vec<ProjectAction>) {
    let inside = |mut at: Option<TrackId>| {
        while let Some(id) = at {
            if id == track {
                return true;
            }
            at = state.tracks.get(id).and_then(|t| t.parent);
        }
        false
    };
    for send in state.routing.sends() {
        let leaves = send.to_track_id().is_none_or(|to| !inside(Some(to)));
        if inside(Some(send.from)) && leaves && !send.muted {
            actions.push(ProjectAction::Routing(routing::RoutingAction::SetSendMute {
                id: send.id,
                muted: true,
            }));
        }
    }
}

/// The effects of `chain` from place `from` (0: all) taken out: a plain
/// chain's blocks from that place, or a chain run whole (one place) when
/// it's all of them.
fn effects_out(state: &ProjectState, chain: Chain, from: usize, actions: &mut Vec<ProjectAction>) {
    let Some(of) = state.effects.chain(chain) else { return };
    let action = |action| ProjectAction::Effects(EffectsAction { owner: chain, action });
    match effect_chains::plain(of) {
        Some(layer) => actions.extend(layer.blocks.iter().skip(from).map(|block| {
            action(signal::ChainAction::RemoveBlock {
                layer: layer.name.clone(),
                block: block.id.clone(),
            })
        })),
        None if from == 0 => actions.push(action(signal::ChainAction::ReplaceChain {
            chain: effect_chains::new_chain(chain),
        })),
        None => {}
    }
}

/// What each kind of export of `project` as it is now would go without, of
/// the effects `off` ([`Engine::effects_off`]), in the words its own report
/// uses. `tracks` are the ones stems are made of. One still loading is
/// waited for, so it isn't named.
#[must_use]
pub fn left_out_of_exports(project: &ProjectState, off: &[EffectOff], tracks: &[TrackId]) -> render::LeftOut {
    let off: Vec<EffectOff> = off.iter().filter(|one| !one.loading).cloned().collect();
    let gone = failures::gone(project, &off);
    if gone.is_empty() {
        return render::LeftOut::default();
    }
    // As it's played for each: what's soloed counts in the plain mix only.
    let playing = |actions: &[ProjectAction]| project.apply_all(actions).unwrap_or_else(|_| project.clone());
    let in_the_mix = |state: &ProjectState| said(&failures::Heard::in_the_mix(state).of(state, &gone));
    let whole = playing(&nothing_soloed(project));
    let solo = |id: &TrackId| ProjectAction::Mixer(MixerAction::SetSolo { id: *id, soloed: true });
    let stems: Vec<ProjectAction> = nothing_soloed(project).into_iter().chain(tracks.iter().map(solo)).collect();
    render::LeftOut {
        mix: in_the_mix(project),
        whole_mix: in_the_mix(&whole),
        stems: in_the_mix(&playing(&stems)),
        alone: said(&failures::Heard::alone(&whole, tracks).of(&whole, &gone)),
    }
}

fn said(gone: &[&failures::Gone]) -> Vec<String> {
    gone.iter().map(|one| one.said.clone()).collect()
}

/// What makes the copy hear `hears`.
fn hearing(state: &ProjectState, hears: &Hears) -> Result<Vec<ProjectAction>, String> {
    let mut actions = match hears {
        Hears::Master => Vec::new(),
        Hears::Solo { .. } | Hears::Version { .. } | Hears::Point { .. } => nothing_soloed(state),
    };
    match hears {
        Hears::Master => {}
        Hears::Solo { tracks } => {
            actions.extend(
                tracks
                    .iter()
                    .map(|id| ProjectAction::Mixer(MixerAction::SetSolo { id: *id, soloed: true })),
            );
        }
        Hears::Version { heard, silent } => version_heard(state, heard, silent, &mut actions),
        Hears::Point { point } => {
            let track = point.track;
            crate::taps::check(state, point)?;
            actions.push(ProjectAction::Mixer(MixerAction::SoloOnly { id: track }));
            sends_out_muted(state, track, &mut actions);
            plain_route(state, track, &mut actions);
            let own = Chain::Track(track);
            match &point.at {
                // After its fader a track in a muted folder puts out as much as
                // a muted one: nothing.
                Tap::PostFader if state.mixer.in_a_muted_folder(&state.tracks, track) => {
                    actions.push(ProjectAction::Mixer(MixerAction::SetMute {
                        id: StripId::Track(track),
                        muted: true,
                    }));
                }
                Tap::PostFader => {}
                Tap::PostFx => plain_fader(state, StripId::Track(track), &mut actions),
                Tap::FxOut { place } => {
                    plain_fader(state, StripId::Track(track), &mut actions);
                    effects_out(state, own, *place as usize, &mut actions);
                }
                Tap::FxIn { place } => {
                    plain_fader(state, StripId::Track(track), &mut actions);
                    effects_out(state, own, place.saturating_sub(1) as usize, &mut actions);
                }
                Tap::Input | Tap::PreFx => {
                    plain_fader(state, StripId::Track(track), &mut actions);
                    effects_out(state, own, 0, &mut actions);
                }
                Tap::BlockPre { .. } | Tap::BlockPost { .. } => return Err("a block inside Signal isn't tapped yet".into()),
            }
        }
    }
    // This copy records the master, not the device mix. Hardware
    // sends (a cue click, for example) bypass the master entirely.
    for send in state.routing.sends() {
        if matches!(send.to, routing::Destination::Hardware { .. }) && !send.muted {
            actions.push(routing::RoutingAction::SetSendMute { id: send.id, muted: true }.into());
        }
    }
    Ok(actions)
}

/// One version of the song: `heard` unmuted, and `silent` muted with every
/// track a VCA in it leads, whatever mute rides they have: another
/// language's voice never comes through in this one's file.
fn version_heard(state: &ProjectState, heard: &BTreeSet<TrackId>, silent: &BTreeSet<TrackId>, actions: &mut Vec<ProjectAction>) {
    let mute = |id: TrackId, muted| {
        ProjectAction::Mixer(MixerAction::SetMute {
            id: StripId::Track(id),
            muted,
        })
    };
    actions.extend(heard.iter().map(|id| mute(*id, false)));
    let led = |id: TrackId| !heard.contains(&id) && !state.groups.vca_leads(id).is_disjoint(silent);
    let off: BTreeSet<TrackId> = state
        .tracks
        .all()
        .iter()
        .map(|track| track.id)
        .filter(|id| silent.contains(id) || led(*id))
        .collect();
    actions.extend(off.iter().map(|id| mute(*id, true)));
    for envelope in state.automation.envelopes() {
        if off.iter().any(|id| envelope.target == automation::Target::Mute(*id).address()) {
            actions.push(ProjectAction::Automation(automation::AutomationAction::SetEnvelopeBypassed {
                id: envelope.id,
                bypassed: true,
            }));
        }
    }
}

/// What the person soloed, kept safe from solos or set about them, undone: a
/// stem has in it what was asked for, whatever they were listening to (a
/// track kept safe was in every one).
fn nothing_soloed(state: &ProjectState) -> Vec<ProjectAction> {
    let safe = state.tracks.all().iter().filter(|track| state.mixer.strip(track.id).solo_safe);
    let mut actions: Vec<MixerAction> = safe.map(|track| MixerAction::SetSoloSafe { id: track.id, safe: false }).collect();
    if state.mixer.exclusive_solo {
        actions.push(MixerAction::SetExclusiveSolo { on: false });
    }
    if state.mixer.solo_mode != mixer::SoloMode::InPlace {
        actions.push(MixerAction::SetSoloMode {
            mode: mixer::SoloMode::InPlace,
        });
    }
    actions.push(MixerAction::ClearSolo);
    actions.into_iter().map(ProjectAction::Mixer).collect()
}

/// How far either side of what is rendered an item is still loaded,
/// seconds: past any latency the copy plays on for.
const NEAR: f64 = 2.0;

/// How long before a passage its copy starts playing, unheard, seconds:
/// what a compressor, a leveller, a gate or an echo is at by then is what it
/// is at there in the whole song. Started cold, a passage's first second was
/// up to 6 dB from what's heard when the song plays.
const RUN_UP: f64 = 4.0;

/// Where a copy heard from `from` starts, seconds, and the frames it plays
/// before that: whole frames, so the passage is the song's, frame for frame.
fn run_up(from: f64, rate: u32) -> (f64, u64) {
    let rate = f64::from(rate);
    let first = (from * rate).round().max(0.0);
    let before = (RUN_UP * rate).min(first);
    if before == 0.0 {
        return (from, 0);
    }
    ((first - before) / rate, before as u64)
}

/// The project with only the items that sound between `from` and `upto`:
/// a copy is built an item at a time, and a kit cut at every hit has twenty
/// thousand of them (25 s before the first sample of a listen).
pub(crate) fn sounding(state: ProjectState, from: f64, upto: f64) -> ProjectState {
    let elsewhere: Vec<ProjectAction> = state
        .items
        .all()
        .iter()
        // Before the stretch, only recordings: an instrument played from the
        // song's start still has a MIDI item's program change and its tail.
        // Nor the notes after it: a sampler with a part of its own anywhere
        // doesn't follow an edit's hits.
        .filter(|item| {
            item.kind != midi_item::KIND && (item.position > upto + NEAR || (item.kind == audio_item::KIND && item.end() < from - NEAR))
        })
        .map(|item| ProjectAction::Item(item::ItemAction::RemoveItem { id: item.id }))
        .collect();
    if elsewhere.is_empty() {
        return state;
    }
    // One the rules keep (locked, say) keeps them all: slower, the same sound.
    state.apply_all(&elsewhere).unwrap_or(state)
}

/// The tracks `heard` silences by the mixer's own solo rule
/// ([`mixer::Mixer::passes`]). One in `tapped` isn't: a tap before its
/// fader hears it all the same.
fn silenced(state: &ProjectState, heard: &[ProjectAction], tapped: &[TrackId]) -> BTreeSet<TrackId> {
    let Ok(after) = state.apply_all(heard) else {
        return BTreeSet::new();
    };
    let Some(passes) = after.mixer.passes(&after.tracks, &after.routing) else {
        return BTreeSet::new();
    };
    after
        .tracks
        .all()
        .iter()
        .zip(&passes)
        .filter(|(track, pass)| **pass == mixer::Pass::Off && !tapped.contains(&track.id))
        .map(|(track, _)| track.id)
        .collect()
}

/// The items and effects on the tracks `off`, taken out of the copy: what
/// can't be heard is never loaded or hosted. A copy's players load every
/// item's media whole (it renders offline, never streaming), so a listen to
/// one point of a 24-track song read all 24 files first: 8.6 s for a 10 s
/// listen.
fn emptied(state: &ProjectState, off: &BTreeSet<TrackId>) -> Vec<ProjectAction> {
    let mut actions: Vec<ProjectAction> = state
        .items
        .all()
        .iter()
        .filter(|item| off.contains(&item.track))
        .map(|item| ProjectAction::Item(item::ItemAction::RemoveItem { id: item.id }))
        .collect();
    // Nor their effects hosted: a plug-in on a silent track is made, loaded and run for nothing.
    for track in off {
        effects_out(state, Chain::Track(*track), 0, &mut actions);
    }
    actions
}

/// A copy of the song, playing offline, lined up: what it renders starts
/// where the song does, not as late as its graph is. Dropped, its plug-ins'
/// instances go with it.
struct Copy {
    workers: graph_engine::Workers,
    device_busy: Arc<dyn Fn() -> bool + Send + Sync>,
    pub(crate) alerts: Arc<failures::Alerts>,
    engine: Engine,
    failures: failures::Watch,
    from: f64,
    /// The frames it plays, unheard, before what it's asked for ([`run_up`]).
    before: u64,
    lined_up: bool,
    /// Where its effects' sleep is added up when it's done.
    slept: Arc<std::sync::atomic::AtomicU64>,
}

impl Drop for Copy {
    fn drop(&mut self) {
        self.slept
            .fetch_add(self.engine.effects_slept(), std::sync::atomic::Ordering::Relaxed);
        self.engine.release_plugins();
    }
}

/// A copy with points tapped in time with its mix ([`Mixdown::start_tapped`]).
struct TappedCopy {
    copy: Copy,
    taps: crate::taps::EngineTaps,
    points: Vec<render::Point>,
}

impl Mixing for TappedCopy {
    fn losses(&self) -> &[String] {
        self.copy.losses()
    }
    fn warnings(&self) -> Vec<String> {
        self.copy.warnings()
    }
    fn render(&mut self, frames: u64, out: &mut Vec<f32>) -> Result<(), String> {
        self.copy.render(frames, out)
    }
}

impl render::TappedMixing for TappedCopy {
    fn tapped_warnings(&self, point: usize) -> Vec<String> {
        let Some(point) = self.points.get(point) else { return Vec::new() };
        let (state, gone) = self.copy.gone();
        said(&failures::Heard::alone(&state, &[point.track]).of(&state, &gone))
    }

    fn tapped(&mut self, frames: usize) -> Vec<Vec<f32>> {
        self.points
            .iter()
            .map(|point| self.taps.last(point, frames).unwrap_or_default())
            .collect()
    }
}

impl Copy {
    /// What it played without. This private render is finished, so no other
    /// graph owns the lock.
    fn gone(&self) -> (ProjectState, Vec<failures::Gone>) {
        let state = self.engine.project.state();
        let gone = failures::gone(&state, &self.engine.effects_off().unwrap_or_default());
        (state, gone)
    }
}

impl Mixing for Copy {
    fn losses(&self) -> &[String] {
        &self.failures.losses
    }
    fn unavailable(&self) -> Vec<(Option<u64>, String)> {
        let (state, gone) = self.gone();
        let heard = failures::Heard::in_the_mix(&state).of(&state, &gone);
        heard.into_iter().map(|one| (one.on_the_master(), one.said.clone())).collect()
    }
    fn warnings(&self) -> Vec<String> {
        self.unavailable().into_iter().map(|(_, said)| said).collect()
    }
    /// The next `frames` frames. The first time, its run-up ([`run_up`]) and
    /// the graph's latency are played and dropped first, as the old engine's render did (its
    /// master `line_up` by the song's latency, `listen/render.rs`): the
    /// render is the song in time, whatever its effects' latency.
    fn render(&mut self, frames: u64, out: &mut Vec<f32>) -> Result<(), String> {
        // Check on every pull, including during a long export, off the
        // audio thread. Recording and stopped input monitoring count too.
        let busy = (self.device_busy)();
        self.workers.set_serial_export(busy);
        realtime_thread::give_way_while(busy);
        if !self.lined_up {
            self.lined_up = true;
            let late = self.engine.latency().map_err(|why| why.to_string())?;
            self.failures.begin(&self.engine, late);
            let unheard = u64::from(late) + self.before;
            if unheard > 0 {
                let mut dropped = Vec::new();
                self.engine.render_into(unheard, &mut dropped).map_err(|why| why.to_string())?;
            }
        }
        self.engine.render_into(frames, out).map_err(|why| why.to_string())?;
        self.failures.check(&self.alerts, self.engine.config.rate.hz(), self.from)
    }
}

impl SongAsItWas {
    /// A copy of the song playing from `from` to `upto`, hearing `hears`,
    /// with taps on `tapped`; `mix` no: only what those taps hear.
    fn copy(&self, hears: &Hears, (from, upto): (f64, f64), tapped: &[TrackId], mix: bool) -> Result<Copy, String> {
        let (from, before) = run_up(from, self.config.rate.hz());
        let state = sounding(self.state.clone(), from, upto);
        // The live engine's plug-in host, and what its instances held:
        // the copy makes instances of its own (the live ones play on,
        // untouched) and loads that state into them (old Studio's render
        // ran copies: `locate_pdc`/`pdc_tests`, old_pdc.rs).
        let (hosting, built_ins) = {
            let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
            (mix.hosting.clone(), mix.built_ins.clone())
        };
        // Playing from `from` on its first block, the metronome off: a
        // render starts there, nothing faded in (a `Play` would fade in
        // over `transport::DECLICK_FRAMES`, as live play does).
        let playing = TransportState::new(self.config.rate, self.config.bpm)
            .apply(TransportAction::SetMetronome { on: false }, 0)
            .and_then(|state| state.apply(TransportAction::Seek { seconds: from }, 0))
            .and_then(|state| state.apply(TransportAction::Play, 0))
            .map_err(|why| why.to_string())?;
        // A copy hears nothing: it renders what's in the song.
        let copy = crate::start_shared(
            Config {
                output: Output::Offline,
                realtime_workers: Some(false),
                // More helpers than the device uses on large machines.
                // Beyond twelve, contention outweighed the gain on long
                // mixes. Honour an explicit count, including serial.
                workers: if self.as_played {
                    self.config.workers
                } else {
                    Some(
                        self.config
                            .workers
                            .unwrap_or_else(|| std::thread::available_parallelism().map_or(0, |n| n.get().saturating_sub(1).min(12))),
                    )
                },
                channels: 2,
                // Rendered in the offline block, at least: fewer crossings
                // into sandboxed plug-ins for the same sound.
                block_frames: self.block_frames(),
                inputs: 0,
                loopback: None,
                transport: Some(playing),
                ..self.config
            },
            hosting,
            built_ins,
            // Its takes have been heard; a song not open has its own.
            self.tuner.clone(),
        )
        .map_err(|why| why.to_string())?;
        // Already the copy: refused below, it lets go of what it made.
        let workers = {
            let mut mix = copy.mix.lock().unwrap_or_else(PoisonError::into_inner);
            mix.graph.for_export();
            if self.mastering && !matches!(hears, Hears::Solo { .. } | Hears::Point { .. }) {
                mix.mastering = crate::parts::mastering::Mastered::Printed;
            }
            mix.strikes = crate::parts::mix::strikes_in(&self.state);
            mix.graph.workers().clone()
        };
        let copy = Copy {
            workers,
            device_busy: self.device_busy.clone(),
            engine: copy,
            failures: Default::default(),
            from,
            before,
            alerts: self.alerts.clone(),
            lined_up: false,
            slept: Arc::clone(&self.slept),
        };
        // No video part: only the copy's sound is kept, and a render would
        // wait for every picture of the song.
        copy.engine.media_in(Path::new(&self.media));
        let mut heard = hearing(&state, hears)?;
        if !tapped.is_empty() {
            // A point asked for is written whatever is soloed.
            heard.extend(nothing_soloed(&state));
        }
        let mut off = silenced(&state, &heard, tapped);
        let mut unheard = Vec::new();
        if !mix {
            let feeding = crate::quiet::tracks_feeding(&state, tapped);
            off.extend(state.tracks.all().iter().map(|track| track.id).filter(|id| !feeding.contains(id)));
            effects_out(&state, Chain::Master, 0, &mut unheard);
        }
        unheard.extend(emptied(&state, &off));
        // Before the copy is built, so what's taken out is never in it.
        let mut actions = state.apply_all(&unheard).map_err(|why| why.to_string())?.building_actions();
        actions.extend(heard);
        copy.engine.project.execute_all(actions).map_err(|why| why.to_string())?;
        copy.engine.load_plugin_states(self.plugins.clone());
        if matches!(hears, Hears::Master) && tapped.is_empty() {
            // A fresh master print has no tails from before the mute,
            // and no live edits can reopen a route. Keep the graph's
            // latency and all audible sends, including pre-fader keys.
            let mut mix = copy.engine.mix.lock().unwrap_or_else(PoisonError::into_inner);
            let unheard = mix.unheard.clone();
            mix.quiet_after(&unheard);
        }
        Ok(copy)
    }
}

/// Playback ignores annotations and unused space after the last note.
/// Export additionally needs the individual stem lengths and its fallback
/// for documents with nothing routed to the master.
pub(crate) fn playback_end(state: &ProjectState, rate: time::SampleRate) -> f64 {
    if let Some(end) = render::end_marker(&state.marks) {
        return end;
    }
    let heard = crate::quiet::tracks_in_the_mix(state);
    let song = item::Song::new(&state.tempo, &state.timebases);
    let (end, _) = heard_ends(state, &heard, |item, until| match item.kind.as_str() {
        audio_item::KIND => Some(until),
        midi_item::KIND => midi_item_player::schedule(&[item], &song, rate)
            .notes
            .iter()
            .filter(|note| note.start as f64 / f64::from(rate.hz()) < until)
            .map(|note| (note.end as f64 / f64::from(rate.hz())).min(until))
            .reduce(f64::max),
        _ => None,
    });
    end
}

fn heard_ends(
    state: &ProjectState,
    heard: &std::collections::BTreeSet<TrackId>,
    until: impl Fn(&item::Item, f64) -> Option<f64>,
) -> (f64, BTreeMap<TrackId, f64>) {
    let mut each: BTreeMap<TrackId, f64> = BTreeMap::new();
    for item in state.items.all().iter().filter(|item| !item.muted) {
        let end = each.entry(item.track).or_default();
        if item.end() > *end
            && let Some(until) = state.heard_until(item).and_then(|end| until(item, end))
        {
            *end = until.max(*end);
        }
    }
    // The sampler hears the edited strikes even with the microphone lanes
    // turned off. Its notes are made for the player, never stored as items.
    // Count the last played slice, not unused takes or later empty slices.
    for (track, strikes) in crate::parts::mix::strikes_in(state) {
        let Some(last) = strikes.iter().map(|hit| hit.position).reduce(f64::max) else {
            continue;
        };
        let Some(group) = project_graph::sampler_hits(state, track).and_then(|(id, _)| state.editing.group(editing::EditGroupId(id)))
        else {
            continue;
        };
        let slice = group
            .tracks
            .iter()
            .filter_map(|mic| {
                let lane = mic.lanes.as_ref()?.edit;
                state
                    .items
                    .on(mic.track)
                    .filter(|item| !item.muted && item.lane == Some(lane) && item.position <= last && last < item.end())
                    .map(item::Item::end)
                    .reduce(f64::max)
            })
            .reduce(f64::max);
        // A bare marker has no slice. Allow one tail detection window
        // for the attack instead of cutting it at the 5 ms MIDI note-off.
        let end = slice.unwrap_or(last + f64::from(render::TAIL_QUIET_MS) / 1000.);
        let entry = each.entry(track).or_default();
        *entry = entry.max(end);
    }
    let mix = each
        .iter()
        .filter(|(track, _)| heard.contains(track))
        .map(|(_, end)| *end)
        .fold(0.0, f64::max);
    (mix, each)
}

/// Where the last item heard in the mix ends, seconds: a click for the
/// headphones, a muted folder kept for comparing or a muted item isn't heard
/// in a render, and would end it in minutes of silence. With nothing in the
/// mix, where the items end all the same. And the tracks that aren't in it
/// and play on past that ([`SongNow::longer`]), each with where the last of
/// what it plays, holds and is sent ends.
fn ends(state: &ProjectState) -> (f64, Vec<(TrackId, f64)>) {
    let heard = crate::quiet::tracks_in_the_mix(state);
    let (mix, mut each) = heard_ends(state, &heard, |_, end| Some(end));
    if mix == 0.0 {
        return (state.items_end(), Vec::new());
    }
    let held = state.tracks.all().iter().filter_map(|track| Some((track.id, track.parent?)));
    let sent = state
        .routing
        .sends()
        .iter()
        .filter(|send| !send.muted)
        .filter_map(|send| match send.to {
            routing::Destination::Track { track, .. } => Some((send.from, track)),
            routing::Destination::Hardware { .. } => None,
        });
    let into: Vec<(TrackId, TrackId)> = held.chain(sent).collect();
    // Ends only grow, each to another's: go round until none does.
    let mut grew = true;
    while grew {
        grew = false;
        for (from, to) in &into {
            let end = each.get(from).copied().unwrap_or_default();
            let there = each.entry(*to).or_default();
            grew |= end > *there;
            *there = end.max(*there);
        }
    }
    let longer = each.into_iter().filter(|(track, end)| *end > mix && !heard.contains(track));
    (mix, longer.collect())
}

/// The song `state` holds, in `session` (or, without one, its media in `media`).
fn song_of(state: &ProjectState, session: Option<PathBuf>, media: String) -> SongNow {
    let (items_end, longer) = ends(state);
    SongNow {
        title: session.as_deref().map_or_else(|| "Mix".to_string(), crate::song_name),
        folder: session.map_or(media, |folder| folder.display().to_string()),
        items_end,
        longer,
        tracks: state.tracks.clone(),
        marks: state.marks.clone(),
        selection: None,
        media: audio_item::sources(state.items.all())
            .filter(|source| !source.is_empty())
            .map(str::to_owned)
            .collect(),
        key: key_of(state),
    }
}

/// The file at `path` (from `folder`, or whole), interleaved stereo at `rate`.
fn sound_file(folder: &Path, path: &str, rate: u32) -> Result<Vec<f32>, String> {
    use media::MediaStore as _;
    let best = media_store::Quality::Best;
    let store = media_store::FileStore::new(time::SampleRate::constant(rate)).qualities(best, best);
    store.set_folder(folder.to_string_lossy().into_owned());
    let id = media::MediaId::from(path);
    let unread = |why: media::MediaError| format!("{path}: {why}");
    // Its header first: an hour of sound isn't decoded to be refused.
    let header = store.read(id.clone()).map_err(unread)?;
    let seconds = header.frames() as f64 / f64::from(header.rate().max(1));
    if seconds > render::MAX_SOUND_S {
        return Err(format!(
            "{path} is {:.0} minutes long: at most {:.0}",
            seconds / 60.0,
            render::MAX_SOUND_S / 60.0
        ));
    }
    if !(1..=2).contains(&header.channels()) {
        return Err(format!("{path} has {} channels: compare a mono or stereo file", header.channels()));
    }
    store.load(id.clone()).map_err(unread)?;
    let audio = store.audio(id).ok_or_else(|| format!("{path}: nothing was read"))?;
    let (left, right) = (audio.channel(0), audio.channel(audio.channel_count() - 1));
    Ok(left.iter().zip(right).flat_map(|(l, r)| [*l, *r]).collect())
}

impl Mixdown for EngineMixdown {
    fn rate(&self) -> u32 {
        self.config.rate.hz()
    }

    fn song(&self) -> SongNow {
        song_of(&self.project.state(), self.session.folder(), self.folder())
    }

    fn keeps_analysis(&self) -> bool {
        self.session.folder().is_some()
    }

    fn content_key(&self) -> u64 {
        crate::song_analysis::content_key(&self.project.state())
    }

    /// Read from the files as the song open names them, in a store of its
    /// own (nothing loaded into playback's).
    fn stems(&self, rate: u32) -> Result<render::Stems, String> {
        crate::song_analysis::stems(&self.project.state(), Path::new(&self.folder()), rate)
    }

    fn trace(&self, asked: &render::TraceSound) -> Result<render::SoundTraced, render::ListenError> {
        crate::sound_path::traced(&self.project.state(), asked)
    }

    fn soloed(&self) -> bool {
        let state = self.project.state();
        !matches!(state.mixer.solo_mode, mixer::SoloMode::Pfl | mixer::SoloMode::Afl) && state.mixer.soloing()
    }

    /// Any file the app plays, in a store of its own (nothing loaded into
    /// playback's).
    fn sound_file(&self, path: &str, rate: u32) -> Result<Vec<f32>, String> {
        sound_file(Path::new(&self.song().folder), path, rate)
    }

    fn start(&self, hears: &Hears, from: f64, upto: f64) -> Result<Box<dyn Mixing>, String> {
        self.as_it_is().start(hears, from, upto)
    }

    fn start_tapped(
        &self,
        points: &[render::Point],
        mix: bool,
        from: f64,
        upto: f64,
        keep: usize,
    ) -> Result<Box<dyn render::TappedMixing>, String> {
        self.as_it_is().start_tapped(points, mix, from, upto, keep)
    }
}

impl Mixdown for SongAsItWas {
    fn rate(&self) -> u32 {
        self.config.rate.hz()
    }

    fn song(&self) -> SongNow {
        song_of(&self.state, self.session.clone(), self.media.clone())
    }

    fn trace(&self, asked: &render::TraceSound) -> Result<render::SoundTraced, render::ListenError> {
        crate::sound_path::traced(&self.state, asked)
    }

    fn start(&self, hears: &Hears, from: f64, upto: f64) -> Result<Box<dyn Mixing>, String> {
        Ok(Box::new(self.copy(hears, (from, upto), &[], true)?))
    }

    fn start_tapped(
        &self,
        points: &[render::Point],
        mix: bool,
        from: f64,
        upto: f64,
        keep: usize,
    ) -> Result<Box<dyn render::TappedMixing>, String> {
        let copy = self.copy(
            &Hears::Master,
            (from, upto),
            &points.iter().map(|point| point.track).collect::<Vec<_>>(),
            mix,
        )?;
        let taps = crate::taps::EngineTaps {
            wake: Arc::default(),
            mix: Arc::clone(&copy.engine.mix),
            project: copy.engine.project.clone(),
            rate: self.config.rate.hz(),
        };
        taps.open_aligned(points, keep)?;
        Ok(Box::new(TappedCopy {
            copy,
            taps,
            points: points.to_vec(),
        }))
    }
}

impl SongAsItWas {
    /// The same song, its mix through its mastering section.
    ///
    /// # Errors
    /// There's nothing in it: a file without it isn't what was asked for.
    pub(crate) fn mastered(mut self) -> Result<Self, String> {
        if !mastering_section::is_used(&self.state.effects) {
            return Err(mastering_section::Refused::NothingInIt.to_string());
        }
        self.mastering = true;
        Ok(self)
    }

    /// Apply the entry's controls to the offline copy alone. A limiter
    /// already on the master keeps its release and stereo settings.
    pub(crate) fn master_for_album(&mut self, plan: &setlist::AlbumTrack) -> Result<Vec<String>, String> {
        use signal::{Block, BlockKind, ChainAction};
        let effects = &mut self.state.effects;
        let owner = Chain::Master;
        let chain = effects.chain(owner).cloned().unwrap_or_else(|| effect_chains::new_chain(owner));
        let blocks = chain.lanes.iter().flat_map(|l| l.blocks.iter());
        let mut names: Vec<_> = blocks.clone().map(|b| b.shown_name().to_owned()).collect();
        let active = |b: &&Block| matches!(&b.kind,BlockKind::Signal(kind) if kind=="master-limiter") && !b.bypass && !b.unloaded;
        let existing = blocks.clone().find(active);
        let requested = plan.drive_tenths_db.is_some() || plan.ceiling_tenths_db.is_some();
        if existing.is_none() && !requested {
            return Ok(names);
        }
        if chain.lanes.len() != 1 || self.state.mixer.master.gain != 1.0 {
            return Err("the mastering limiter needs a serial master chain and unity master fader".into());
        }
        let layer = &chain.lanes[0];
        let mut values = vec![("match".to_owned(), 0.0)];
        for (key, value) in [("in_gain", plan.drive_tenths_db), ("ceiling", plan.ceiling_tenths_db)] {
            if let Some(db) = value {
                values.push((key.to_owned(), f64::from(db) / 10.0));
            }
        }
        let layer_name = layer.name.clone();
        let actions = if let Some(block) = existing {
            if layer.blocks.last() != Some(block) || block.wet != 1.0 || blocks.filter(active).count() != 1 {
                return Err("place one fully wet mastering limiter last on the master".into());
            }
            values
                .into_iter()
                .map(|(parameter, value)| ChainAction::SetBlockParameter {
                    layer: layer_name.clone(),
                    block: block.id.clone(),
                    parameter,
                    value,
                })
                .collect::<Vec<_>>()
        } else {
            let id = (1..).find(|id| effects.block(*id).is_none()).ok_or("no free effect slot")?;
            let mut block = Block::signal(id.to_string(), "master-limiter");
            block.params.extend(values);
            names.push(block.shown_name().to_owned());
            vec![ChainAction::AddBlock {
                layer: layer_name,
                block,
                at: None,
            }]
        };
        for action in actions {
            *effects = effects
                .apply(&EffectsAction { owner, action }, |_| true)
                .map_err(|e| e.to_string())?;
        }
        Ok(names)
    }
}
pub(crate) mod album;
pub mod audition;

impl Engine {
    /// Two independent copies of the same interval, with the snapshot applied
    /// to one. Never recall or trim the project being played. The snapshot is
    /// heard as a compare hears it: the mix as it was, without what was made
    /// since.
    ///
    /// The interval is 12 s from `from`, or what there is before the song's
    /// end and before `until`, the end of a loop. A loop shorter than a second
    /// comes as often as it takes to fill one: a loudness can't be measured of
    /// less than 0.4 s.
    pub fn snapshot_pair(&self, id: mix_snapshot::SnapshotId, from: f64, until: Option<f64>) -> Result<[Vec<f32>; 2], String> {
        let song = self.mixdown.as_it_is();
        let current = song.song();
        let end = render::song_end(current.items_end, &current.marks)
            .min(from + 12.)
            .min(until.unwrap_or(f64::INFINITY));
        let seconds = end - from;
        let times = match until {
            None if seconds < 0.4 => return Err("Move the cursor into the song".into()),
            None => 1,
            Some(_) if seconds < 0.001 => return Err("The loop is past the end of the song. Move it or turn it off.".into()),
            Some(_) => (1. / seconds).ceil() as usize,
        };
        let frames = (seconds * f64::from(song.rate())).round() as u64;
        let play = |song: &SongAsItWas| {
            let mut copy = song.start(&Hears::Master, from, end)?;
            let mut audio = Vec::new();
            copy.render(frames, &mut audio)?;
            if let Some(why) = copy.losses().first() {
                return Err(why.clone());
            }
            Ok(audio.repeat(times))
        };
        let a = play(&song)?;
        let mut before = song.state.clone();
        before.snapshots = before.snapshots.comparing(None);
        let saved = before
            .apply(&mix_snapshot::SnapshotAction::CompareSnapshot { id }.into())
            .map_err(|why| why.to_string())?;
        Ok([a, play(&song.becoming(saved))?])
    }
}

#[cfg(test)]
mod tests {
    use automation::{AutomationAction, Envelope, EnvelopeId, Target};
    use curve::{Point, Shape};
    use item::{Item, ItemAction, ItemId};
    use mixer::MixerAction;
    use project::{Parts, ProjectState};
    use routing::{RoutingAction, Send, SendId, Tap};
    use track::{Track, TrackId};

    use super::{ends, run_up};

    #[test]
    fn playback_end_counts_notes_and_audio_but_not_empty_space_or_text() {
        let track = TrackId(1);
        let mut notes = midi_item::MidiItem::new();
        notes.notes.insert(midi_item::NoteId(1), midi_item::Note::new(0, 960, 60, 100));
        let mut items = vec![
            Item::new(ItemId(1), track, "lyrics", 0.0, 500.0),
            Item::new(ItemId(2), track, "comment", 0.0, 400.0),
            midi_item::MidiItem::new().item(ItemId(3), track, 0.0, 300.0),
        ];
        let end = |items: &[Item]| {
            let state = ProjectState::from_parts([Track::new(track, "Keys")], items.iter().cloned());
            super::playback_end(&state, time::SampleRate::constant(48_000))
        };
        assert_eq!(end(&items), 0.0);
        items.push(notes.item(ItemId(4), track, 1.0, 100.0));
        assert_eq!(end(&items), 1.5);
        items.push(Item::new(ItemId(5), track, "audio", 0.0, 2.0));
        assert_eq!(end(&items), 2.0);
        items.last_mut().unwrap().muted = true;
        assert_eq!(end(&items), 1.5);
    }

    /// A song of four minutes with a click for the headphones ten minutes
    /// long was exported ten minutes long, six of them silent.
    #[test]
    fn a_song_ends_where_its_mix_does_not_where_the_headphones_click_does() {
        const CLICK: TrackId = TrackId(1);
        const GUITAR: TrackId = TrackId(2);
        const COMPARED: TrackId = TrackId(3);
        const INSIDE: TrackId = TrackId(4);
        let on = |id, track, length| Item::new(ItemId(id), track, "audio", 0.0, length);
        let mut parts = Parts::from(ProjectState::from_parts(
            [
                Track::new(CLICK, "Click"),
                Track::new(GUITAR, "Guitar"),
                Track::new(COMPARED, "Before"),
                Track {
                    parent: Some(COMPARED),
                    ..Track::new(INSIDE, "Guitar before")
                },
            ],
            [on(1, CLICK, 601.0), on(2, GUITAR, 240.0), on(3, INSIDE, 500.0)],
        ));
        parts.parent_send_off.push(CLICK);
        parts.sends.push(Send::to_hardware(SendId(1), CLICK));
        let song = ProjectState::from(parts);
        let after = |actions: &[project::ProjectAction]| ends(&song.apply_all(actions).unwrap()).0;
        let mute = |id: TrackId| {
            MixerAction::SetMute {
                id: id.into(),
                muted: true,
            }
            .into()
        };

        assert_eq!(song.end(), 601.0, "all there is");
        assert_eq!(ends(&song), (500.0, vec![(CLICK, 601.0)]), "the click isn't in the mix");
        assert_eq!(
            ends(&song.apply_all(&[mute(COMPARED)]).unwrap()),
            (240.0, vec![(CLICK, 601.0), (COMPARED, 500.0), (INSIDE, 500.0)]),
            "nor what a muted folder holds: a file of one of those is as long as it is"
        );
        // Muted by an envelope for its last minute, it's in the mix all the
        // same, and the file is as long as ever.
        let fades = AutomationAction::AddEnvelope {
            envelope: Envelope {
                points: [(0.0, 0.0), (180.0, 1.0)]
                    .map(|(at, value)| Point {
                        shape: Shape::Square,
                        ..Point::new(at, value)
                    })
                    .into(),
                ..Envelope::new(EnvelopeId(1), Target::Mute(GUITAR))
            },
        }
        .into();
        assert_eq!(after(&[mute(COMPARED), fades]), 240.0, "muted by an envelope at the end");
        let keyed = Send {
            tap: Tap::PreFader,
            ..Send::to_track(SendId(2), CLICK, GUITAR)
        };
        let keyed = RoutingAction::AddSend { send: keyed }.into();
        assert_eq!(after(&[mute(COMPARED), keyed]), 601.0, "what is sent to a track in it is");
        let solo = MixerAction::SetSolo {
            id: CLICK.into(),
            soloed: true,
        }
        .into();
        assert_eq!(after(&[mute(COMPARED), solo]), 240.0, "a solo doesn't change where it ends");
        let muted = ItemAction::SetItemMute {
            id: ItemId(2),
            muted: true,
        }
        .into();
        assert_eq!(after(&[mute(COMPARED), muted]), 601.0, "with nothing in the mix, all there is");
    }

    #[test]
    fn a_song_from_its_start_has_nothing_played_before_it_and_a_passage_four_seconds() {
        assert_eq!(run_up(0.0, 48_000), (0.0, 0));
        assert_eq!(run_up(10.0, 48_000), (6.0, 192_000));
        assert_eq!(run_up(1.5, 48_000), (0.0, 72_000), "no further back than the song's start");
    }
}
