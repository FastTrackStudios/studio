//! Signal's pages on a desktop: the set from its folders, the rig on this
//! machine's sound card (or the Signal device's, as a controller), and the
//! links its mode keeps, polled by the pages' clock.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use architect::Traced;
use carrier::{CarrierRef, PeerId};
use follower::{Follower, SyncStatus};
use launcher_home::keeper::{Keeper, On};
use launcher_model::{Launcher, RowKind, RunningOrder};
use setlist::{EntryId, SetlistAction, SetlistId, SetlistStore as _, SetlistStoreRef};
use setlist_files::FolderStore;
use signal_arrangement_view::SongOnDisk;
use signal_live_view::Live;
use signal_pages::new_rig::NewRig;
use signal_pages::open_rigs::{OpenRigs, TabId};
use signal_pages::song_rig::{profile_in_session, rig_in_session, rig_to_play};
use signal_pages::{Link, Mode, RigCard, RigNow, SetsKept, SignalHost, SongSection, Tick};
use signal_performance::{FootController, Profile, ProfileDocument as _, RigFiles};
use signal_rig_link::{Asked, Dialled, LinkedRig, RigDial, RigServer};

use crate::agents::{Agents, Ask};
use crate::card::MakeRig;
use crate::own_song::{Asked as SongAsked, InKey, SongPlayer};
use crate::pedal::Pedal;
use signal_cues::{AutoPatches, Change, ChangePoint, CueEdit, CueSheet, Gesture, Gestures, Place, STEP_SWITCH, Spot};
use song_base::SongBase;

use open::Tabs;
use working_copy::WorkingCopy;

#[cfg(test)]
mod auto_tests;
mod library;
mod live;
mod open;
mod overrides;
#[cfg(test)]
mod song_tests;
mod working_copy;

/// The cue sheet's file in Signal's home: each song's sections and the
/// patch each plays, stepped through from the pedal.
pub const CUE_SHEET: &str = "cues.json";

/// The port a Signal device serves its rig on unless told another.
pub const RIG_PORT: u16 = 47_712;
/// The port Session's show link listens on unless told another.
pub const SHOW_PORT: u16 = 47_711;
/// The rig's port for web pages (live mode): the rig link's port plus one,
/// on 127.0.0.1 only, a TLS front facing the network (`docs/web.md`).
/// Any free port (0) when the rig link's is any.
pub const fn web_port(rig_port: u16) -> u16 {
    if rig_port == 0 { 0 } else { rig_port.wrapping_add(1) }
}

/// How Signal starts on a desktop.
pub struct Plan {
    pub mode: Mode,
    /// The songs' and the setlists' folders.
    pub songs: PathBuf,
    pub setlists: PathBuf,
    /// Signal's home (the profiles, the setup, the captures, the presets).
    pub home: PathBuf,
    /// The profile Load plays (and the pages show unplugged till then).
    pub profile: String,
    /// The set to open on (else the next one coming, else the first).
    pub setlist: Option<String>,
    /// Makes the rig on Load: the sound card's ([`crate::sound_card_rig`]).
    pub make_rig: MakeRig,
    /// Plays the song on while no show is followed; none: Play needs a show.
    pub song: Option<Box<dyn SongPlayer>>,
    /// The pass Session's show link is dialled with (a Remote device).
    pub session_pass: Option<String>,
    /// Where this machine keeps its rig link's pass (a Remote device serves
    /// behind it; a controller dials with it unless `rig_pass` is given).
    pub rig_pass_file: PathBuf,
    pub rig_pass: Option<String>,
    /// The port a Remote device serves its rig on.
    pub rig_port: u16,
    /// Load the rig straight away, as if Load were pressed.
    pub load: bool,
    /// Open into the rig (one is loading or remembered), not on the chooser.
    pub into_rig: bool,
}

/// The interfaces plugged in, by name. Asked on the window's thread, when a
/// person or an agent looks.
pub type ListInterfaces = Arc<dyn Fn() -> Vec<String>>;

/// What the links are.
#[expect(
    clippy::large_enum_variant,
    reason = "an action is built once and sent; boxing a variant would change every caller"
)]
enum Links {
    None,
    /// A Remote device: following Session (when dialled), serving its rig.
    Device {
        follow: Option<Follow>,
        server: Option<Served>,
    },
    /// A controller of the device at `device`.
    Controller {
        dial: RigDial,
        link: lan_carrier::Link,
        device: String,
        /// The screen made for the rig linked: another page and back finds it
        /// as it was left.
        live: Option<(Arc<LinkedRig>, Rc<Live>)>,
    },
}

struct Follow {
    show: Follower,
    link: lan_carrier::Link,
    /// The link is lost, and the player went to another song since.
    left: bool,
}

/// Following Session's show at `address` (`host[:port]`) with `pass`:
/// its link opened, the follower on it.
fn open_follow(address: &str, pass: &str) -> Result<Follow, String> {
    let pass = lan_carrier::Pass::parse(pass).map_err(|why| format!("the session's pass: {why}"))?;
    let link = lan_carrier::Link::open(&with_port(address, SHOW_PORT), own_peer(), pass)
        .map_err(|why| format!("following Session at {address}: {why}"))?;
    Ok(Follow {
        show: Follower::studio(with_port(address, SHOW_PORT), traced(link.clone())),
        link,
        left: false,
    })
}

/// The rig served on the network: the relay (dropped, it closes) and the
/// server on this machine's own carrier into it.
struct Served {
    _relay: lan_carrier::Relay,
    /// Web pages' way in (live mode); none when its port was taken.
    gateway: Option<web_carrier::Gateway>,
    server: RigServer,
    /// The rig last served, as it's edited.
    copy: std::rc::Weak<WorkingCopy>,
}

/// Where the followed show said it is.
struct Heard {
    entry: EntryId,
    /// The section, and which of that name.
    section: Option<(String, u32)>,
    seconds: f64,
}

struct State {
    /// The rigs open, and those made.
    tabs: Tabs,
    /// Why a controller's rig wasn't taken.
    failed: Option<String>,
    /// A controller's Load, sent and not answered yet.
    asked: bool,
    changed: bool,
    links: Links,
    /// The songs of the set open: each entry's session folder.
    folders: Vec<(EntryId, Option<String>)>,
    following: Option<(EntryId, bool)>,
    /// What the followed show last said (a change plays the section's
    /// patch).
    heard: Option<Heard>,
    /// A show is followed, and says where it is.
    followed: bool,
    /// The set's songs, in order: each entry's title.
    songs: Vec<(EntryId, String)>,
    /// Where the pedal has the set (none till a set is open).
    place: Option<Place>,
    /// It's marked there, its patch not played: what was on was taken out,
    /// or the set was only opened. The next step or tap plays it.
    unplayed: bool,
    /// The section and patch there, in words.
    cue: Option<String>,
    gestures: Gestures,
    sheet: CueSheet,
    /// The songs read for the Arrangement view, by their session file.
    read: Vec<(PathBuf, SongOnDisk)>,
    /// The cue sheet backed up once this run, before its first edit.
    backed_up: bool,
    /// The followed show's patch changes: on or off, the owner's hold.
    auto: AutoPatches,
    /// Each followed song's base (sections, tempo), read once from its
    /// session (none: it doesn't read).
    bases: Vec<(EntryId, BaseRead)>,
    /// The set open (its id), for its follow table and its entries' parts.
    set: Option<SetlistId>,
    /// The followed show's set and song when its set was last asked to be
    /// opened here.
    led: Option<(String, u64)>,
    /// The tempo the synced delays play at, and why.
    tempo: Option<TempoNow>,
    /// The song whose own rig was opened last: once a song, so the player
    /// can go to another tab while it's on.
    brought: Option<String>,
    /// The followed song whose session's rig was brought: once each time it's
    /// come to, however the set was put on it first.
    session_rig: Option<EntryId>,
    /// The tab the player was on when a song's own rig was opened, and that
    /// rig's: a song with none goes back.
    sent: Option<(TabId, TabId)>,
    /// A song brought another rig: the place's patch is played on it.
    to_cue: bool,
}

/// A tempo and where it came from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TempoNow {
    pub bpm: f64,
    pub source: String,
}

/// Signal on a desktop.
pub struct Desktop {
    mode: Mode,
    store: FolderStore,
    /// Changes to the setlists, kept on a thread of their own over the same
    /// folders; and what came of them, until nothing more is to come.
    sets: (Keeper, SetlistStoreRef),
    sets_kept: RefCell<Option<SetsKept>>,
    home: PathBuf,
    profile: RefCell<String>,
    setlist: Option<String>,
    make_rig: MakeRig,
    interfaces: Option<ListInterfaces>,
    song: Option<Box<dyn SongPlayer>>,
    /// The plan loaded a rig at the start: the window opens into it.
    into_rig: bool,
    started: Instant,
    state: RefCell<State>,
    pedal: Arc<Pedal>,
    /// What this Signal can follow: Session's show link at its address,
    /// with its pass (a Remote device started with `--follow-session`).
    can_follow: Option<(String, String)>,
    /// Agents' actions (`signal_live.*`): asked from their threads,
    /// answered on the tick.
    agents: Agents,
    asked: std::sync::mpsc::Receiver<Ask>,
}

/// A peer id for this process on someone else's link: its pid, past the
/// host's own and the low ones tests use.
fn own_peer() -> PeerId {
    PeerId(1_000 + u64::from(std::process::id()))
}

fn traced(carrier: impl carrier::Carrier + Send + Sync + 'static) -> CarrierRef {
    Arc::new(Traced(carrier))
}

/// `address` with `port` when it names none.
fn with_port(address: &str, port: u16) -> String {
    if address.contains(':') {
        address.trim().to_owned()
    } else {
        format!("{}:{port}", address.trim())
    }
}

/// Why a dialled link isn't joined, in a few words; none while it is.
fn trouble(link: &lan_carrier::Link) -> Option<String> {
    match link.state() {
        lan_carrier::LinkState::Up => None,
        lan_carrier::LinkState::Connecting { why, .. } => Some(why.unwrap_or_else(|| "connecting".to_owned())),
        lan_carrier::LinkState::Refused(_) => Some("the pass was turned away".to_owned()),
    }
}

