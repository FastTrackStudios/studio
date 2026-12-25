//! Plays one track's lighting items, to the DMX frame, **evaluated live**.
//!
//! Three parts, as the cue player's (`show_cook::tick`): the **controller**
//! follows the project: given a track's lighting items and the song (its
//! tempo map, as a value), it builds them on the control side
//! ([`ItemLights`]: every clip's content taken and prepared, an arena for a
//! frame's working memory). The **lighting tick** evaluates each DMX frame
//! just before it's due by the audio clock: what each clip contributes at
//! that time (`lighting_item::LightingItem::visit`, the walk the view's
//! `contributions` is made of), through the show's cue engine, encoded,
//! allocating nothing. It runs on a thread of its own, or inside the
//! processor for an offline render ([`LightingSource::offline`]). The
//! **processor** follows the transport's `timeline` and writes each frame's
//! changes on the sample it starts on. It never reads the document and
//! never allocates, frees, locks or waits.
//!
//! What items play against besides themselves (the patch, fixture types,
//! groups, the profile's effects, the show's cue lists) isn't in
//! `item::Song`, so the assembly hands it to every player through one
//! [`LightingSource`] and sets it before players follow.
//!
//! A track's player sends every patched universe: at rest where none of its
//! items play.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, PoisonError, RwLock, Weak},
};

use dmx::Dmx;
use item::{Item, ItemId, ItemPlayer, KindPlayer, Song};
use processor::{Inputs, Outputs, Port, Processor};
use show_cook::Stage;
use show_cook::items::{Lists, lists};
use show_cook::live_items::{DeskOverlay, ItemLights, Played, PlayingItems, ShowAs, TakenCue, prepare_overlay};
use show_cook::tick::{self, Control, Running, SafetyTotals, Stamp, Tick};
use std::sync::atomic::Ordering;
use tempo_map::TempoMap;
use time::{Block, SampleRate};
use track::TrackId;
use transport::Timeline;

/// The lighting items of one track, played.
pub struct LightingItemPlayer;

/// The control side's handle: hands builds to the tick.
pub struct LightingItemPlayerController {
    control: Control<ItemLights>,
    _running: Option<Running>,
}

/// The real-time side.
pub struct LightingItemPlayerProcessor {
    stamp: Stamp,
    inline: Option<Tick<ItemLights>>,
}

const PORTS: &[Port] = &[
    Port::input::<Timeline>(show_player::TIMELINE),
    Port::output::<Dmx>(show_player::DMX),
];

/// The engine rate and DMX rate a player assumes until it's handed items.
const START: (u32, u32) = (48_000, show_player::DEFAULT_RATE_HZ);

impl LightingItemPlayer {
    /// A player playing nothing until it's handed items, its lighting tick
    /// on a thread of its own.
    #[must_use]
    #[expect(
        clippy::new_ret_no_self,
        reason = "an architect processor is made as its controller and its processor"
    )]
    pub fn new() -> (LightingItemPlayerController, LightingItemPlayerProcessor) {
        let (control, tick, stamp) = tick::link(START.0, START.1);
        let controller = LightingItemPlayerController {
            control,
            _running: Some(tick::spawn(tick)),
        };
        (controller, LightingItemPlayerProcessor { stamp, inline: None })
    }

    /// A player whose tick runs inside the processor before each block
    /// reads: an offline render, the same frames every time.
    #[must_use]
    pub fn offline() -> (LightingItemPlayerController, LightingItemPlayerProcessor) {
        let (control, tick, stamp) = tick::link(START.0, START.1);
        let controller = LightingItemPlayerController { control, _running: None };
        (controller, LightingItemPlayerProcessor { stamp, inline: Some(tick) })
    }

    /// A player whose tick the caller steps (a test).
    #[must_use]
    pub fn by_hand() -> (LightingItemPlayerController, LightingItemPlayerProcessor, Tick<ItemLights>) {
        let (control, tick, stamp) = tick::link(START.0, START.1);
        let controller = LightingItemPlayerController { control, _running: None };
        (controller, LightingItemPlayerProcessor { stamp, inline: None }, tick)
    }
}

impl LightingItemPlayerController {
    /// Hand `lights` to the tick: in from the next frame it evaluates.
    ///
    /// # Errors
    /// `lights` itself, when the tick hasn't taken the builds before it.
    #[expect(
        clippy::result_large_err,
        reason = "it hands back what it was given, when the tick has not taken the earlier"
    )]
    pub fn publish(&mut self, lights: ItemLights) -> Result<(), ItemLights> {
        self.control.publish(lights)
    }

    /// Hand a live desk overlay to the tick without rebuilding the show.
    ///
    /// # Errors
    /// `overlay` itself, when the tick hasn't drained previous overlays.
    #[expect(
        clippy::result_large_err,
        reason = "it hands back what it was given, when the tick has not taken the earlier"
    )]
    pub fn publish_overlay(&mut self, overlay: DeskOverlay) -> Result<(), DeskOverlay> {
        self.control.publish_hand(overlay)
    }

    /// The timeline frame last shown.
    #[must_use]
    pub fn frame(&self) -> u64 {
        self.control.shown()
    }

    /// DMX events that found no room in a block, ever (sent a block late).
    #[must_use]
    pub fn late(&self) -> u64 {
        self.control.shared().dropped.load(Ordering::Relaxed)
    }

    /// The fixtures the safety rules held: in the last frame, and a frame at
    /// a time, ever.
    #[must_use]
    pub fn safety(&self) -> (SafetyTotals, SafetyTotals) {
        self.control.safety()
    }

    /// Frames not evaluated by the time they were due, ever.
    #[must_use]
    pub fn missed(&self) -> u64 {
        self.control.shared().missed.load(Ordering::Relaxed)
    }
}