impl Desktop {
    /// Signal as `plan` says: the links its mode keeps opened (no rig: Load
    /// starts one).
    ///
    /// # Errors
    ///
    /// A pass that isn't one, or a link that couldn't be opened.
    pub fn open(plan: Plan) -> Result<Desktop, String> {
        let links = match &plan.mode {
            Mode::Standalone => Links::None,
            Mode::Device { session } => {
                let follow = match session {
                    Some(address) => {
                        let pass = plan
                            .session_pass
                            .clone()
                            .ok_or("following Session needs its pass (--session-pass)")?;
                        Some(open_follow(address, &pass)?)
                    }
                    None => None,
                };
                Links::Device {
                    follow,
                    server: Some(serve(&plan.rig_pass_file, plan.rig_port)?),
                }
            }
            Mode::Controller { device } => {
                let pass = match &plan.rig_pass {
                    Some(pass) => pass.clone(),
                    None => lan_carrier::Pass::load_or_mint(&plan.rig_pass_file)
                        .map_err(|why| format!("the rig link's pass: {why}"))?
                        .reveal(),
                };
                let pass = lan_carrier::Pass::parse(&pass).map_err(|why| format!("the rig link's pass: {why}"))?;
                let link = lan_carrier::Link::open(&with_port(device, plan.rig_port), own_peer(), pass)
                    .map_err(|why| format!("the device at {device}: {why}"))?;
                let dial = RigDial::new(traced(link.clone()), Arc::new(signal_rig_link::builtin_parameters));
                Links::Controller {
                    dial,
                    link,
                    device: device.clone(),
                    live: None,
                }
            }
        };
        let sheet = read_sheet(&plan.home);
        let pedal = match &links {
            Links::Controller { .. } => Pedal::new(None),
            Links::None | Links::Device { .. } => Pedal::new(Some(sheet.pedal.as_str()).filter(|port| !port.is_empty())),
        };
        let can_follow = match (&plan.mode, &plan.session_pass) {
            (Mode::Device { session: Some(address) }, Some(pass)) => Some((address.clone(), pass.clone())),
            _ => None,
        };
        let (agents, asked) = Agents::new();
        let mut tabs = Tabs::new(&plan.home);
        let mut load = plan.load;
        if !matches!(plan.mode, Mode::Controller { .. }) {
            let left_empty = tabs.reopen(plan.load);
            if left_empty && (plan.load || plan.into_rig) && remembered_rig(&plan.home).as_deref() == Some(plan.profile.as_str()) {
                // Every tab was closed at the last quit: Home.
                load = false;
            } else {
                let id = tabs.library(&plan.profile, false);
                tabs.show(id);
            }
        }
        let folders = setlist_files::Folders {
            songs: plan.songs,
            setlists: plan.setlists,
        };
        let sets = (
            Keeper::start(Arc::new(launcher_home::files::Disk), Some(folders.setlists.clone())),
            Arc::new(FolderStore::new(folders.clone())) as SetlistStoreRef,
        );
        let desktop = Desktop {
            can_follow,
            mode: plan.mode,
            store: FolderStore::new(folders),
            sets,
            sets_kept: RefCell::default(),
            home: plan.home,
            profile: RefCell::new(plan.profile),
            into_rig: plan.load || plan.into_rig,
            setlist: plan.setlist,
            make_rig: plan.make_rig,
            interfaces: None,
            song: plan.song,
            started: Instant::now(),
            state: RefCell::new(State {
                tabs,
                failed: None,
                asked: false,
                changed: false,
                links,
                folders: Vec::new(),
                following: None,
                heard: None,
                followed: false,
                songs: Vec::new(),
                place: None,
                unplayed: false,
                cue: None,
                gestures: Gestures::default(),
                sheet,
                read: Vec::new(),
                backed_up: false,
                auto: AutoPatches::default(),
                bases: Vec::new(),
                set: None,
                led: None,
                tempo: None,
                brought: None,
                session_rig: None,
                sent: None,
                to_cue: false,
            }),
            pedal: Arc::new(pedal),
            agents,
            asked,
        };
        // The songs and setlists read, to be changed.
        desktop.keep_sets(Vec::new(), None);
        if load {
            desktop.load(true);
        }
        Ok(desktop)
    }

    /// The interface is chosen here, of those `list` lists.
    #[must_use]
    pub fn choosing_of(self, list: ListInterfaces) -> Desktop {
        Desktop {
            interfaces: Some(list),
            ..self
        }
    }

    /// The pedal's edges since the last tick, done: the step switch moves
    /// through the set (tap on, hold back), the others go to the rig's
    /// pages as presses.
    /// Where web pages reach the rig (live mode): a Remote device's
    /// gateway, on 127.0.0.1.
    #[must_use]
    pub fn web_gateway(&self) -> Option<std::net::SocketAddr> {
        match &self.state.borrow().links {
            Links::Device { server: Some(served), .. } => served.gateway.as_ref().map(web_carrier::Gateway::addr),
            Links::Device { server: None, .. } | Links::None | Links::Controller { .. } => None,
        }
    }

    fn foot(&self, state: &mut State) {
        let since = |at: Instant| u64::try_from(at.saturating_duration_since(self.started).as_millis()).unwrap_or(u64::MAX);
        let now = Instant::now();
        let mut done: Vec<(Gesture, Instant)> = Vec::new();
        for (at, edge) in self.pedal.take_edges() {
            // A hold due before this edge is done before it.
            done.extend(state.gestures.due(since(at)).into_iter().map(|gesture| (gesture, at)));
            done.extend(state.gestures.feed(edge, since(at)).map(|gesture| (gesture, at)));
        }
        done.extend(state.gestures.due(since(now)).into_iter().map(|gesture| (gesture, now)));
        if !done.is_empty()
            && let Links::Device { server: Some(served), .. } = &mut state.links
        {
            // A phone left on its tuner doesn't keep the player silent.
            served.server.heard_again();
        }
        for (gesture, at) in done {
            tracing::info!(?gesture, "signal: the pedal");
            match gesture {
                Gesture::Tap(STEP_SWITCH) if state.place.is_some() => self.step_section(state, true),
                Gesture::Hold(STEP_SWITCH) if state.place.is_some() => self.step_section(state, false),
                Gesture::Tap(switch) => self.pedal.press(switch, false, at),
                Gesture::Hold(switch) => {
                    let hold = self.profile_on(state).has_hold(switch);
                    self.pedal.press(switch, hold, at);
                }
            }
        }
    }

    /// One section on or back.
    fn step_section(&self, state: &mut State, forward: bool) {
        let sections: Vec<usize> = state.songs.iter().map(|(_, title)| state.sheet.cues(title).len()).collect();
        let on = state.place.unwrap_or_default();
        let at = if forward && state.unplayed {
            on
        } else {
            signal_cues::step(&sections, on, forward)
        };
        state.place = Some(at);
        self.leave_stopped();
        self.cue(state);
    }

    /// The tempo the rig's synced delays play at, and why: the followed
    /// show's (its song's tempo map where it is, at the show's rate), else
    /// the song's own map at the section the set is on; each synced delay
    /// of the patch playing given its note value's time when the tempo or
    /// the patch changes.
    fn keep_tempo(&self, state: &mut State, followed: Option<EntryId>, seconds: Option<f64>, rate: f64) {
        let tempo = match (followed, seconds) {
            (Some(entry), Some(seconds)) => Self::base(state, entry).map(|base| {
                let title = state
                    .songs
                    .iter()
                    .find(|(each, _)| *each == entry)
                    .map_or_else(String::new, |(_, title)| title.clone());
                let bpm = followed_bpm(&base, seconds, rate);
                TempoNow {
                    bpm,
                    source: format!("followed show: {title} at {seconds:.1} s, its song document's tempo map × the show's rate {rate:.3}"),
                }
            }),
            _ => state.place.and_then(|at| {
                let (entry, title) = state.songs.get(at.song).cloned()?;
                let base = Self::base(state, entry)?;
                let cue = state.sheet.cues(&title).get(at.cue).map(|cue| cue.section.clone());
                let spans = spans_of(&base);
                let span = cue.as_deref().and_then(|name| {
                    spans
                        .iter()
                        .find(|span| signal_cues::section_key(&span.name, span.nth).eq_ignore_ascii_case(name.trim()))
                });
                let at_seconds = span.map_or(base.start.max(0.0), |span| {
                    base.tempo
                        .seconds_at_bar(tempo_map::BarPosition {
                            bar: span.bar,
                            beat: 1,
                            fraction: 0.0,
                        })
                        .0
                });
                Some(TempoNow {
                    bpm: base.tempo.tempo_at(time::Seconds(at_seconds)),
                    source: format!(
                        "song document: {title}, its tempo map at {}",
                        cue.unwrap_or_else(|| "its start".to_owned())
                    ),
                })
            }),
        };
        state.tempo = tempo;
        let song = Self::song_on(state);
        let overrides = song.as_ref().and_then(|title| state.sheet.overrides.get(title)).cloned();
        let tempo = &state.tempo;
        for open in state.tabs.heard_mut() {
            // A tapped tempo is this song's: it stands until another is on.
            if open.tempo_song != song {
                open.tempo_song.clone_from(&song);
                if let Some((_, live)) = open.live.as_ref().filter(|(_, live)| live.is_tapped()) {
                    live.forget_tap();
                    open.tempo_applied = None;
                    open.on_a_tempo = true;
                }
            }
            let tapped = open.live.as_ref().and_then(|(_, live)| live.tapped_bpm());
            let Some((bpm, source)) = tapped
                .map(|bpm| (bpm, "tapped"))
                .or_else(|| tempo.as_ref().map(|tempo| (tempo.bpm, tempo.source.as_str())))
                // A song with none after one that had: the rig's own again,
                // not the last song's.
                .or_else(|| {
                    let own = open.on_a_tempo.then(|| open.copy.with(|profile| profile.tempo_bpm))?;
                    (own > 0.0).then_some((own, "the rig's own"))
                })
            else {
                continue;
            };
            let Some(playing) = &open.playing else { continue };
            let id = playing.rig.playing();
            let key = (id.clone(), (bpm * 10.0).round() as i64);
            if open.tempo_applied.as_ref() == Some(&key) {
                continue;
            }
            let Some(times) = open.copy.with(|profile| {
                let mut patches = profile
                    .stacks
                    .iter()
                    .flat_map(|stack| stack.patches.iter().map(move |patch| (stack, patch)));
                let (_, patch) = patches.find(|(stack, patch)| signal_performance::patch_id(&stack.id.0, &patch.id.0) == id)?;
                // The notes the song has its own of are the song's.
                let mut chain = patch.chain.clone();
                if let Some(overrides) = overrides.as_ref().filter(|_| open.laid.is_for(song.as_deref())) {
                    overrides.apply(&id, &mut chain);
                }
                Some(signal_cues::synced_times(&chain, bpm))
            }) else {
                continue;
            };
            playing.rig.follow_tempo(bpm);
            for each in &times {
                playing.rig.set(&id, &each.block, each.parameter, each.ms);
            }
            if !times.is_empty() {
                tracing::debug!(patch = %id, bpm, source, delays = times.len(), "signal: synced delays at the song's tempo");
            }
            open.tempo_applied = Some(key);
            open.on_a_tempo = true;
        }
    }

    /// Song `entry`'s base, read from its session: again once that's saved.
    fn base(state: &mut State, entry: EntryId) -> Option<SongBase> {
        let known = state.bases.iter().position(|(each, _)| *each == entry);
        if let Some((_, read)) = known.and_then(|at| state.bases.get(at))
            && read.looked.elapsed() < LOOKS_AT_SESSION
        {
            return read.base.clone();
        }
        let file = state
            .folders
            .iter()
            .find(|(each, _)| *each == entry)
            .and_then(|(_, folder)| session_file(Path::new(folder.as_deref()?)));
        let written = file.as_ref().and_then(|file| file.metadata().ok()?.modified().ok());
        if let Some((_, read)) = known.and_then(|at| state.bases.get_mut(at)) {
            read.looked = Instant::now();
            if read.written == written {
                return read.base.clone();
            }
        }
        let base = file
            .and_then(|file| {
                std::fs::read_to_string(&file)
                    .inspect_err(|why| tracing::warn!(file = %file.display(), %why, "signal: the song's session doesn't read"))
                    .ok()
            })
            .and_then(|text| {
                session_text::from_text(&text)
                    .inspect_err(|why| tracing::warn!(%why, "signal: the song's session doesn't parse"))
                    .ok()
            })
            .map(|project| song_base_project::base_of(&project));
        match known.and_then(|at| state.bases.get_mut(at)) {
            Some((_, read)) => {
                read.written = written;
                // One being saved, or gone for a moment: as it was.
                if base.is_some() {
                    read.base = base;
                }
                read.base.clone()
            }
            None => {
                let looked = Instant::now();
                state.bases.push((
                    entry,
                    BaseRead {
                        base: base.clone(),
                        written,
                        looked,
                    },
                ));
                base
            }
        }
    }

    /// Where the show is, `seconds` into song `entry`: where the song's
    /// session reads, its own sections place it; else the `section` it says.
    fn spot(state: &mut State, entry: EntryId, seconds: f64, section: Option<(String, u32)>) -> Option<Spot> {
        match Self::base(state, entry) {
            Some(base) if !base.sections.is_empty() => Some(spot_at(&base, seconds)),
            _ => section.map(|(section, nth)| Spot { section, nth, bar: 0 }),
        }
    }

    /// The followed show went on to song `entry`: the set's place goes with
    /// it, though no cue may play there yet (or ever: a song with none), so
    /// its own values, its rig and the pedal's next step are that song's.
    fn come_to(&self, state: &mut State, entry: EntryId) {
        let Some(song) = state.songs.iter().position(|(each, _)| *each == entry) else {
            return;
        };
        if state.place.is_none_or(|at| at.song != song) {
            state.place = Some(Place { song, cue: 0 });
            state.unplayed = !state.sheet.cues(&state.songs[song].1).is_empty();
            self.mark(state);
        }
    }

    /// The followed show at `seconds` into song `entry` (`section`: the
    /// section it says, for a song whose session doesn't read): the set's
    /// place moved to the section's cue, and the change point there
    /// played when [`AutoPatches`] says to.
    #[allow(clippy::too_many_arguments)]
    fn follow_auto(
        &self,
        state: &mut State,
        entry: EntryId,
        seconds: f64,
        playing: bool,
        section: Option<(String, u32)>,
        now_ms: f64,
        come: bool,
    ) {
        if let Some(rig) = Self::live_rig(state) {
            state.auto.rig_plays(&rig.playing());
        }
        let Some(song) = state.songs.iter().position(|(each, _)| *each == entry) else {
            return;
        };
        let title = state.songs[song].1.clone();
        let cues = state.sheet.cues(&title).to_vec();
        let fresh = state.auto.is_fresh();
        // A song come with no section said is at its first cue, as it is on
        // a rig that came with it a moment later. After that, none
        // said is between two sections: the patch on stays.
        let first = || {
            cues.first().filter(|_| come || fresh).map(|first| Spot {
                section: first.section.clone(),
                nth: 1,
                bar: 0,
            })
        };
        let Some(spot) = Self::spot(state, entry, seconds, section).or_else(first) else {
            return;
        };
        let Some(point) = signal_cues::change_point(&cues, &spot) else {
            return;
        };
        let profile = self.profile_on(state);
        let Some(action) = signal_cues::play(&profile, &point.patch) else {
            tracing::warn!(song = %title, patch = %point.patch, "signal: the cue's patch isn't in the profile");
            return;
        };
        let signal_performance::PerformAction::PlayPatch { stack, patch } = &action else {
            return;
        };
        let id = signal_performance::patch_id(&stack.0, &patch.0);
        let at = ChangePoint {
            patch: id,
            ..point.clone()
        };
        let change = state.auto.at(entry.0, &at, seconds, playing, now_ms);
        // The place goes with the show from one change to the next: between
        // them it's where the pedal put it, or a step is undone at once and
        // the next one goes to the same section again.
        let place = Place { song, cue: point.cue };
        if change != Change::Nothing && state.place != Some(place) {
            state.place = Some(place);
            state.unplayed = false;
            self.mark(state);
        }
        match change {
            Change::Fire(_) => {
                state.unplayed = false;
                tracing::info!(song = %title, section = %spot.section, nth = spot.nth, bar = spot.bar, patch = %point.patch, "signal: a patch change");
                self.pedal.program(action);
            }
            Change::Held => {
                tracing::info!(song = %title, section = %spot.section, held = ?state.auto.held(), "signal: a patch change held by hand")
            }
            Change::Off => tracing::info!(song = %title, section = %spot.section, "signal: auto patches off: no change"),
            Change::Nothing => {}
        }
    }

    /// The place's song shown as the one on, its cue in words (nothing
    /// played).
    fn mark(&self, state: &mut State) {
        let Some(at) = state.place else { return };
        let Some((entry, title)) = state.songs.get(at.song).cloned() else {
            return;
        };
        state.following = Some((entry, true));
        let cues = state.sheet.cues(&title);
        state.cue = cues.get(at.cue).map(|cue| cue_words(cue, at.cue, cues.len()));
    }

    /// A show is followed, and says where it is.
    fn beside_a_show(state: &State) -> bool {
        state.followed && matches!(state.links, Links::Device { follow: Some(_), .. })
    }

    /// The place's patch played as the set comes to it, by nobody's hand: a
    /// show joined in the middle of a song still changes to its own.
    fn cue_the_sets(&self, state: &mut State) {
        if let Some(id) = self.cue(state) {
            state.auto.played(&id);
        }
    }

    /// The place's patch played (handed to the rig's pages), its song
    /// shown as the one on: that patch's rig id.
    fn cue(&self, state: &mut State) -> Option<String> {
        let at = state.place?;
        state.unplayed = false;
        // One whose interface is away comes back on the place's patch.
        if let Some(open) = state.tabs.active_mut() {
            open.was_on = None;
        }
        let (entry, title) = state.songs.get(at.song).cloned()?;
        state.following = Some((entry, true));
        let cues = state.sheet.cues(&title);
        let Some(cue) = cues.get(at.cue) else {
            state.cue = None;
            return None;
        };
        let profile = self.profile_on(state);
        let action = signal_cues::play(&profile, &cue.patch);
        let id = match &action {
            Some(signal_performance::PerformAction::PlayPatch { stack, patch }) => Some(signal_performance::patch_id(&stack.0, &patch.0)),
            _ => None,
        };
        match action {
            Some(action) => {
                tracing::info!(song = %title, section = %cue.section, patch = %cue.patch, "signal: cue");
                self.pedal.act(action);
            }
            None => tracing::warn!(song = %title, patch = %cue.patch, "signal: the cue's patch isn't in the profile"),
        }
        state.cue = Some(cue_words(cue, at.cue, cues.len()));
        id
    }

    fn now_ms(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1e3
    }

    /// The profile Load plays, read from the library without writing to
    /// it (the starter when there's none).
    fn library_profile(&self) -> Profile {
        let name = self.profile.borrow().clone();
        let path = signal_performance_store::profile_path_in(&self.home, &name);
        signal_performance_store::load_profile(&path).unwrap_or_else(|_| signal_performance_store::starter_named(&self.home, &name))
    }

    fn files(&self, profile: &Profile) -> Arc<dyn RigFiles> {
        Arc::new(signal_performance_store::Files::under(
            self.home.clone(),
            signal_performance_store::profile_path_in(&self.home, &profile.name),
        ))
    }

    /// The profile the player is on: the open tab's as it's edited, else
    /// the one Load plays.
    fn profile_on(&self, state: &State) -> Profile {
        // A controller's is the device's.
        if let Links::Controller { dial, .. } = &state.links
            && let Some((_, value)) = dial.linked()
            && let Ok(profile) = serde_json::from_value::<Profile>(value)
        {
            return profile;
        }
        state.tabs.active().map_or_else(|| self.library_profile(), |open| open.copy.now())
    }

    /// The player to tab `id`, its rig loaded: heard once it is.
    fn play_tab(&self, state: &mut State, id: TabId) {
        state.failed = None;
        state.tabs.show(id);
        state.tabs.want(id);
        self.tabs_changed(state);
    }

    /// The rig a song or a controller brings, played.
    fn play_brought(&self, state: &mut State, profile: Profile) {
        let id = state.tabs.song(profile);
        // Open and made already: only gone to.
        if state.tabs.get(id).is_some_and(|open| open.playing.is_some()) {
            state.failed = None;
            state.tabs.show(id);
            self.tabs_changed(state);
        } else {
            self.play_tab(state, id);
        }
    }

    /// Another tab is on, or its rig is another: what should sound does,
    /// the pages and the device's controllers told.
    fn tabs_changed(&self, state: &mut State) {
        state.tabs.load_next(&self.make_rig);
        state.tabs.hear();
        // What Load plays, and the next start opens: a rig of the library's.
        if let Some(open) = state.tabs.active().filter(|open| open.copy.is_librarys()) {
            *self.profile.borrow_mut() = open.name();
            if open.playing.is_some() {
                if remembered_rig(&self.home).as_deref() != Some(open.name().as_str()) {
                    library::opened(&self.home, &open.name());
                }
                remember_rig(&self.home, &open.name());
            }
        }
        if let Some(playing) = state.tabs.playing() {
            state.auto.rig_made(&playing.rig.playing());
        }
        state.changed = true;
        tell_controllers(state);
    }

    /// The rigs being made taken in as they come, the next one's making
    /// started, and what was edited written.
    fn tend_tabs(&self, state: &mut State) {
        let on = state.tabs.rigs().active();
        let made = state.tabs.take_made();
        let closed = state.tabs.drop_closed();
        state.tabs.notice_patches();
        let saved = state.tabs.take_saved();
        if saved || closed || (made.is_some() && made == on) {
            self.tabs_changed(state);
        } else {
            if state.tabs.load_next(&self.make_rig) {
                state.changed = true;
            }
            state.tabs.hear();
        }
        state.tabs.settle();
    }

    /// The tab Load loads: the one the player is on, else the rig Load
    /// plays, opened.
    fn tab_to_load(&self, state: &mut State) -> TabId {
        let on = state.tabs.rigs().active();
        on.unwrap_or_else(|| state.tabs.library(&self.profile.borrow(), false))
    }

    fn stop(&self, state: &mut State) {
        if let Some(id) = state.tabs.rigs().active() {
            state.tabs.unload(id);
        }
        self.tabs_changed(state);
    }

    /// The profile in the session of the set's song `entry`, if it has one.
    fn song_profile(&self, state: &State, entry: EntryId) -> Option<Profile> {
        let (_, folder) = state.folders.iter().find(|(each, _)| *each == entry)?;
        profile_in_session(&std::fs::read_to_string(session_file(Path::new(folder.as_deref()?))?).ok()?)
    }
}