impl Processor for LightingItemPlayerProcessor {
    fn name(&self) -> &'static str {
        "lighting items"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(timeline), Some(out)) = (inputs.get::<Timeline>(0), outputs.get_mut::<Dmx>(0)) else {
            return;
        };
        let inline = self.inline.as_mut().map(|tick| tick as &mut dyn tick::Step);
        self.stamp.block(block, timeline, out, inline);
    }
}

/// The desk's item and track: numbers no project's item or track takes.
pub const DESK: (ItemId, TrackId) = (ItemId(u64::MAX), TrackId(u64::MAX));

/// What lighting items play against: the stage and the show's cue lists.
#[derive(Debug, Default)]
pub struct Lighting {
    pub stage: Arc<Stage>,
    pub lists: Arc<Lists>,
}

/// Where every lighting player finds what items play against, and where
/// the players of all tracks meet: the assembly sets it from the project.
/// Cheap to clone.
///
/// **Several lighting tracks** play as one show: the player of the
/// lowest-numbered track holding lighting items (the leader) plays every
/// track's items together, so their clips stack by the item rule (by
/// priority, then tracks top to bottom as lanes are: a later one on top, a
/// dimmer the higher within one priority), and the other players send
/// nothing (they don't bring down what the leader sends).
#[derive(Clone, Default)]
pub struct LightingSource {
    lighting: Arc<RwLock<Arc<Lighting>>>,
    shared: Arc<Mutex<Shared>>,
    /// One build at a time, so the last asked for is the last published.
    building: Arc<Mutex<()>>,
    /// What the safety stage remembers, from one track's player to another's.
    wire: show_cook::live_items::Wire,
    /// Players made from here evaluate inside their processor (an offline
    /// render) instead of on a thread.
    offline: bool,
}

/// What a cooked build was made from, besides the stage and the show (the
/// song's, which the assembly offers it for).
#[derive(Clone, PartialEq)]
struct MadeFrom {
    /// Every lighting track's items, in track order, before the desk.
    timeline: Vec<Item>,
    tempo: TempoMap,
    hand: Option<TakenCue>,
    safety: light_safety::SafetyRules,
    desk: playback::Desk,
    palettes: palette::Palettes,
    /// What hands had cut of the song's own presses: the rest of the desk is
    /// laid over the lights whenever they come in ([`DeskOverlay`]).
    cut: desk_items::Holds,
    rate: SampleRate,
    hz: u32,
}

/// What a song's lights are built from ([`LightingSource::cook`]).
pub struct Cook<'s> {
    pub stage: Stage,
    pub show: &'s [show::CueList],
    /// Every lighting track's items, in track order.
    pub timeline: Vec<Item>,
    pub tempo: &'s TempoMap,
    pub safety: &'s light_safety::SafetyRules,
    pub desk: &'s playback::Desk,
    pub palettes: &'s palette::Palettes,
}

/// A song's lights built ahead, on any thread ([`LightingSource::cook`]):
/// what the next build makes, when it would make it from the same. A copy
/// is offered each time the song comes in.
#[derive(Clone)]
pub struct Cooked {
    made_from: MadeFrom,
    lights: ItemLights,
    /// What its cue stack played, for the first edit after it comes in.
    played: Played,
}