/// The name of the patch whose rig id is `id` in `profile` (the id where
/// it has none).
fn patch_name(profile: Option<&Profile>, id: &str) -> String {
    profile
        .and_then(|profile| {
            profile.stacks.iter().find_map(|stack| {
                stack
                    .patches
                    .iter()
                    .find(|patch| signal_performance::patch_id(&stack.id.0, &patch.id.0) == id)
                    .map(|patch| patch.name.clone())
            })
        })
        .unwrap_or_else(|| id.to_owned())
}

/// Whether `show` plays another set than `open`.
pub(crate) fn in_another_set(show: &follower::Followed, open: Option<&SetlistId>) -> bool {
    show.setlist
        .as_deref()
        .is_some_and(|theirs| open.map(|open| open.0.as_str()) != Some(theirs))
}

/// The set of `show` to open here: once for each song it goes to, so another
/// can be looked at meanwhile (`led`, the last asked for).
pub(crate) fn set_to_open(show: &follower::Followed, led: &mut Option<(String, u64)>) -> Option<SetlistId> {
    let now = (show.setlist.clone()?, show.entry?);
    if led.as_ref() == Some(&now) {
        return None;
    }
    let set = SetlistId(now.0.clone());
    *led = Some(now);
    Some(set)
}

/// The tempo of a followed show `seconds` into a song whose base is
/// `base`, played at `rate`: the song's tempo map there, times the rate.
fn followed_bpm(base: &SongBase, seconds: f64, rate: f64) -> f64 {
    base.tempo.tempo_at(time::Seconds(seconds.max(0.0))) * if rate > 0.0 { rate } else { 1.0 }
}

/// `base`'s sections as the cue sheet reads them: each one's name, which of
/// that name, its first bar and how many bars.
fn spans_of(base: &SongBase) -> Vec<signal_cues::SectionSpan> {
    let bar_of = |seconds: f64| base.tempo.bar_at(time::Seconds(seconds)).bar;
    base.sections
        .iter()
        .enumerate()
        .map(|(at, section)| {
            let name = section.name.trim();
            let nth = base.sections[..=at]
                .iter()
                .filter(|each| each.name.trim().eq_ignore_ascii_case(name))
                .count();
            let bar = bar_of(section.start);
            signal_cues::SectionSpan {
                name: name.to_owned(),
                nth: u32::try_from(nth).unwrap_or(1),
                bar,
                bars: u32::try_from(bar_of(section.end) - bar).unwrap_or(0),
            }
        })
        .collect()
}

/// Where `seconds` is in `base` (one section at least): the section
/// playing (before the first, the first; past the last, the last), which of
/// its name it is, and the bar inside it.
fn spot_at(base: &SongBase, seconds: f64) -> Spot {
    let sections = &base.sections;
    let at = base
        .section_at(seconds)
        .or_else(|| sections.iter().rposition(|section| section.start <= seconds))
        .unwrap_or(0);
    let name = sections[at].name.trim();
    let nth = sections[..=at]
        .iter()
        .filter(|section| section.name.trim().eq_ignore_ascii_case(name))
        .count();
    let bar_of = |seconds: f64| base.tempo.bar_at(time::Seconds(seconds)).bar;
    let bar = (bar_of(seconds.max(sections[at].start)) - bar_of(sections[at].start)).max(0);
    Spot {
        section: name.to_owned(),
        nth: u32::try_from(nth).unwrap_or(1),
        bar: u32::try_from(bar).unwrap_or(0),
    }
}

/// Cue `cue` (`at` of `of`) in words: its section, its patch, where.
fn cue_words(cue: &signal_cues::Cue, at: usize, of: usize) -> String {
    format!("{} · {} ({}/{})", cue.section, cue.patch, at + 1, of)
}

/// The rig link served on `port` behind the pass kept at `pass_file`
/// (minted there the first time): this machine's carrier into it as the
/// rig.
fn serve(pass_file: &Path, port: u16) -> Result<Served, String> {
    let pass =
        lan_carrier::Pass::load_or_mint(pass_file).map_err(|why| format!("the rig link's pass in {}: {why}", pass_file.display()))?;
    let relay = lan_carrier::Relay::start(std::net::SocketAddr::from(([0, 0, 0, 0], port)), pass.clone())
        .map_err(|why| format!("the rig link on port {port}: {why}"))?;
    let own = lan_carrier::Link::open_joined(
        &format!("127.0.0.1:{}", relay.addr().port()),
        signal_rig_link::RIG,
        pass.clone(),
        std::time::Duration::from_secs(5),
    )
    .map_err(|why| format!("the rig link: {why}"))?;
    tracing::info!(port = relay.addr().port(), pass_file = %pass_file.display(), "signal: controllers reach the rig");
    Ok(Served {
        gateway: gateway(relay.addr().port(), web_port(port)),
        _relay: relay,
        server: RigServer::new(traced(own)),
        copy: std::rc::Weak::new(),
    })
}

/// Web pages into the rig's relay on `relay_port` (live mode), through a
/// gateway on 127.0.0.1:`port`: each page joins with the pass it brings,
/// which the relay checks. None, said, when the port is taken: the rig
/// still serves its other controllers.
fn gateway(relay_port: u16, port: u16) -> Option<web_carrier::Gateway> {
    let relay = std::net::SocketAddr::from(([127, 0, 0, 1], relay_port));
    let join: web_carrier::Join = Arc::new(move |peer: PeerId, typed: &str| -> Result<CarrierRef, String> {
        let pass = lan_carrier::Pass::parse(typed).map_err(|why| format!("the rig's pass: {why}"))?;
        let carrier = lan_carrier::join(relay, peer, &pass).map_err(|why| why.to_string())?;
        Ok(traced(carrier))
    });
    match web_carrier::Gateway::start(std::net::SocketAddr::from(([127, 0, 0, 1], port)), join) {
        Ok(gateway) => {
            tracing::info!(port, "signal: web pages reach the rig");
            Some(gateway)
        }
        Err(why) => {
            tracing::warn!(port, %why, "signal: no gateway for web pages");
            None
        }
    }
}

/// Where place `at` is in `songs`, the set's edited while song `on` was on:
/// that song wherever it is now, else what took its place, at its start.
pub(crate) fn still_at(at: Place, on: Option<EntryId>, songs: &[(EntryId, String)]) -> Place {
    match songs.iter().position(|(entry, _)| Some(*entry) == on) {
        Some(song) => Place { song, ..at },
        None => Place {
            song: at.song.min(songs.len().saturating_sub(1)),
            cue: 0,
        },
    }
}

/// `profile` playing the patch the rig calls `heard`.
fn on_heard(mut profile: Profile, heard: &str) -> Profile {
    let found = profile.stacks.iter().find_map(|stack| {
        let patch = stack
            .patches
            .iter()
            .find(|patch| signal_performance::patch_id(&stack.id.0, &patch.id.0) == heard)?;
        Some(signal_performance::Playing {
            stack: stack.id.clone(),
            patch: patch.id.clone(),
        })
    });
    if let Some(playing) = found {
        profile.playing = playing;
    }
    profile
}

/// What controllers changed of the rig kept in its working copy, as an edit
/// made on this screen is.
fn keep_edits(copy: &WorkingCopy, edits: Vec<signal_rig_link::Command>) {
    let mut profile = copy.now();
    for edit in edits {
        let (id, was, now) = match edit {
            signal_rig_link::Command::Keep { id, was, now } => (id, was, now),
            signal_rig_link::Command::KeepProfile { was, now } => {
                profile = signal_rig_link::merged_profile(&profile, &was, &now);
                continue;
            }
            _ => continue,
        };
        for stack in &mut profile.stacks {
            let of = &stack.id.0;
            let its = stack
                .patches
                .iter_mut()
                .find(|patch| signal_performance::patch_id(of, &patch.id.0) == id);
            if let Some(patch) = its {
                patch.chain = signal_rig_link::merged(&patch.chain, &was, &now);
            }
        }
    }
    if let Err(why) = signal_performance::ProfileDocument::edit(copy, &profile) {
        tracing::warn!(%why, "signal: a controller's edit wasn't kept");
    }
}

/// What the device serves, told to its controllers.
fn tell_controllers(state: &mut State) {
    let Links::Device { server: Some(served), .. } = &mut state.links else {
        return;
    };
    let rig = state.tabs.active().and_then(|open| {
        Some((
            open.playing.as_ref()?.rig.clone(),
            serde_json::to_value(on_heard(open.copy.now(), &open.playing.as_ref()?.rig.playing())).unwrap_or_default(),
        ))
    });
    let failed = state.tabs.active().and_then(|open| open.failed.clone()).or(state.failed.clone());
    // Two songs' rigs may share a name, and their patches theirs.
    let copy = state.tabs.active().map(|open| Rc::downgrade(&open.copy)).unwrap_or_default();
    if !copy.ptr_eq(&served.copy) {
        served.server.another();
        served.copy = copy;
    }
    served.server.serve(rig, failed);
}

/// A song folder's session: `<folder>/<its name>.session`, else the first
/// `.session` in it.
fn session_file(folder: &Path) -> Option<PathBuf> {
    launcher_home::session_file(&launcher_home::files::Disk, folder).filter(|file| file.is_file())
}

/// The last rig chosen, kept in Signal's home: what a plain start loads.
pub const LAST_RIG: &str = "last-rig.json";
/// The rig screen's layout choices in Signal's home (`ViewPrefs`).
pub const VIEW_PREFS: &str = "view.json";
/// The player's own keys in Signal's home (a key-bindings profile: its
/// bindings replace those of the commands they bind).
pub const OWN_KEYS: &str = "keys.json";

/// `name` remembered as the last rig chosen (Signal's own file).
/// The rig played last ([`LAST_RIG`]).
fn remembered_rig(home: &Path) -> Option<String> {
    let value: serde_json::Value = serde_json::from_slice(&std::fs::read(home.join(LAST_RIG)).ok()?).ok()?;
    Some(value.get("profile")?.as_str()?.to_owned())
}

fn remember_rig(home: &Path, name: &str) {
    let path = home.join(LAST_RIG);
    let text = serde_json::json!({ "profile": name }).to_string();
    if std::fs::read_to_string(&path).ok().as_deref() == Some(text.as_str()) {
        return;
    }
    if let Err(why) = std::fs::create_dir_all(home).and_then(|()| std::fs::write(&path, text)) {
        tracing::warn!(path = %path.display(), %why, "signal: the last rig wasn't remembered");
    }
}

/// The cue sheet in Signal's home `home` (an empty one when there's none
/// or it doesn't read: the pedal still steps song to song).
pub(crate) fn read_sheet(home: &Path) -> CueSheet {
    sheet_to_edit(home).unwrap_or_else(|why| {
        tracing::warn!(%why, "signal: the cue sheet doesn't read");
        CueSheet::default()
    })
}

/// Whether the player goes on by themselves, the show's link `lost`: they
/// had `left` it, or are `on` another of the set's songs than the one it
/// last played (`shows`).
fn leaves(left: bool, lost: bool, on: Option<u64>, shows: Option<u64>) -> bool {
    lost && (left || (on.is_some() && shows.is_some() && on != shows))
}

/// How long a song's session is taken for the one last read before it's
/// looked at again (it's edited while the set is on).
const LOOKS_AT_SESSION: Duration = Duration::from_secs(2);

/// A song's base as last read from its session.
struct BaseRead {
    /// None: no session, or none that ever read.
    base: Option<SongBase>,
    /// When the file read was written.
    written: Option<std::time::SystemTime>,
    /// When it was last looked at.
    looked: Instant,
}

/// The cue sheet in `home` to be changed and saved again: one that is there
/// and doesn't read is refused, not taken for an empty one, which would be
/// saved over every song's cues.
fn sheet_to_edit(home: &Path) -> Result<CueSheet, String> {
    let path = home.join(CUE_SHEET);
    let unread = |why: String| format!("the cue sheet {} doesn't read, so it isn't changed: {why}", path.display());
    match std::fs::read_to_string(&path) {
        Ok(text) => CueSheet::parse(&text).map_err(|why| unread(why.to_string())),
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(CueSheet::default()),
        Err(why) => Err(unread(why.to_string())),
    }
}

/// How many backups of the cue sheet are kept.
const SHEET_BACKUPS: usize = 10;

/// The seconds between two backups: a knob dragged saves the sheet over and
/// over, and would leave ten backups of the same drag.
const SHEET_BACKUP_EVERY: u64 = 300;

/// `sheet` saved as the cue sheet in Signal's home `home`: the one it
/// replaces kept as `cues.json.bak-<unix-secs>` (the last
/// [`SHEET_BACKUPS`] of them), written through a temporary file so a crash
/// never leaves half a sheet.
fn save_sheet(home: &Path, sheet: &CueSheet) -> Result<(), String> {
    save_sheet_backed_up(home, sheet, 0)
}

/// [`save_sheet`] of a knob on the move: a backup only when the last is
/// [`SHEET_BACKUP_EVERY`] old.
fn save_sheet_turning(home: &Path, sheet: &CueSheet) -> Result<(), String> {
    save_sheet_backed_up(home, sheet, SHEET_BACKUP_EVERY)
}

/// The one way the sheet is written; the one it replaces is backed up when
/// the last backup is `apart` seconds old.
fn save_sheet_backed_up(home: &Path, sheet: &CueSheet, apart: u64) -> Result<(), String> {
    let path = home.join(CUE_SHEET);
    std::fs::create_dir_all(home).map_err(|why| format!("Signal's home: {why}"))?;
    if path.exists() {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let last = backups(home).last().map_or(0, |(at, _)| *at);
        // A clock put back makes one too.
        if secs.abs_diff(last) >= apart {
            std::fs::copy(&path, home.join(format!("{CUE_SHEET}.bak-{secs}"))).map_err(|why| format!("the cue sheet's backup: {why}"))?;
            prune_backups(home);
        }
    }
    let text = serde_json::to_string_pretty(sheet).map_err(|why| why.to_string())?;
    let temporary = home.join(format!("{CUE_SHEET}.tmp"));
    std::fs::write(&temporary, text).map_err(|why| format!("the cue sheet: {why}"))?;
    std::fs::rename(&temporary, &path).map_err(|why| format!("the cue sheet: {why}"))?;
    tracing::info!(path = %path.display(), "signal: the cue sheet saved");
    Ok(())
}

/// The cue sheet's backups in `home`, oldest first, each with its time.
fn backups(home: &Path) -> Vec<(u64, PathBuf)> {
    let prefix = format!("{CUE_SHEET}.bak-");
    let Ok(entries) = std::fs::read_dir(home) else {
        return Vec::new();
    };
    let mut backups: Vec<(u64, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let secs = name.strip_prefix(&prefix)?.parse::<u64>().ok()?;
            Some((secs, entry.path()))
        })
        .collect();
    backups.sort();
    backups
}

/// The cue sheet's backups in `home` past the last [`SHEET_BACKUPS`],
/// oldest first, removed.
fn prune_backups(home: &Path) {
    let backups = backups(home);
    let extra = backups.len().saturating_sub(SHEET_BACKUPS);
    for (_, path) in backups.into_iter().take(extra) {
        if let Err(why) = std::fs::remove_file(&path) {
            tracing::warn!(path = %path.display(), %why, "signal: an old cue sheet backup stays");
        }
    }
}

/// The song played here, while no show is followed.
impl Desktop {
    /// `ask` of the song played here; false: there's none to ask.
    fn play_here(&self, ask: signal_pages::Transport) -> bool {
        let Some(song) = &self.song else { return false };
        match ask {
            signal_pages::Transport::Play { from } => match self.song_to_play(from) {
                Some(asked) => song.play(asked),
                None => return false,
            },
            signal_pages::Transport::Stop => song.stop(),
            signal_pages::Transport::Seek(seconds) => {
                if song.now().is_none() {
                    return false;
                }
                song.seek(seconds);
            }
        }
        true
    }

    /// The song the set is at (its first, before any is chosen), from
    /// `from`: where its entry starts it when that's the very start.
    fn song_to_play(&self, from: f64) -> Option<SongAsked> {
        let (entry, session, hear, end, key) = {
            let state = self.state.borrow();
            let at = state.place.map_or(0, |place| place.song);
            let entry = state.songs.get(at)?.0;
            let (_, folder) = state.folders.iter().find(|(each, _)| *each == entry)?;
            let sets = self.store.setlists();
            let set = state.set.as_ref().and_then(|set| sets.get(set));
            let piece = set.and_then(|set| Some(&set.entries.iter().find(|each| each.id == entry)?.piece));
            let (end, key) = match piece {
                Some(setlist::Piece::Song {
                    part, song, title, key, ..
                }) => {
                    let own = || self.store.library().get_or_titled(song, title).and_then(|placed| placed.song.key);
                    (part.map(|part| part.end), key.map(|key| InKey { key, own: own() }))
                }
                _ => (None, None),
            };
            let hear = set.map(|set| set.details.hear).unwrap_or_default();
            (entry, session_file(Path::new(folder.as_deref()?))?, hear, end, key)
        };
        let start = self.entry_start(entry).max(0.0);
        Some(SongAsked {
            entry,
            session,
            from: from.max(start),
            part: (start, end),
            hear,
            key,
        })
    }

    /// The set goes somewhere by foot or by an agent: a song stopped here is
    /// let go, as Play is from where the set is then. One playing plays on.
    fn leave_stopped(&self) {
        if let Some(song) = &self.song
            && song.now().is_some_and(|on| !on.playing)
        {
            song.forget();
        }
    }

    /// The set goes to `entry`: another song played here is let go, and so is
    /// this one where it was stopped, as Play is from where the set is then.
    fn leave_song(&self, entry: EntryId) {
        if let Some(song) = &self.song
            && song.now().is_some_and(|on| on.entry != entry || !on.playing)
        {
            song.forget();
        }
    }
}

impl SignalHost for Desktop {
    fn mode(&self) -> Mode {
        self.mode.clone()
    }

    fn launcher(&self) -> Launcher {
        let all = self.store.setlists();
        let folders = self.store.folders();
        Launcher {
            setlists: launcher_model::setlist_cards(&all),
            songs_folder: folders.songs.display().to_string(),
            setlists_folder: folders.setlists.display().to_string(),
            ..Launcher::default()
        }
    }

    fn opens_on(&self) -> Option<SetlistId> {
        let all = self.store.setlists();
        let cards = launcher_model::setlist_cards(&all);
        match &self.setlist {
            Some(name) => cards
                .iter()
                .find(|card| card.name == *name || card.id.0 == *name)
                .map(|card| card.id.clone()),
            None => cards.first().map(|card| card.id.clone()),
        }
    }

    fn order(&self, set: &SetlistId) -> Option<RunningOrder> {
        let resolved = self.store.resolve(set.clone()).ok()?;
        let mut order = launcher_model::running_order(&resolved, &self.store.library());
        let mut folders = Vec::new();
        let mut titles = Vec::new();
        let mut rigs = Vec::new();
        for row in order.songs() {
            let RowKind::Song { folder, .. } = &row.what else { continue };
            folders.push((row.entry, folder.clone()));
            titles.push((row.entry, row.title.clone()));
            let rig = folder
                .as_deref()
                .and_then(|folder| session_file(Path::new(folder)))
                .and_then(|file| std::fs::read_to_string(file).ok())
                .map_or(launcher_model::SongRig::NoRig, |text| rig_in_session(&text));
            rigs.push((row.entry, rig));
        }
        order.rigs = rigs;
        let mut state = self.state.borrow_mut();
        state.folders = folders;
        state.bases.clear();
        // The set open already, edited while it's played.
        let edited = state.set.as_ref() == Some(set) && !state.songs.is_empty();
        state.set = Some(set.clone());
        if !edited {
            // Another set's entries have the same numbers: its song would
            // be taken for one of this set's.
            if let Some(song) = &self.song
                && song.now().is_some()
            {
                song.forget();
            }
            state.heard = None;
            state.session_rig = None;
            state.auto.another_set();
        }
        if state.songs != titles {
            let was = state.place.filter(|_| edited);
            let on = was.and_then(|at| state.songs.get(at.song)).map(|(entry, _)| *entry);
            state.songs = titles;
            match was {
                // The song on is where it is now, playing what it plays; one
                // taken out leaves its place to the next, not played yet.
                Some(at) => {
                    state.place = Some(still_at(at, on, &state.songs));
                    state.unplayed |= !state.songs.iter().any(|(entry, _)| Some(*entry) == on);
                    self.mark(&mut state);
                }
                None => {
                    state.place = Some(Place::default());
                    // A controller joins a device that may be in the middle
                    // of a song: it doesn't switch it by opening a set. Nor
                    // does a device beside a show that says where it is: the
                    // patch is the one the show is at.
                    if Self::beside_a_show(&state) || matches!(state.links, Links::Controller { .. }) {
                        state.unplayed = true;
                        self.mark(&mut state);
                    } else if matches!(state.links, Links::Device { follow: Some(_), .. })
                        && state.led.as_ref().is_some_and(|(theirs, _)| *theirs == set.0)
                    {
                        state.unplayed = true;
                        self.mark(&mut state);
                        state.following = None;
                    } else {
                        self.cue_the_sets(&mut state);
                    }
                }
            }
        }
        Some(order)
    }

    fn edits_sets(&self) -> bool {
        true
    }

    fn keep_sets(&self, actions: Vec<SetlistAction>, then: Option<SetlistId>) {
        let on = On {
            store: self.sets.1.clone(),
            showing: None,
            lights: false,
        };
        self.sets.0.keep(on, actions, then);
    }