#[derive(Default)]
struct Shared {
    /// Every track's lighting items, as each player last followed them.
    items: BTreeMap<TrackId, Vec<Item>>,
    /// The last track to lead: it plays on with no items on any (its track
    /// muted, its last item gone), or the desk would be dead with them.
    led: Option<TrackId>,
    /// The cue taken by hand, played over every item (by the leader).
    hand: Option<TakenCue>,
    tempo: Option<TempoMap>,
    players: Vec<Weak<Core>>,
    /// Held ([`LightingSource::hold`]): changes wait for the hold to end,
    /// and are built then, once.
    held: usize,
    /// A full-show change (items, stage, desk, safety, hand) came while held.
    pending: bool,
    /// A live desk change (`set_live`) came while held.
    pending_live: bool,
    /// Tracks whose player is out of the graph ([`LightingSource::set_parked`]).
    parked: std::collections::BTreeSet<TrackId>,
    /// What items play against was set since the last build.
    stage_changed: bool,
    /// The project's safety rules (the strobe ceiling, protected
    /// fixtures, panic): the last stage before the wire.
    safety: light_safety::SafetyRules,
    /// The show's desk and palettes, and what's pressed on it: played as
    /// one more item over the timeline's ([`desk_items`], #1149).
    desk: playback::Desk,
    palettes: palette::Palettes,
    live: playback::Live,
    /// A build made ahead, for the next build only ([`LightingSource::offer`]).
    offered: Option<Cooked>,
    /// Builds made ahead that were taken.
    taken: u64,
    /// The leader's builds made here (not taken from an offer), ever.
    built: u64,
    /// What the last build was made from (every lighting track's items):
    /// an edit to items alone sizes the next build around what changed.
    last_timeline: Option<Vec<Item>>,
    /// Something besides the items changed since the last build (the
    /// stage, the tempo, the hand, the desk, the safety rules): the next
    /// build sizes over the whole show.
    whole: bool,
    /// What the last build's cue stack played (`ItemLights::played`): an
    /// edit to items alone plays on from the last take it can't change.
    played: Played,
    /// Cached timeline press starts and whether any timeline item holds a
    /// `ClipContent::Press` clip. Recomputed only when timeline items or tempo
    /// change, never on live busk presses.
    press_starts: Arc<BTreeMap<playback::ColumnId, Vec<f64>>>,
    has_presses: bool,
    press_starts_dirty: bool,
    /// The last built leader's `show_start`, used to prepare `DeskOverlay`
    /// with matching clock timing.
    show_start: f64,
    /// The holds that cut the song's own presses in the leader's lights as
    /// published ([`cut_of`]): others need them built again.
    live_cut: desk_items::Holds,
    /// The leader's track, when what it plays was handed over with the
    /// lights by hand (the show held): a change of song then waits for
    /// the resync (`held_stale`), so manual stays the song before's look.
    manual_on: Option<TrackId>,
    /// The timeline changed while held by hand: built whole at the resync.
    held_stale: bool,
    /// The engine sample the song coming in lands on
    /// ([`LightingSource::land_at`]), until it has.
    landing: u64,
}

/// How `live` has the show seen under the desk: hidden under a hold over
/// it, held by hand, or played.
fn show_as(live: &playback::Live) -> ShowAs {
    if live.over_show {
        ShowAs::Hidden
    } else if live.manual {
        ShowAs::Held
    } else {
        ShowAs::Seen
    }
}

impl Shared {
    /// The last to lead, while it's there: the cue by hand and a show held are
    /// its (muting it, or a track above it, starts neither again). Else the
    /// lowest track with lighting items.
    fn leader(&self) -> Option<TrackId> {
        let players = self.players.iter().filter_map(Weak::upgrade);
        let tracks: std::collections::BTreeSet<TrackId> = players
            .filter_map(|player| *player.track.lock().unwrap_or_else(PoisonError::into_inner))
            .filter(|track| !self.parked.contains(track))
            .collect();
        let led = self.led.filter(|led| tracks.contains(led));
        // Nothing on any track: a player there is still what a hand plays on.
        led.or_else(|| self.items.keys().next().copied())
            .or_else(|| tracks.first().copied())
    }

    fn refresh_press_cache(&mut self, tempo: &TempoMap) {
        if !self.press_starts_dirty {
            return;
        }
        let timeline: Vec<Item> = self.items.values().flatten().cloned().collect();
        self.has_presses = timeline.iter().any(|item| {
            item.kind == lighting_item::KIND && lighting_item::LightingItem::from_data(&item.data).is_some_and(|l| desk_items::presses(&l))
        });
        self.press_starts = if self.has_presses {
            Arc::new(desk_items::press_starts(&timeline, tempo))
        } else {
            Arc::new(BTreeMap::new())
        };
        self.press_starts_dirty = false;
    }
}

/// While it lives, the players' builds wait: every track follows, then the
/// show is built once (`LightingSource::hold`).
pub struct Hold {
    source: LightingSource,
}

impl Drop for Hold {
    fn drop(&mut self) {
        let mut shared = self.source.lock();
        shared.held = shared.held.saturating_sub(1);
        let (build, live_only) = if shared.held == 0 {
            let build = std::mem::take(&mut shared.pending);
            let live_only = !build && std::mem::take(&mut shared.pending_live);
            (build, live_only)
        } else {
            (false, false)
        };
        drop(shared);
        if build {
            self.source.rebuild();
        } else if live_only {
            self.source.apply_live();
        }
    }
}

/// What the desk's presses are played over: the desk, where each column's presses start, the tempo.
pub type PlaybackContext = (playback::Desk, Arc<BTreeMap<playback::ColumnId, Vec<f64>>>, TempoMap);

impl LightingSource {
    /// A source whose players evaluate inside their processors, before each
    /// block reads: for an engine that renders offline.
    #[must_use]
    pub fn offline() -> LightingSource {
        LightingSource {
            offline: true,
            ..LightingSource::default()
        }
    }

    /// From now on items play against `stage` and `show`'s cue lists.
    pub fn set(&self, stage: Stage, show: &[show::CueList]) {
        let lighting = Arc::new(Lighting {
            stage: Arc::new(stage),
            lists: Arc::new(lists(show)),
        });
        *self.lighting.write().unwrap_or_else(PoisonError::into_inner) = lighting;
        let mut shared = self.lock();
        shared.stage_changed = true;
        shared.whole = true;
    }

    /// From now on per-frame effects hear `music` (the song's hits,
    /// sections and levels, worked out when it was loaded). Every player
    /// builds again when it changed; the same again builds nothing.
    pub fn set_music(&self, music: Option<Arc<show_cook::per_frame::Music>>) {
        let mut lighting = self.lighting.write().unwrap_or_else(PoisonError::into_inner);
        if lighting.stage.music.as_deref() == music.as_deref() {
            return;
        }
        let stage = Stage {
            music,
            ..Stage::clone(&lighting.stage)
        };
        *lighting = Arc::new(Lighting {
            stage: Arc::new(stage),
            lists: lighting.lists.clone(),
        });
        drop(lighting);
        let mut shared = self.lock();
        shared.stage_changed = true;
        shared.whole = true;
    }

    /// From now on the lights go out under `rules` (the project's safety
    /// rules: its strobe ceiling, protected fixtures, panic). Every player
    /// builds again when they changed.
    pub fn set_safety(&self, rules: &light_safety::SafetyRules) {
        let mut shared = self.lock();
        if shared.safety != *rules {
            // A show held by hand is made again under what it may do now: only
            // the outlet holds a panic and a stop.
            let evaluated = |rules: &light_safety::SafetyRules| light_safety::SafetyRules {
                on_stop: light_safety::OnStop::default(),
                on_stop_keeps_heads: false,
                panic: false,
                ..rules.clone()
            };
            if evaluated(&shared.safety) != evaluated(rules) {
                shared.manual_on = None;
            }
            shared.safety = rules.clone();
            shared.stage_changed = true;
            shared.whole = true;
        }
    }

    /// The fixtures the safety rules held, over every player: in the last
    /// frame, and a frame at a time, ever.
    #[must_use]
    pub fn safety(&self) -> (SafetyTotals, SafetyTotals) {
        let players: Vec<Arc<Core>> = self.lock().players.iter().filter_map(Weak::upgrade).collect();
        let add = |a: SafetyTotals, b: SafetyTotals| SafetyTotals {
            strobe_limited: a.strobe_limited + b.strobe_limited,
            clamped: a.clamped + b.clamped,
            stopped: a.stopped + b.stopped,
            darkened: a.darkened + b.darkened,
            lit: a.lit + b.lit,
            slowed: a.slowed + b.slowed,
            slowed_to: a.slowed_to.max(b.slowed_to),
        };
        players
            .iter()
            .map(|player| player.controller.lock().unwrap_or_else(PoisonError::into_inner).safety())
            .fold(<(SafetyTotals, SafetyTotals)>::default(), |(now, ever), (n, e)| {
                (add(now, n), add(ever, e))
            })
    }

    /// The show's desk and palettes from now on (the assembly sets them
    /// from the project, as the stage). Every player builds again when
    /// they changed.
    pub fn set_desk(&self, desk: &playback::Desk, palettes: &palette::Palettes) {
        let mut shared = self.lock();
        if shared.desk != *desk || shared.palettes != *palettes {
            // Pressed before there was a desk: by this one's numbers.
            if shared.desk.columns != desk.columns && !shared.desk.columns.is_empty() {
                shared.live = shared.live.onto(&shared.desk, desk);
            }
            shared.desk = desk.clone();
            shared.palettes = palettes.clone();
            shared.stage_changed = true;
            shared.whole = true;
        }
    }

    /// Cached desk, timeline press starts, and tempo for live busk presses:
    /// avoids cloning the project and re-parsing every lighting item from JSON
    /// on each press. Returns `None` before any lighting track has followed.
    #[must_use]
    pub fn playback_context(&self) -> Option<PlaybackContext> {
        let mut shared = self.lock();
        let tempo = shared.tempo.clone()?;
        shared.refresh_press_cache(&tempo);
        Some((shared.desk.clone(), shared.press_starts.clone(), tempo))
    }

    /// What's pressed on the desk from the next frame (a press is applied
    /// by the contract's rule, `playback::Live::apply`, and handed here):
    /// updates the live desk overlay lock-free when no timeline presses are
    /// cut, or rebuilds when timeline presses must be cut/restored (when the
    /// builds are held, once the hold ends).
    pub fn set_live(&self, live: playback::Live) {
        self.set_live_from(None, live);
    }

    /// [`set_live`](Self::set_live), of a press made on `desk`: another song's
    /// is in since, what's pressed is on that one by name.
    pub fn set_live_on(&self, desk: &playback::Desk, live: playback::Live) {
        let now = self.lock().desk.clone();
        let live = if now.columns.is_empty() || now.columns == desk.columns {
            live
        } else {
            live.onto(desk, &now)
        };
        self.set_live_from(None, live);
    }

    /// [`set_live`](Self::set_live), unless something was pressed since `was`
    /// was read: that press isn't undone.
    pub fn keep_live(&self, was: &playback::Live, live: playback::Live) {
        self.set_live_from(Some(was), live);
    }

    fn set_live_from(&self, was: Option<&playback::Live>, live: playback::Live) {
        let mut shared = self.lock();
        if shared.live == live || was.is_some_and(|was| shared.live != *was) {
            return;
        }
        if live.manual && shared.landing != 0 {
            // The song coming in doesn't, held by hand: built when it's seen.
            shared.held_stale = true;
        }
        shared.live = live;
        if shared.held > 0 {
            shared.pending_live = true;
            return;
        }
        drop(shared);
        self.apply_live();
    }