    fn sets_kept(&self) -> Option<SetsKept> {
        let mut waiting = self.sets_kept.borrow_mut();
        for kept in self.sets.0.arrived() {
            let was = waiting.take();
            let (then, refused) = was.map(|was| (was.then, was.refused)).unwrap_or_default();
            *waiting = Some(SetsKept {
                shelf: kept.shelf,
                then: kept.then.or(then),
                refused: kept.refused.or(refused),
            });
        }
        // One asked for since has more in it.
        if self.sets.0.busy() { None } else { waiting.take() }
    }

    fn live(&self) -> Rc<Live> {
        let mut state = self.state.borrow_mut();
        if let Links::Controller { dial, device, live, .. } = &mut state.links {
            let held = dial.linked().map(|(linked, value)| {
                if let Some((rig, live)) = live
                    && Arc::ptr_eq(rig, &linked)
                {
                    return live.clone();
                }
                let profile = serde_json::from_value::<Profile>(value).unwrap_or_else(|_| self.library_profile());
                let mut made = Live::held(linked.clone(), device.clone(), profile);
                // The set's songs and sections are played from here too.
                made.footswitch = Some(self.pedal.clone());
                // What was stepped with no rig there doesn't all play now.
                let _ = self.pedal.take_actions();
                let _ = self.pedal.take_programmed();
                let made = Rc::new(made);
                *live = Some((linked, made.clone()));
                made
            });
            return held.unwrap_or_else(|| Rc::new(Live::unplugged(self.library_profile())));
        }
        let footswitch: Arc<dyn FootController> = self.pedal.clone();
        let Some(open) = state.tabs.active_mut() else {
            // Nothing open: the rig Load plays, edited all the same.
            let copy = Rc::new(WorkingCopy::open(&self.home, &self.profile.borrow()));
            let profile = copy.now();
            let files = self.files(&profile);
            let mut live = Live::unplugged_with(profile, copy, files);
            live.footswitch = Some(footswitch);
            drop(state);
            self.cue(&mut self.state.borrow_mut());
            return Rc::new(live);
        };
        // A tab gone back to is as it was left.
        let made = open.playing.as_ref();
        if let Some((on_rig, live)) = &open.live
            && !open.stale
            && *on_rig == made.is_some()
            && made.is_none_or(|playing| Arc::ptr_eq(&playing.rig, &live.rig))
        {
            return live.clone();
        }
        let profile = open.copy.now();
        let files = self.files(&profile);
        let mut live = match made {
            Some(playing) => {
                let starter = signal_performance_store::starter_named(&self.home, &profile.name);
                Live::new(
                    playing.rig.clone(),
                    open.copy.clone(),
                    files,
                    None,
                    playing.device.clone(),
                    playing.block,
                    profile,
                    starter,
                )
            }
            None => Live::unplugged_with(profile, open.copy.clone(), files),
        };
        live.footswitch = Some(footswitch);
        // Made again (a patch added, a rig renamed), it plays what it played.
        // So does one whose interface came back.
        let back = made.is_some() && std::mem::take(&mut open.back);
        let again = back || open.live.as_ref().is_some_and(|(on_rig, _)| *on_rig) && made.is_some();
        if let Some((_, before)) = &open.live {
            live = live.after(before);
        }
        let live = Rc::new(live);
        open.live = Some((made.is_some(), live.clone()));
        open.stale = false;
        if again {
            self.mark(&mut state);
        } else {
            self.cue_the_sets(&mut state);
        }
        live
    }

    fn opens_into_rig(&self) -> bool {
        let state = self.state.borrow();
        self.into_rig || state.tabs.active().is_some()
    }

    fn rigs(&self) -> Vec<String> {
        library::names(&self.home)
    }

    fn library(&self) -> Vec<RigCard> {
        library::cards(&self.home)
    }

    fn duplicate_rig(&self, name: &str) -> Result<String, String> {
        self.copy_rig(name)
    }

    fn rename_rig(&self, name: &str, to: &str) -> Result<(), String> {
        self.move_rig(name, to)
    }

    fn delete_rig(&self, name: &str) -> Result<String, String> {
        self.trash(name)
    }

    fn undelete_rig(&self, deleted: &str) -> Result<(), String> {
        self.untrash(deleted)
    }

    fn load_rig(&self, name: &str) {
        *self.profile.borrow_mut() = name.to_owned();
        if matches!(self.state.borrow().links, Links::Controller { .. }) {
            self.load(true);
            return;
        }
        let mut state = self.state.borrow_mut();
        let id = state.tabs.library(name, false);
        if state.tabs.get(id).is_some_and(|open| open.playing.is_some()) {
            state.tabs.show(id);
            self.tabs_changed(&mut state);
        } else {
            self.play_tab(&mut state, id);
            self.cue(&mut state);
        }
    }

    fn opens_rigs(&self) -> bool {
        !matches!(self.mode, Mode::Controller { .. })
    }

    fn open_rigs(&self) -> OpenRigs {
        self.state.borrow().tabs.rigs()
    }

    fn show_rig(&self, id: TabId) {
        let mut state = self.state.borrow_mut();
        if state.tabs.show(id) {
            self.tabs_changed(&mut state);
        }
    }

    fn close_rig(&self, id: TabId) {
        let mut state = self.state.borrow_mut();
        state.tabs.close(id);
        self.tabs_changed(&mut state);
    }

    fn pin_rig(&self, id: TabId, pinned: bool) {
        let mut state = self.state.borrow_mut();
        state.tabs.pin(id, pinned);
        state.tabs.hear();
    }

    fn panic_others(&self) {
        let mut state = self.state.borrow_mut();
        let on = state.tabs.active().map(|open| open.id);
        for open in state.tabs.heard_mut() {
            // Their patches are as the profile has them: the tempo is set
            // on their delays again at the next tick.
            open.tempo_applied = None;
            let Some(playing) = open.playing.as_ref().filter(|_| Some(open.id) != on) else {
                continue;
            };
            let patch = playing.rig.playing();
            let patches: Vec<_> = open
                .copy
                .with(Profile::rig_patches)
                .patches
                .into_iter()
                .filter(|(id, _)| *id == patch)
                .collect();
            if let Err(why) = playing.rig.panic(&patches) {
                tracing::warn!(%why, rig = open.name(), "signal: panic");
            }
        }
    }

    fn save_rig(&self, id: TabId) -> Result<(), String> {
        let state = self.state.borrow();
        let Some(open) = state.tabs.get(id) else { return Ok(()) };
        open.copy.save().map(|_| ()).map_err(|why| why.to_string())
    }

    fn new_rig(&self, new: &NewRig) -> Result<(), String> {
        let name = library::new_name(&self.home, &new.name)?;
        let path = signal_performance_store::profile_path_in(&self.home, &name);
        let captures = self.home.join("captures");
        let profile = new.template.rig(&name, &captures.to_string_lossy());
        signal_performance_store::save_profile(&path, &profile).map_err(|why| format!("Not saved: {why}"))
    }

    fn step(&self, forward: bool) {
        let mut state = self.state.borrow_mut();
        if state.place.is_some() {
            self.step_section(&mut state, forward);
        }
    }

    fn choose(&self, entry: EntryId) {
        let mut state = self.state.borrow_mut();
        let Some(song) = state.songs.iter().position(|(each, _)| *each == entry) else {
            return;
        };
        if state.place.is_some_and(|at| at.song == song) && !state.unplayed {
            // Back on it from one still playing or stopped: Play is this
            // one's.
            self.leave_song(entry);
            return;
        }
        // One half edited by hand doesn't take the songs' cues away.
        match sheet_to_edit(&self.home) {
            Ok(sheet) => state.sheet = sheet,
            Err(why) => tracing::warn!(%why, "signal: the cue sheet doesn't read; the one read before stays"),
        }
        self.leave_song(entry);
        state.place = Some(Place { song, cue: 0 });
        if Self::beside_a_show(&state) {
            // Off the show's own song: the player's hand.
            self.cue(&mut state);
        } else {
            self.cue_the_sets(&mut state);
        }
    }

    fn song_project(&self, entry: EntryId) -> Option<project::ProjectState> {
        let state = self.state.borrow();
        let folder = state.folders.iter().find(|(each, _)| *each == entry)?.1.clone()?;
        drop(state);
        let file = session_file(Path::new(&folder))?;
        let text = std::fs::read_to_string(&file).ok()?;
        session_text::from_text(&text)
            .inspect_err(|why| tracing::warn!(file = %file.display(), %why, "signal: the song's session doesn't read"))
            .ok()
    }

    fn sections(&self, entry: EntryId) -> Vec<SongSection> {
        let state = self.state.borrow();
        let Some((_, title)) = state.songs.iter().find(|(each, _)| *each == entry) else {
            return Vec::new();
        };
        state
            .sheet
            .cues(title)
            .iter()
            .map(|cue| SongSection {
                name: cue.section.clone(),
                patch: cue.patch.clone(),
            })
            .collect()
    }

    fn song(&self, entry: EntryId) -> Option<SongOnDisk> {
        let session = {
            let state = self.state.borrow();
            let (_, folder) = state.folders.iter().find(|(each, _)| *each == entry)?;
            let session = session_file(Path::new(folder.as_deref()?))?;
            if let Some((_, song)) = state.read.iter().find(|(path, _)| *path == session) {
                return Some(song.clone());
            }
            session
        };
        match crate::song::song_on_disk(&session, &self.home) {
            Ok(song) => {
                self.state.borrow_mut().read.push((session, song.clone()));
                Some(song)
            }
            Err(why) => {
                tracing::warn!(%why, "signal: the song's session doesn't read");
                None
            }
        }
    }

    fn entry_start(&self, entry: EntryId) -> f64 {
        let set = self.state.borrow().set.clone();
        let part = set.as_ref().and_then(|set| {
            let all = self.store.setlists();
            let setlist = all.get(set)?;
            match &setlist.entries.iter().find(|each| each.id == entry)?.piece {
                setlist::Piece::Song { part, .. } => part.map(|part| part.start),
                setlist::Piece::Section { .. } | setlist::Piece::Item { .. } => None,
            }
        });
        let table = set
            .as_ref()
            .and_then(|set| crate::song::table_start(&self.store.folders().setlists, &set.0, entry.0));
        let song_start = || {
            let folder = {
                let state = self.state.borrow();
                state.folders.iter().find(|(each, _)| *each == entry)?.1.clone()?
            };
            crate::song::marker_at(&session_file(Path::new(&folder))?, "SONGSTART")
        };
        let start = signal_arrangement_view::timeline::entry_start(part, table, if part.or(table).is_some() { None } else { song_start() });
        tracing::debug!(entry = entry.0, ?part, ?table, start, "signal: where the entry starts its song");
        start
    }

    fn patches(&self) -> Vec<String> {
        let profile = self.profile_on(&self.state.borrow());
        profile
            .stacks
            .iter()
            .flat_map(|stack| stack.patches.iter().map(|patch| patch.name.clone()))
            .collect()
    }