    /// Push the current live desk state to the leader: lock-free via
    /// [`DeskOverlay`] when neither the previous nor new live state cuts any
    /// timeline `Press` clips, otherwise falls back to [`Self::rebuild`].
    fn apply_live(&self) {
        let mut shared = self.lock();
        shared.players.retain(|player| player.strong_count() > 0);
        if shared.held > 0 {
            shared.pending_live = true;
            return;
        }
        let Some(tempo) = shared.tempo.clone() else { return };
        let Some(leader) = shared.leader() else { return };
        let stale = shared.held_stale && !(shared.live.manual && !shared.live.over_show);
        if shared.last_timeline.is_none() || shared.stage_changed || stale {
            shared.whole = true;
            drop(shared);
            self.rebuild();
            return;
        }
        shared.refresh_press_cache(&tempo);
        let holds = desk_items::holds(&shared.live, &shared.press_starts, &tempo);
        // The song's own presses are cut another way: built again. A press,
        // a fader or a black out beside a column already held isn't that.
        if cut_of(&holds, &shared.press_starts) != shared.live_cut {
            shared.whole = true;
            drop(shared);
            self.rebuild();
            return;
        }
        let desk_item = desk_items::item(&shared.desk, &shared.live, &shared.palettes, &holds, &tempo, DESK);
        let show_start = shared.show_start;
        let how = show_as(&shared.live);
        shared.manual_on = (how == ShowAs::Held).then_some(leader);
        let leader_core = shared
            .players
            .iter()
            .filter_map(Weak::upgrade)
            .find(|player| *player.track.lock().unwrap_or_else(PoisonError::into_inner) == Some(leader));
        drop(shared);
        let Some(player) = leader_core else { return };
        let lighting = self.get();
        let overlay =
            prepare_overlay(&lighting.stage, &lighting.lists, desk_item, &tempo, show_start).showing(how, playback::RESYNC_SECONDS);
        if player
            .controller
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .publish_overlay(overlay)
            .is_err()
        {
            self.lock().whole = true;
            self.rebuild();
        }
    }

    /// `track`'s player is out of the graph (`parked`), or back in it: out,
    /// it doesn't lead, so another does from the next follow, any player's.
    pub fn set_parked(&self, track: TrackId, parked: bool) {
        let mut shared = self.lock();
        if parked {
            shared.parked.insert(track);
            shared.items.remove(&track);
            shared.press_starts_dirty = true;
        } else {
            shared.parked.remove(&track);
        }
        shared.stage_changed = true;
    }

    /// What's pressed on the desk now.
    #[must_use]
    pub fn live(&self) -> playback::Live {
        self.lock().live.clone()
    }

    /// Take `hand` by hand over the items from the next frame (none: let
    /// go of it, so the items show again). Every player builds again.
    pub fn take_hand(&self, hand: Option<(show::CueListId, show::CueId)>) {
        let mut shared = self.lock();
        let was = shared.hand.map(|taken| (taken.list, taken.cue));
        if was == hand {
            return;
        }
        shared.hand = hand.map(|(list, cue)| TakenCue {
            list,
            cue,
            from: was.filter(|(before, _)| *before == list).map(|(_, cue)| cue),
        });
        shared.whole = true;
        drop(shared);
        self.rebuild();
    }

    /// The cue taken by hand is over with the song it's of, which is on its way
    /// out: the next build plays none, what's playing goes on.
    pub fn let_go_of_hand(&self) -> Option<TakenCue> {
        let mut shared = self.lock();
        let was = shared.hand.take();
        if was.is_some() {
            shared.whole = true;
        }
        was
    }

    /// The song on its way didn't come: the cue [let go](Self::let_go_of_hand)
    /// for it is still what's playing, and what GO goes on from.
    pub fn take_back(&self, hand: Option<TakenCue>) {
        let mut shared = self.lock();
        if shared.hand.is_none() {
            shared.hand = hand;
        }
    }

    /// Hold the builds until the hold is dropped: the assembly holds while
    /// every track's player follows the project, so a show of many lighting
    /// tracks is built once, not once a track.
    #[must_use]
    pub fn hold(&self) -> Hold {
        self.lock().held += 1;
        Hold { source: self.clone() }
    }

    /// The cue taken by hand, if one is.
    #[must_use]
    pub fn hand(&self) -> Option<(show::CueListId, show::CueId)> {
        self.lock().hand.map(|taken| (taken.list, taken.cue))
    }