    fn transport(&self, ask: signal_pages::Transport) -> bool {
        let mut state = self.state.borrow_mut();
        let Links::Device { follow: Some(follow), .. } = &mut state.links else {
            let here = !matches!(state.links, Links::Controller { .. });
            drop(state);
            return here && self.play_here(ask);
        };
        let song = follow.show.entry();
        let went = follow.show.ask(match ask {
            signal_pages::Transport::Play { .. } => show_follow::Ask::Play,
            signal_pages::Transport::Stop => show_follow::Ask::Stop,
            signal_pages::Transport::Seek(seconds) => show_follow::Ask::Seek { seconds, from: song },
        });
        tracing::info!(?ask, went, "signal: the transport asked of the show");
        went
    }

    fn song_overrides(&self, entry: EntryId) -> Option<(String, signal_cues::SongOverrides)> {
        let state = self.state.borrow();
        let (_, title) = state.songs.iter().find(|(each, _)| *each == entry)?;
        Some((title.clone(), state.sheet.overrides.get(title).cloned().unwrap_or_default()))
    }

    fn edit_overrides(&self, entry: EntryId, edit: signal_cues::OverrideEdit) -> Result<(), String> {
        let title = self
            .state
            .borrow()
            .songs
            .iter()
            .find(|(each, _)| *each == entry)
            .map(|(_, title)| title.clone())
            .ok_or_else(|| "that song isn't in the set open".to_owned())?;
        tracing::info!(song = %title, ?edit, "signal: a song's override");
        self.edit_song_overrides(&title, &edit)
    }

    fn view_prefs(&self) -> String {
        std::fs::read_to_string(self.home.join(VIEW_PREFS)).unwrap_or_default()
    }

    fn own_keys(&self) -> String {
        std::fs::read_to_string(self.home.join(OWN_KEYS)).unwrap_or_default()
    }

    fn set_view_prefs(&self, json: &str) {
        let path = self.home.join(VIEW_PREFS);
        if let Err(why) = std::fs::create_dir_all(&self.home).and_then(|()| std::fs::write(&path, json)) {
            tracing::warn!(%why, path = %path.display(), "signal: the screen's layout wasn't kept");
        }
    }

    fn auto_patches(&self) -> Option<signal_pages::AutoNow> {
        let state = self.state.borrow();
        let auto = &state.auto;
        Some(signal_pages::AutoNow {
            on: auto.on(),
            manual: match auto.held() {
                Some(signal_cues::Hold::Manual(id)) => Some(patch_name(state.tabs.active().map(|open| open.copy.now()).as_ref(), id)),
                _ => None,
            },
            waiting: matches!(auto.held(), Some(signal_cues::Hold::Resumed)),
        })
    }

    fn set_auto_patches(&self, on: bool, now: bool) {
        let mut state = self.state.borrow_mut();
        tracing::info!(on, now, "signal: auto patches");
        if !(on && now) {
            state.auto.set(on);
            return;
        }
        let Some(id) = state.auto.resume_now() else { return };
        if let Some((stack, patch)) = id.split_once('/') {
            self.pedal.act(signal_performance::PerformAction::PlayPatch {
                stack: signal_performance::StackId(stack.to_owned()),
                patch: signal_performance::PatchId(patch.to_owned()),
            });
        }
    }

    fn set_sections(&self, entry: EntryId, sections: Vec<SongSection>) -> Result<(), String> {
        let mut state = self.state.borrow_mut();
        let title = state
            .songs
            .iter()
            .find(|(each, _)| *each == entry)
            .map(|(_, title)| title.clone())
            .ok_or("the song isn't in the set open")?;
        // A section's alternation is the sheet's alone: kept by its name.
        let before = state.sheet.cues(&title).to_vec();
        let kept = |name: &str| {
            before
                .iter()
                .find(|cue| cue.section.eq_ignore_ascii_case(name))
                .and_then(|cue| cue.alternate.clone())
        };
        let cues = sections
            .into_iter()
            .map(|section| signal_cues::Cue {
                alternate: kept(&section.name),
                section: section.name,
                patch: section.patch,
            })
            .collect();
        // The sheet as it is on disk now, this song's cues replaced.
        let next = crate::song::with_cues(&sheet_to_edit(&self.home)?, &title, cues);
        let backed = crate::song::write_sheet(&self.home.join(CUE_SHEET), &next, !state.backed_up)?;
        if let Some(backed) = backed {
            tracing::info!(backup = %backed.display(), "signal: the cue sheet backed up before its first edit");
        }
        state.backed_up = true;
        // The words for the place, if it's in this song, said again (the
        // patch isn't played again: an edit isn't a step).
        if let Some(at) = state.place
            && state.songs.get(at.song).is_some_and(|(each, _)| *each == entry)
        {
            let cues = next.cues(&title).to_vec();
            let cue = signal_cues::same_section(&before, at.cue, &cues);
            state.place = Some(signal_cues::Place { cue, ..at });
            state.cue = cues.get(cue).map(|each| cue_words(each, cue, cues.len()));
        }
        state.sheet = next;
        Ok(())
    }

    fn go_to(&self, entry: EntryId, section: usize) {
        let mut state = self.state.borrow_mut();
        let Some(song) = state.songs.iter().position(|(each, _)| *each == entry) else {
            return;
        };
        let (_, title) = &state.songs[song];
        let cue = section.min(state.sheet.cues(title).len().saturating_sub(1));
        self.leave_song(entry);
        state.place = Some(Place { song, cue });
        self.cue(&mut state);
    }

    // For the sync thread (the follower's owner, features/session/
    // transport-link/follower): `sources` and `follow` go only as far as
    // starting and stopping the `Follower` this desktop already keeps (a
    // Remote device started with `--follow-session`, whose address and pass
    // are `can_follow`). Still to do there: discovering what can be followed
    // (Studio and Ignition on the network, Ableton through its Studio Link:
    // `follower::Source::Ableton`), following from Standalone (this desktop
    // keeps no show link in `Links::None`), and remembering the choice
    // across starts.
    fn sources(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .can_follow
            .iter()
            .map(|(address, _)| {
                follower::Source::Studio {
                    address: with_port(address, SHOW_PORT),
                }
                .label()
            })
            .collect();
        out.push(signal_live_view::status::OWN.to_owned());
        out
    }

    fn follow(&self, source: Option<String>) {
        let mut state = self.state.borrow_mut();
        let Links::Device { follow, .. } = &mut state.links else {
            tracing::info!(?source, "signal: nothing to follow in this mode");
            return;
        };
        match source {
            None => {
                if follow.take().is_some() {
                    tracing::info!("signal: following stopped: Signal's own");
                }
            }
            Some(source) => {
                let Some((address, pass)) = &self.can_follow else { return };
                let label = follower::Source::Studio {
                    address: with_port(address, SHOW_PORT),
                }
                .label();
                if source != label || follow.is_some() {
                    return;
                }
                match open_follow(address, pass) {
                    Ok(opened) => {
                        tracing::info!(%source, "signal: following");
                        *follow = Some(opened);
                    }
                    Err(why) => tracing::warn!(%why, "signal: can't follow"),
                }
            }
        }
    }

    fn program(&self, patch: &str) -> Result<(), String> {
        let (entry, edit) = {
            let state = &mut *self.state.borrow_mut();
            let heard = state
                .heard
                .as_ref()
                .map(|heard| (heard.entry, heard.seconds, heard.section.clone()));
            let spot = heard.and_then(|(entry, seconds, section)| Some((entry, Self::spot(state, entry, seconds, section)?)));
            let Some((entry, spot)) = spot else {
                return Err("program mode needs the show followed, in a section".to_owned());
            };
            let Some(song) = state.songs.iter().position(|(each, _)| *each == entry) else {
                return Err("the song followed isn't in the set open".to_owned());
            };
            // The second Tag's own cue: the first's doesn't play there.
            let cues = state.sheet.cues(&state.songs[song].1);
            let section = signal_cues::section_key(&spot.section, spot.nth);
            let after = state.place.filter(|at| at.song == song && !state.unplayed).map(|at| at.cue);
            (entry, signal_cues::programmed(cues, &section, patch, after))
        };
        let cue = match &edit {
            CueEdit::SetPatch { section, .. } => *section,
            CueEdit::Add { at, .. } => *at,
            CueEdit::Rename { .. } | CueEdit::Delete { .. } | CueEdit::Move { .. } | CueEdit::Alternate { .. } => 0,
        };
        tracing::info!(?edit, "signal: programmed");
        self.edit_cues(entry, edit)?;
        self.go_to(entry, cue);
        Ok(())
    }

    fn edit_cues(&self, entry: EntryId, edit: CueEdit) -> Result<(), String> {
        let mut state = self.state.borrow_mut();
        let Some(song) = state.songs.iter().position(|(each, _)| *each == entry) else {
            return Err("that song isn't in the set open".to_owned());
        };
        let title = state.songs[song].1.clone();
        let mut sheet = sheet_to_edit(&self.home)?;
        signal_cues::apply(&mut sheet, &title, &edit).map_err(|why| why.to_string())?;
        save_sheet(&self.home, &sheet)?;
        let on = |state: &State| {
            state
                .place
                .filter(|at| at.song == song)
                .and_then(|at| state.sheet.cues(&title).get(at.cue).cloned())
        };
        let before = on(&state);
        state.sheet = sheet;
        if let Some(at) = state.place
            && at.song == song
        {
            // The section on is where the edit left it; only its own patch
            // changed is played.
            let count = state.sheet.cues(&title).len();
            state.place = Some(Place {
                song,
                cue: edit.leaves(at.cue).min(count.saturating_sub(1)),
            });
            let patch = |cue: Option<signal_cues::Cue>| cue.map(|cue| cue.patch);
            if matches!(edit, CueEdit::SetPatch { section, .. } if section == at.cue) && patch(on(&state)) != patch(before) {
                self.cue(&mut state);
            } else {
                state.unplayed |= matches!(edit, CueEdit::Delete { section } if section == at.cue);
                self.mark(&mut state);
            }
        }
        Ok(())
    }

    fn rig(&self) -> RigNow {
        let state = self.state.borrow();
        let open = state.tabs.active();
        if let Some(open) = open {
            if let Some(playing) = &open.playing {
                return RigNow::Playing {
                    profile: open.name(),
                    device: playing.device.clone(),
                };
            }
            if open.is_coming() {
                return RigNow::Loading { profile: open.name() };
            }
        }
        match &state.links {
            Links::Controller { dial, device, .. } => match dial.state() {
                Dialled::Rig => RigNow::Playing {
                    profile: dial
                        .linked()
                        .and_then(|(_, value)| value.get("name").and_then(|name| name.as_str().map(str::to_owned)))
                        .unwrap_or_default(),
                    device: device.clone(),
                },
                Dialled::NoRig { .. } | Dialled::Waiting if state.asked => RigNow::Asked,
                Dialled::NoRig { failed } => RigNow::None { failed: failed.clone() },
                Dialled::Waiting => RigNow::None { failed: None },
            },
            Links::None | Links::Device { .. } => RigNow::None {
                failed: open.and_then(|open| open.failed.clone()).or(state.failed.clone()),
            },
        }
    }

    fn load(&self, load: bool) {
        let mut state = self.state.borrow_mut();
        if let Links::Controller { dial, .. } = &state.links {
            let sent = if load {
                dial.load(serde_json::to_value(self.library_profile()).unwrap_or_default())
            } else {
                dial.unload()
            };
            state.asked = load && sent;
            if !sent {
                tracing::warn!("signal: the device isn't there to {}", if load { "load" } else { "unload" });
            }
            return;
        }
        if load {
            let following = state.following.map(|(entry, _)| entry);
            let id = match following.and_then(|entry| self.song_profile(&state, entry)) {
                Some(profile) => state.tabs.song(profile),
                None => self.tab_to_load(&mut state),
            };
            self.play_tab(&mut state, id);
        } else {
            self.stop(&mut state);
        }
    }

    fn chooses_interface(&self) -> bool {
        self.interfaces.is_some() && !matches!(self.state.borrow().links, Links::Controller { .. })
    }

    fn interfaces(&self) -> Vec<(String, bool)> {
        let Some(list) = self.interfaces.as_ref().filter(|_| self.chooses_interface()) else {
            return Vec::new();
        };
        let names = list();
        let setup = signal_performance_store::open_setup(&signal_performance_store::setup_path_in(&self.home));
        let chosen = setup.chosen(&names, sound_card::matches_name).map(|rig| rig.device.as_str());
        let on = chosen
            .filter(|device| !device.trim().is_empty())
            .and_then(|device| names.iter().position(|name| sound_card::matches_name(name, device)));
        names.into_iter().enumerate().map(|(at, name)| (name, Some(at) == on)).collect()
    }

    fn play_through(&self, interface: &str) -> Result<(), String> {
        if !self.chooses_interface() {
            return Err("not here".to_owned());
        }
        let was_on = self.interfaces().iter().any(|(name, on)| *on && name == interface);
        let setup = signal_performance_store::setup_path_in(&self.home);
        signal_performance_store::play_through(&setup, interface, sound_card::matches_name).map_err(|why| why.to_string())?;
        tracing::info!(%interface, "signal: another interface chosen");
        let mut state = self.state.borrow_mut();
        state.failed = None;
        state.tabs.want_again(!was_on);
        self.tabs_changed(&mut state);
        Ok(())
    }

    fn tick(&self) -> Tick {
        self.answer_agents();
        self.follow_renames();
        let now = self.now_ms();
        let mut state = self.state.borrow_mut();
        self.tend_tabs(&mut state);
        self.foot(&mut state);
        // The song on's own values on the rig (a new song, a rig loaded).
        self.lay_overrides(&mut state, false);
        let mut link = Link::None;
        let mut transport = None;
        let mut stopped = None;
        let mut asked = Vec::new();
        let mut wanted = None;
        let mut source = None;
        let mut returned = false;
        let (mut changed, mut answered) = (false, false);
        let State {
            links, tabs, place, songs, ..
        } = &mut *state;
        match links {
            Links::None => {}
            Links::Device { follow, server } => {
                if let Some(served) = server {
                    let open = tabs.active();
                    asked = served.server.poll(|edits| {
                        let open = open?;
                        if !edits.is_empty() {
                            keep_edits(&open.copy, edits);
                        }
                        serde_json::to_value(on_heard(open.copy.now(), &open.playing.as_ref()?.rig.playing())).ok()
                    });
                    let edits = served.server.take_edits();
                    if !edits.is_empty()
                        && let Some(open) = open
                    {
                        keep_edits(&open.copy, edits);
                    }
                }
                if let Some(follow) = follow {
                    follow.show.poll(now);
                    link = match follow.show.sync(now, trouble(&follow.link)) {
                        SyncStatus::Waiting { why } => Link::Waiting { why },
                        SyncStatus::Up { rtt_ms } => Link::Up { rtt_ms },
                        SyncStatus::Lost { .. } => Link::Lost,
                    };
                    source = Some(follow.show.source().label());
                    wanted = follow.show.followed(now);
                    // The show gone, its last word is followed only while
                    // the player is on its song: one they step to is theirs,
                    // until the show is heard again.
                    let on = place.and_then(|at| songs.get(at.song)).map(|(entry, _)| entry.0);
                    let shows = wanted.as_ref().and_then(|wanted| wanted.entry);
                    let was_left = follow.left;
                    follow.left = leaves(was_left, link == Link::Lost, on, shows);
                    returned = was_left && !follow.left;
                    if follow.left {
                        wanted = None;
                    }
                }
            }
            Links::Controller { dial, link: carried, .. } => {
                changed = dial.poll();
                link = match (dial.state(), trouble(carried)) {
                    (Dialled::Waiting, why) => Link::Waiting {
                        why: why.or_else(|| Some("the device isn't serving".to_owned())),
                    },
                    (_, None) => Link::Up { rtt_ms: 0.0 },
                    (_, Some(why)) => Link::Waiting { why: Some(why) },
                };
                // The device gone took what it was asked with it.
                answered = matches!(dial.state(), Dialled::Rig | Dialled::NoRig { failed: Some(_) } | Dialled::Waiting);
            }
        }
        state.changed |= changed;
        if returned {
            // Back with the show, wherever it is: as if just come to.
            state.heard = None;
            state.auto.another_set();
            if let Some(playing) = Self::live_rig(&state).map(|rig| rig.playing()) {
                state.auto.rig_made(&playing);
            }
        }
        if answered {
            state.asked = false;
        }
        for each in asked {
            match each {
                // A controller with no profile of its own (a web page in live
                // mode): the one this device's Load plays.
                Asked::Load(serde_json::Value::Null) => {
                    let id = self.tab_to_load(&mut state);
                    self.play_tab(&mut state, id);
                }
                Asked::Load(value) => match serde_json::from_value::<Profile>(value) {
                    Ok(profile) => self.play_brought(&mut state, profile),
                    Err(why) => {
                        state.failed = Some(format!("a controller's rig isn't a profile: {why}"));
                        tell_controllers(&mut state);
                    }
                },
                Asked::Unload => self.stop(&mut state),
                Asked::Save => {
                    if let Some(open) = state.tabs.active()
                        && let Err(why) = signal_performance::ProfileDocument::save(&*open.copy)
                    {
                        tracing::warn!(%why, "signal: a controller's save failed");
                    }
                    state.changed = true;
                }
                Asked::Rebuild(id) => Self::build_again(&state, &id),
            }
        }
        let mut left = None;
        // Signal's own song, not a show's.
        let mut own = false;
        match (&state.links, &self.song) {
            // A show is followed: its sound is its own.
            (Links::Device { follow: Some(_), .. } | Links::Controller { .. }, Some(song)) => song.forget(),
            (_, Some(song)) => {
                // Stepped on from while it played, and stopped or over since:
                // where it was is no place in the song the set is on.
                let set_on = state.place.and_then(|at| state.songs.get(at.song)).map(|(entry, _)| *entry);
                if song
                    .now()
                    .is_some_and(|on| !on.playing && set_on.is_some_and(|entry| entry != on.entry))
                {
                    song.forget();
                    left = set_on;
                }
                let on = song.now();
                own = on.is_some();
                transport = Some(on.is_some_and(|on| on.playing));
                // Stopped, the set is the player's to step through.
                stopped = on.filter(|on| !on.playing);
                wanted = on.filter(|on| on.playing).map(|on| follower::Followed {
                    entry: Some(on.entry.0),
                    setlist: None,
                    seconds: on.seconds,
                    playing: on.playing,
                    section: None,
                    nth: 1,
                    rate: 1.0,
                    looping: None,
                });
            }
            (_, None) => {}
        }
        // Entries are numbered within their set: another's say nothing of
        // the one open.
        let mut set = None;
        if let Some(show) = wanted.take_if(|show| in_another_set(show, state.set.as_ref())) {
            transport = matches!(link, Link::Up { .. }).then_some(show.playing);
            state.following = None;
            set = set_to_open(&show, &mut state.led);
        }
        if left.is_some() {
            // The window follows the set again, as when it's cued.
            state.following = left.map(|entry| (entry, true));
        }
        let seconds = wanted.as_ref().map(|wanted| wanted.seconds).or(stopped.map(|on| on.seconds));
        let rate = wanted.as_ref().map_or(1.0, |wanted| wanted.rate);
        let said = wanted
            .as_ref()
            .and_then(|wanted| Some((EntryId(wanted.entry?), wanted.section.clone(), wanted.nth)));
        let followed = wanted.and_then(|wanted| Some((EntryId(wanted.entry?), wanted.playing)));
        let following = followed.or(stopped.map(|on| (on.entry, false))).or(state.following);
        let on = following.map(|(entry, _)| entry);
        if state.session_rig != on {
            // Come to by the set alone, it's brought once the song plays.
            state.session_rig = on.filter(|_| followed.is_some());
            // One its cue sheet names is that song's instead.
            let title = state.songs.iter().find(|(each, _)| Some(*each) == on).map(|(_, title)| title);
            let named = title
                .and_then(|title| state.sheet.overrides.get(title))
                .is_some_and(|overrides| overrides.profile.is_some());
            if let Some(entry) = state.session_rig.filter(|_| !named)
                && let Some(profile) = rig_to_play(
                    state
                        .tabs
                        .active()
                        .filter(|open| open.playing.is_some() || open.is_coming())
                        .map(|open| open.copy.now())
                        .as_ref(),
                    self.song_profile(&state, entry),
                )
            {
                self.play_brought(&mut state, profile);
            }
        }
        state.following = following;
        // After the song's rig: the change point's patch plays on the rig
        // it's for.
        state.followed = said.is_some();
        let said_entry = said.as_ref().map(|(entry, ..)| *entry);
        if let Some((entry, section, nth)) = said {
            let seconds = seconds.unwrap_or(0.0);
            let come = state.heard.as_ref().is_none_or(|heard| heard.entry != entry);
            let section = section.map(|section| (section, nth));
            state.heard = Some(Heard {
                entry,
                section: section.clone(),
                seconds,
            });
            if come {
                self.come_to(&mut state, entry);
            }
            let playing = followed.is_some_and(|(_, playing)| playing);
            // Stepped on from while it plays out here: the player is on the
            // next song's patch, and this one's sections don't take them off.
            let set_on = state.place.and_then(|at| state.songs.get(at.song)).map(|(entry, _)| *entry);
            let stepped_on = own && !come && set_on.is_some_and(|on| on != entry);
            if !stepped_on {
                self.follow_auto(&mut state, entry, seconds, playing, section, now, come);
            }
        }
        self.keep_tempo(&mut state, said_entry, seconds, rate);
        if matches!(link, Link::Up { .. }) {
            transport = transport.or(Some(following.is_some_and(|(_, playing)| playing)));
        }
        Tick {
            transport,
            rig_changed: std::mem::take(&mut state.changed),
            set,
            link,
            following,
            source,
            seconds,
            cue: state.cue.clone(),
            place: state
                .place
                .and_then(|at| state.songs.get(at.song).map(|(entry, _)| (*entry, at.cue))),
            tempo: state.tempo.as_ref().map(|tempo| tempo.bpm),
        }
    }
}