    #[must_use]
    pub fn get(&self) -> Arc<Lighting> {
        self.lighting.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `core` follows `items` (its track's): the leader builds every
    /// track's items; the rest are silent.
    fn follow(&self, core: &Arc<Core>, items: &[&Item], tempo: &TempoMap) {
        let mut shared = self.lock();
        let mut own = core.track.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(track) = items.first().map(|item| item.track) {
            *own = Some(track);
        }
        let tempo_changed = shared.tempo.as_ref() != Some(tempo);
        let mut changed = tempo_changed;
        shared.whole |= tempo_changed;
        let mut items_changed = false;
        if let Some(track) = *own {
            let was = shared.items.get(&track);
            items_changed = was.map_or(!items.is_empty(), |was| {
                was.len() != items.len() || was.iter().zip(items).any(|(a, b)| a != *b)
            });
            changed |= items_changed;
            if items.is_empty() {
                shared.items.remove(&track);
            } else if items_changed {
                shared.items.insert(track, items.iter().map(|item| (*item).clone()).collect());
            }
        }
        drop(own);
        if items_changed || tempo_changed {
            shared.press_starts_dirty = true;
        }
        // A player new to the source has nothing to play until it's built.
        changed |= !core.built.swap(true, std::sync::atomic::Ordering::Relaxed);
        // What items play against changed (`set`).
        changed |= std::mem::take(&mut shared.stage_changed);
        if !changed {
            return;
        }
        shared.tempo = Some(tempo.clone());
        if shared.held > 0 {
            shared.pending = true;
            return;
        }
        drop(shared);
        self.rebuild();
    }

    /// The leader's lights for a song: its `stage`, `show`, `timeline`
    /// (every lighting track's items, in track order, as the players would
    /// follow them), tempo, safety rules, desk and palettes, at `rate` and
    /// `hz`, built now on the caller's thread, for the cue in hand and
    /// what's pressed on the desk now: to be [`offer`](Self::offer)ed when
    /// that song comes in.
    #[must_use]
    pub fn cook(&self, song: Cook<'_>, rate: SampleRate, hz: u32) -> Cooked {
        let Cook {
            stage,
            show,
            timeline,
            tempo,
            safety,
            desk,
            palettes,
        } = song;
        let (hand, live) = {
            let shared = self.lock();
            // As they are once its desk is in (`set_desk`).
            let live = if shared.desk.columns.is_empty() {
                shared.live.clone()
            } else {
                shared.live.onto(&shared.desk, desk)
            };
            (shared.hand, live)
        };
        let (desk, palettes) = (desk.clone(), palettes.clone());
        let starts = desk_items::press_starts(&timeline, tempo);
        let holds = desk_items::holds(&live, &starts, tempo);
        let made_from = MadeFrom {
            timeline,
            tempo: tempo.clone(),
            hand,
            safety: safety.clone(),
            desk,
            palettes,
            cut: cut_of(&holds, &starts),
            rate,
            hz,
        };
        let lists = lists(show);
        let stage = Arc::new(stage);
        let resolved: Vec<Item> = made_from
            .timeline
            .iter()
            .map(|item| desk_items::resolve_item(item, &made_from.desk, &made_from.palettes, &holds, tempo))
            .collect();
        let desk_item = desk_items::item(&made_from.desk, &live, &made_from.palettes, &holds, tempo, DESK);
        let lights = ItemLights::rebuild(
            &PlayingItems {
                stage: stage.clone(),
                lists: &lists,
                items: &resolved,
                tempo,
                rate,
                hz,
                hand,
            },
            0,
        );
        let overlay = prepare_overlay(&stage, &lists, desk_item, tempo, lights.start()).showing(show_as(&live), playback::RESYNC_SECONDS);
        let lights = lights.with_overlay(overlay).with_safety(safety).with_wire(self.wire.clone());
        let played = lights.played();
        Cooked { made_from, lights, played }
    }

    /// What's built from now on plays from engine sample `frame` (0: at
    /// once): the next song's lights come in with the song
    /// (`show_cook::tick::Control::land_at`).
    pub fn land_at(&self, frame: u64) {
        let players: Vec<Arc<Core>> = {
            let mut shared = self.lock();
            shared.landing = frame;
            shared.players.iter().filter_map(Weak::upgrade).collect()
        };
        for player in players {
            player
                .controller
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .control
                .land_at(frame);
        }
    }

    /// The engine's clock is at `now`: a song that has landed waits no more.
    /// On a track the new song doesn't light nothing runs to tell it so, and
    /// what it remembers of the heads is the next track's to go on from.
    pub fn landed(&self, now: u64) {
        let landing = self.lock().landing;
        if landing != 0 && now >= landing {
            self.land_at(0);
        }
    }

    /// The rig is patched another way: a show held by hand is made again where
    /// its lights are now.
    pub fn repatched(&self) {
        self.lock().manual_on = None;
    }

    /// Whether what was built last isn't playing yet, on a track in the graph.
    #[must_use]
    pub fn waiting(&self) -> bool {
        let (players, parked) = {
            let shared = self.lock();
            let players: Vec<Arc<Core>> = shared.players.iter().filter_map(Weak::upgrade).collect();
            (players, shared.parked.clone())
        };
        players.iter().any(|player| {
            let track = *player.track.lock().unwrap_or_else(PoisonError::into_inner);
            track.is_some_and(|track| !parked.contains(&track))
                && player.controller.lock().unwrap_or_else(PoisonError::into_inner).control.waiting() > 0
        })
    }

    /// The engine sample the song on its way lands on; 0: none is.
    #[must_use]
    pub fn landing(&self) -> u64 {
        self.lock().landing
    }

    /// The next build takes `cooked` (made for the song coming in) instead
    /// of building, when it would build from the same; it's dropped either way.
    pub fn offer(&self, cooked: Cooked) {
        self.lock().offered = Some(cooked);
    }

    /// The song is in: an offer it didn't take isn't for any build after.
    pub fn withdraw(&self) {
        self.lock().offered = None;
    }

    /// How many times the show was built here (not taken from an offer),
    /// ever: what an edit cost.
    #[must_use]
    pub fn builds(&self) -> u64 {
        self.lock().built
    }

    /// How many builds made ahead were taken, ever.
    #[must_use]
    pub fn offers_taken(&self) -> u64 {
        self.lock().taken
    }

    /// Every player built again from what each last followed: the leader
    /// every track's items (and the hand take over them), the rest silent.
    fn rebuild(&self) {
        let building = self.building.lock().unwrap_or_else(PoisonError::into_inner);
        let mut shared = self.lock();
        shared.players.retain(|player| player.strong_count() > 0);
        let Some(tempo) = shared.tempo.clone() else { return };
        shared.refresh_press_cache(&tempo);
        let hand = shared.hand;
        let safety = shared.safety.clone();
        let leader = shared.leader();
        shared.led = leader;
        // The timeline's presses as the desk plays them, under the override
        // rule (#1149 steps 4 and 5), and the desk over them.
        let timeline: Vec<Item> = shared.items.values().flatten().cloned().collect();
        let mut offered = shared.offered.take();
        // An edit to items alone: the spans that changed (each item not as
        // it was, where it was and where it is), to size the build around.
        let spans: Option<Vec<(f64, f64)>> = match (std::mem::take(&mut shared.whole), &shared.last_timeline) {
            (false, Some(before)) => Some(changed_spans(before, &timeline)),
            _ => None,
        };
        shared.last_timeline = Some(timeline.clone());
        let before = shared.played.clone();
        let (desk, live, palettes) = (shared.desk.clone(), shared.live.clone(), shared.palettes.clone());
        let (has_presses, starts) = (shared.has_presses, shared.press_starts.clone());
        // By hand, and by hand before on this leader: the show stays the
        // one held (the song before's, after a song change); only the
        // desk's overlay goes over, and the resync builds it whole.
        let how = show_as(&live);
        let kept_held = how == ShowAs::Held && leader.is_some() && shared.manual_on == leader && !shared.stage_changed;
        if kept_held {
            offered = None;
            shared.held_stale = true;
            shared.whole = true;
        } else {
            shared.held_stale = false;
        }
        shared.manual_on = if how == ShowAs::Held { leader } else { None };
        let holds = desk_items::holds(&live, &starts, &tempo);
        let cut = cut_of(&holds, &starts);
        let now = |rate: SampleRate, hz: u32| MadeFrom {
            timeline: timeline.clone(),
            tempo: tempo.clone(),
            hand,
            safety: safety.clone(),
            desk: shared.desk.clone(),
            palettes: shared.palettes.clone(),
            cut: cut.clone(),
            rate,
            hz,
        };
        let players: Vec<Arc<Core>> = shared.players.iter().filter_map(Weak::upgrade).collect();
        let leader_made_from = players
            .iter()
            .find(|player| leader.is_some() && *player.track.lock().unwrap_or_else(PoisonError::into_inner) == leader)
            .map(|player| now(player.rate, player.hz));
        drop(shared);
        // Made ahead from the same: taken as it is, the desk as it is now
        // over it.
        if offered
            .as_ref()
            .is_some_and(|cooked| Some(&cooked.made_from) != leader_made_from.as_ref())
        {
            offered = None;
        }
        let resolved = if offered.is_some() {
            Vec::new()
        } else if has_presses {
            timeline
                .iter()
                .map(|item| desk_items::resolve_item(item, &desk, &palettes, &holds, &tempo))
                .collect()
        } else {
            timeline
        };
        let desk_item = desk_items::item(&desk, &live, &palettes, &holds, &tempo, DESK);
        let lighting = self.get();
        for player in players {
            let track = *player.track.lock().unwrap_or_else(PoisonError::into_inner);
            if kept_held && track.is_some() && track == leader {
                let show_start = self.lock().show_start;
                let overlay = prepare_overlay(&lighting.stage, &lighting.lists, desk_item.clone(), &tempo, show_start)
                    .showing(how, playback::RESYNC_SECONDS);
                let _ = player
                    .controller
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .publish_overlay(overlay);
                continue;
            }
            let lights = if track.is_some()
                && track == leader
                && let Some(cooked) = offered.take()
            {
                let mut shared = self.lock();
                shared.taken += 1;
                let show_start = cooked.lights.start();
                shared.played = cooked.played;
                shared.show_start = show_start;
                shared.live_cut.clone_from(&cut);
                drop(shared);
                let overlay = prepare_overlay(&lighting.stage, &lighting.lists, desk_item.clone(), &tempo, show_start)
                    .showing(how, playback::RESYNC_SECONDS);
                cooked.lights.with_overlay(overlay)
            } else if track.is_some() && track == leader {
                self.lock().built += 1;
                // Sized from a few frames and what the build before needed:
                // a rebuild on every edit stays quick.
                let at_least = player.memory.load(std::sync::atomic::Ordering::Relaxed);
                let playing = PlayingItems {
                    stage: lighting.stage.clone(),
                    lists: &lighting.lists,
                    items: &resolved,
                    tempo: &tempo,
                    rate: player.rate,
                    hz: player.hz,
                    hand,
                };
                let (built, played) = match (&spans, at_least) {
                    // Sized before, and only items changed: around them,
                    // the cue stack played on from what the edit can't change.
                    (Some(spans), at_least) if at_least > 0 => ItemLights::rebuild_around(&playing, at_least, spans, &before),
                    _ => {
                        let built = ItemLights::rebuild(&playing, at_least);
                        let played = built.played();
                        (built, played)
                    }
                };
                let show_start = built.start();
                {
                    let mut shared = self.lock();
                    shared.played = played;
                    shared.show_start = show_start;
                    shared.live_cut.clone_from(&cut);
                }
                player.memory.store(built.working_memory(), std::sync::atomic::Ordering::Relaxed);
                let overlay = prepare_overlay(&lighting.stage, &lighting.lists, desk_item.clone(), &tempo, show_start)
                    .showing(how, playback::RESYNC_SECONDS);
                built
                    .with_overlay(overlay)
                    // The safety stage, last before the wire: the project's own
                    // rules (`set_safety`; the default until the assembly sets
                    // them), a venue's ceiling among them.
                    .with_safety(&safety)
                    .with_wire(self.wire.clone())
            } else {
                ItemLights::silent(lighting.stage.clone(), player.rate, player.hz)
            };
            // Refused only when the tick took none of the builds before:
            // then it isn't running, and there's nothing to play to.
            let _ = player.controller.lock().unwrap_or_else(PoisonError::into_inner).publish(lights);
        }
        drop(building);
        // Pressed while this was made: what's published has the desk as it
        // was before.
        if self.lock().live != live {
            self.apply_live();
        }
    }
}

/// Of `holds`, those on columns the song presses too: what's cut of its own
/// presses, so what a build is made around.
fn cut_of(holds: &desk_items::Holds, starts: &BTreeMap<playback::ColumnId, Vec<f64>>) -> desk_items::Holds {
    holds
        .iter()
        .filter(|(column, _)| starts.contains_key(column))
        .map(|(column, hold)| (*column, *hold))
        .collect()
}

/// The stretches (seconds) where `before` and `after` differ: each item
/// not in the other as it is, where it was and where it is.
fn changed_spans(before: &[Item], after: &[Item]) -> Vec<(f64, f64)> {
    let span = |item: &Item| (item.position, item.end());
    let mut spans: Vec<(f64, f64)> = before.iter().filter(|item| !after.contains(item)).map(span).collect();
    spans.extend(after.iter().filter(|item| !before.contains(item)).map(span));
    spans
}

/// One player's shared part.
struct Core {
    controller: Mutex<LightingItemPlayerController>,
    rate: SampleRate,
    hz: u32,
    /// The track it plays, once it has followed an item.
    track: Mutex<Option<TrackId>>,
    /// The working memory its last build needed: the next one's least.
    memory: std::sync::atomic::AtomicUsize,
    /// It has been built for at least once.
    built: std::sync::atomic::AtomicBool,
}

/// The lighting kind's player part, registered in the engine's
/// [`item::ItemKinds`]: a player per track, its DMX to the lighting outlet.
pub struct LightingItems {
    pub rate: SampleRate,
    /// DMX frames a second.
    pub hz: u32,
    pub source: LightingSource,
}

impl KindPlayer for LightingItems {
    fn kind(&self) -> &'static str {
        lighting_item::KIND
    }

    /// DMX, into the lighting outlet.
    fn outputs(&self) -> &'static [Port] {
        &PORTS[1..]
    }

    fn player(&self) -> (Box<dyn Processor>, Box<dyn ItemPlayer>) {
        let (controller, processor) = if self.source.offline {
            LightingItemPlayer::offline()
        } else {
            LightingItemPlayer::new()
        };
        let follower = Follower::new(controller, self.rate, self.hz, self.source.clone());
        (Box::new(processor), Box::new(follower))
    }
}

/// Follows one track's lighting items: every change built on the control
/// side and handed to the tick (by the leader of the tracks; see
/// [`LightingSource`]).
pub struct Follower {
    core: Arc<Core>,
    source: LightingSource,
}

impl Follower {
    #[must_use]
    pub fn new(controller: LightingItemPlayerController, rate: SampleRate, hz: u32, source: LightingSource) -> Follower {
        let core = Arc::new(Core {
            controller: Mutex::new(controller),
            rate,
            hz,
            track: Mutex::new(None),
            built: std::sync::atomic::AtomicBool::new(false),
            memory: std::sync::atomic::AtomicUsize::new(0),
        });
        source.lock().players.push(Arc::downgrade(&core));
        Follower { core, source }
    }

    /// The timeline frame last shown, and DMX events sent late, ever.
    #[must_use]
    pub fn measures(&self) -> (u64, u64) {
        let controller = self.core.controller.lock().unwrap_or_else(PoisonError::into_inner);
        (controller.frame(), controller.late())
    }
}

impl ItemPlayer for Follower {
    fn follow(&self, items: &[&Item], song: &Song<'_>) {
        self.source.follow(&self.core, items, song.tempo);
    }
}

#[cfg(test)]
mod tests;
