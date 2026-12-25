//! Lighting items evaluated live: each DMX frame worked out when it's due,
//! from the items as they are now and the time, allocating nothing.
//!
//! The same rules as the items' oracle (`items::frame`): what each clip
//! contributes at the frame's time (`lighting_item::LightingItem::visit`,
//! the walk the view's `contributions` is made of), played through the cue
//! engine, levelled, blended in stacking order and encoded. What time
//! doesn't change is worked out when the lights are built, on the control
//! side: every clip's content as a cue player that has taken it (a cue of
//! the show's lists, a look, an effect with its parameters, a preset on its
//! target), prepared against the rig, and who the clip plays on. A frame
//! puts each playing clip's player at the time its content has been
//! playing (`CuePlayer::set_elapsed`) and reads it in the arena.
//!
//! An item's palettes sets and looks played as written are its **cue
//! stack** (`LightingItem::takes`): one cue per take, played as a cue list
//! is on the timeline (`live::Lights`): the player as play-through leaves
//! it once each take has landed, worked out when the lights are built, put
//! at the frame's time. So what a take doesn't touch tracks, a fixture
//! dark until a later take moves in black, and an effect riding on a
//! palette rides on what the stack shows, as the cue list's did.

use std::sync::Arc;

use dmx_encode::{CHANNELS, encode_in};
use fixture::{Attribute, ChanId};
use item::{Item, ItemId};
use light_arena::{Alloc, Arena, GlobalMap, List, Map};
use light_colour::Ref;
use light_show::recipe::RecipeApply;
use light_show::{Cue, CuePlayer, CueValue, Recipe, RecipeRef, Show, SpeedMasters, TriggerBus};
use lighting_item::{Blend, ClipContent, ClipId, ContributionRef, LightingItem, PresetKind};
use tempo_map::TempoMap;
use time::{SampleRate, Seconds};

use crate::items::Lists;
use crate::list::bars_at;
use crate::live::{Frame, seconds_of};
use crate::per_frame::{PerFrameAt, PerFrameClip, PerFrameFixture, Playing};
use crate::stage::{Stage, default_speeds};

/// One clip's content, taken and prepared.
#[derive(Clone)]
struct Prepared {
    /// Which item (its index in the lights' items) and the clips it came
    /// through.
    item: usize,
    path: Vec<ClipId>,
    player: CuePlayer,
    /// Who it plays on, sorted, when its lane names someone.
    on: Option<Vec<ChanId>>,
    /// When it starts, on the show clock: its one-shot effects count from
    /// there. `None` inside a nested item.
    #[expect(dead_code, reason = "set where a clip is prepared; nothing reads it yet")]
    taken: Option<f32>,
    /// An effect that only moves relatively ([`crate::items::moves_relatively`]):
    /// its pan and tilt are offsets from the rest, added over the frame's.
    relative: bool,
    /// An effect played over what the layers below show (`items::modulates`).
    modulates: bool,
    /// An effect that plays per frame ([`crate::per_frame`]): what it
    /// lights, played by the stage's runtime instead of `player`.
    per_frame: Option<Arc<PerFrameClip>>,
    /// How far on it is of where its speed alone has it, on the desk.
    ahead: Ahead,
}

/// Where an effect on the desk is when its speed has been moved while it
/// plays: on from where it was, not leapt to where the new speed would have
/// had it since the song's start.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Ahead {
    /// The speed it last played at.
    speed: Option<f64>,
    /// Beats of its loop, and of its content.
    looped: f64,
    content: f64,
}

impl Ahead {
    /// Playing at `speed`, `beats` into the song and `played` into its clip.
    /// At half time, normal, double time it's on the beat, wherever it was.
    fn at(&mut self, speed: f64, beats: f64, played: f64) {
        let was = self.speed.replace(speed).unwrap_or(speed);
        if speed <= 0.0 || speed.log2().fract() == 0.0 {
            (self.looped, self.content) = (0.0, 0.0);
        } else {
            self.looped += beats * (was - speed);
            self.content += played * (was - speed);
        }
    }
}

/// The show-clock time of `seconds`.
fn take_time(seconds: f64) -> f32 {
    #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
    let taken = seconds as f32;
    taken
}

/// One item's cue stack, its takes landed.
#[derive(Clone)]
struct Stack {
    /// The clips that play in it, each its item's (by index in the lights'
    /// items) and its own id, sorted.
    clips: Vec<(usize, ClipId)>,
    /// Each take's start on the timeline, in seconds, and its crossfade,
    /// in seconds.
    starts: Vec<f64>,
    fades: Vec<f32>,
    /// The player as play-through leaves it once each take has landed,
    /// by take.
    landed: Vec<CuePlayer>,
    /// The player just after each take that crossfades, before it has
    /// landed (put at the time since the take each frame), by take.
    fading: Vec<Option<CuePlayer>>,
    /// The frame each take first showed on in the play-through, by take
    /// (`None`: a take passed over in the frame it came in).
    landed_at: Vec<Option<u64>>,
}

/// What a build's cue stack was played through to, for the next build
/// after an edit to resume from ([`ItemLights::played`]): a take's
/// landing depends on the cues up to it and [`light_show::cue::LOOK_AHEAD`]
/// after it, so the takes before what an edit changed are as they were.
#[derive(Clone, Default)]
pub struct Played(Option<Arc<PlayedStack>>);

/// A stack as built: its players before any frame was read through them.
struct PlayedStack {
    rate: SampleRate,
    hz: u32,
    start: f64,
    landed: Vec<CuePlayer>,
    fading: Vec<Option<CuePlayer>>,
    landed_at: Vec<Option<u64>>,
}

impl Played {
    fn of(stacks: &[Stack], (rate, hz, start): (SampleRate, u32, f64)) -> Played {
        Played(stacks.first().map(|stack| {
            Arc::new(PlayedStack {
                rate,
                hz,
                start,
                landed: stack.landed.clone(),
                fading: stack.fading.clone(),
                landed_at: stack.landed_at.clone(),
            })
        }))
    }
}

/// A live desk overlay prepared on the control side and swapped lock-free into
/// a running [`ItemLights`] via [`crate::tick::Control::publish_hand`] without
/// rebuilding the programmed show.
#[derive(Clone)]
pub struct DeskOverlay {
    /// How the show is seen under it (`playback::Live`'s `over_show` and
    /// `manual`), and over how many seconds it crossfades back in from by
    /// hand (a hold let go cuts back to it).
    show: ShowAs,
    resync: f32,
    item: Option<(Item, LightingItem)>,
    clips: Vec<Prepared>,
    triggers: TriggerBus,
    has_triggers: bool,
    per_frame: Option<Playing>,
}

impl Default for DeskOverlay {
    fn default() -> Self {
        Self {
            show: ShowAs::Seen,
            resync: 0.0,
            item: None,
            clips: Vec::new(),
            triggers: TriggerBus::new(Vec::new()),
            has_triggers: false,
            per_frame: None,
        }
    }
}

/// What plays `clips`' per-frame effects on `stage`; none when none has one.
fn per_frame_playing(stage: &Stage, clips: &[Prepared]) -> Option<Playing> {
    let effects = stage.per_frame.clone()?;
    let playing: Arc<[Arc<PerFrameClip>]> = clips.iter().filter_map(|clip| clip.per_frame.clone()).collect();
    (!playing.is_empty()).then(|| Playing::new(effects, playing, stage.music.as_deref()))
}

/// Prepare a single desk item (from `desk_items::item`) as a lock-free
/// [`DeskOverlay`] against `stage`, `lists`, `tempo`, and the show's `start`
/// time. `None` returns an empty overlay immediately.
#[must_use]
pub fn prepare_overlay(stage: &Arc<Stage>, lists: &Lists, item: Option<Item>, tempo: &TempoMap, start: f64) -> DeskOverlay {
    let Some(item) = item else {
        return DeskOverlay::default();
    };
    let Some(read) = LightingItem::from_data(&item.data).map(|read| stage.looks_named(read)) else {
        return DeskOverlay::default();
    };
    let slice = [(item, read)];
    let clips = prepare(stage, lists, &slice, tempo, start);
    let has_one_shot = slice[0].1.clips.values().any(|clip| {
        !clip.muted
            && matches!(&clip.content, ClipContent::Effect { effect, .. } if stage.profile.effects.get(effect).is_some_and(|s| s.timing.once))
    });
    let triggers = if has_one_shot {
        let song = crate::list::song_tempo(tempo);
        hits(stage, &slice, tempo, &song)
    } else {
        TriggerBus::new(Vec::new())
    };
    let per_frame = per_frame_playing(stage, &clips);
    let [entry] = slice;
    DeskOverlay {
        show: ShowAs::Seen,
        resync: 0.0,
        item: Some(entry),
        clips,
        triggers,
        has_triggers: has_one_shot,
        per_frame,
    }
}

impl DeskOverlay {
    /// This overlay with the show seen `how` under it, crossfading back in
    /// over `resync` seconds when it's seen again.
    #[must_use]
    pub fn showing(mut self, how: ShowAs, resync: f32) -> DeskOverlay {
        self.show = how;
        self.resync = resync;
        self
    }

    /// Its effects that `was` played too go on from where they were there,
    /// whatever their speed is now ([`Ahead`]). Allocates nothing.
    fn plays_on_from(&mut self, was: &DeskOverlay) {
        let (Some((_, new)), Some((_, old))) = (&self.item, &was.item) else {
            return;
        };
        for clip in &mut self.clips {
            // By its column: a press beside it numbers the clips again.
            let Some((id, inside)) = clip.path.split_first() else { continue };
            let Some(plays) = new.clip(*id) else { continue };
            for before in was.clips.iter().filter(|before| before.ahead.speed.is_some()) {
                let Some((id, within)) = before.path.split_first() else { continue };
                let Some(played) = old.clip(*id).filter(|played| within == inside && played.lane == plays.lane) else {
                    continue;
                };
                if played.content == plays.content {
                    clip.ahead = before.ahead;
                    // Taken again, its own content is at its start.
                    if played.start != plays.start {
                        clip.ahead.content = 0.0;
                    }
                }
            }
        }
    }
}

/// How the programmed show is seen under the desk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShowAs {
    /// Played, the desk's over it.
    #[default]
    Seen,
    /// Out of the lights: the desk's alone (a hold over the show).
    Hidden,
    /// Held where it was when it stopped being seen (the lights by hand).
    Held,
}

/// How the show is seen now, in the frames: what [`ShowAs`] asks, as it
/// has come about. The show is evaluated on underneath either way (its cue
/// stack, its clock), so seen again it's where it would have been.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Shown {
    #[default]
    All,
    /// The desk's alone.
    Only,
    /// The show held where it was (`at`, the playhead of the first frame
    /// held), the desk's played over it as time goes on.
    Held { at: Option<Seconds> },
    /// Crossfading back to the show from the frame sent before
    /// (`ItemLights::from`), `done` frames of `frames` so far: counted, so a
    /// loop or the next song goes on with it.
    Returning { done: u64, frames: u64 },
}

/// What a frame reads and changes, besides its working memory.
#[derive(Clone)]
struct State {
    stage: Arc<Stage>,
    defaults: GlobalMap<(ChanId, Attribute), f32>,
    tempo: TempoMap,
    /// The tempo map as the cue engine counts beats with it.
    song: song_map::TempoMap,
    rate: SampleRate,
    hz: u32,
    speeds: SpeedMasters,
    /// The lighting items, each read.
    items: Vec<(Item, LightingItem)>,
    /// Indices into `items` that have at least one prepared clip, stack clip,
    /// or nested item reference: pure drum-hit items (whose hits live in
    /// `triggers`) are skipped on every frame.
    playable_items: Vec<usize>,
    /// A cue taken by hand (GO, back, go to), over every clip.
    hand: Option<HandTake>,
    /// Every clip that can play, by item and path.
    clips: Vec<Prepared>,
    /// Each item's cue stack, by item.
    stacks: Vec<Stack>,
    /// The hit clips, each a trigger at its clip's start: old Studio's
    /// trigger bus, advanced frame by frame with the playhead.
    triggers: TriggerBus,
    /// Where the show's own time starts on the timeline
    /// (`items::show_start`): every clip, take and hit plays on the
    /// seconds since.
    start: f64,
    /// The frame evaluated last, to tell a jump from play, and its time.
    last_k: Option<u64>,
    last_at: Seconds,
    silent: bool,
    /// The per-frame effects' player, when a clip plays one.
    per_frame: Option<Playing>,
    /// The live desk overlay, swapped lock-free on busk presses without
    /// rebuilding the show.
    overlay: DeskOverlay,
    /// How the show is seen now.
    shown: Shown,
}

/// How far back frames already worked out are worked out again, for a press.
const AHEAD: u64 = 8;

/// How far before a jump's frame the hits are replayed, in frames: a hit
/// fired then may still ring (`live::HIT_TAIL`'s reasoning).
const HIT_TAIL: u64 = 80;

/// A track's lighting items as they play now, and the memory to evaluate
/// them in.
pub struct ItemLights {
    state: State,
    /// The safety stage, last before encoding, when one is set
    /// ([`ItemLights::with_safety`]): its rules and its memory.
    safety: Option<(light_safety::SafetyRules, light_safety_engine::SafetyState)>,
    /// What the safety stage did to the last frame.
    reading: light_safety_engine::SafetyReading,
    /// The strobe ceiling again over the encoded dimmer bytes, per universe
    /// slot: a fixture patched lamp by lamp has one dimmer byte for all its
    /// records (the highest), which can flash though each record doesn't.
    byte_safety: Vec<(usize, Vec<usize>, light_safety_engine::SafetyState)>,
    /// Where each head with movement limits is on the wire: what a
    /// crossfade leaves alone.
    limited: Vec<LimitedHead>,
    /// The channels that step, a shutter's and a wheel's, as a universe's
    /// slot and a byte: a crossfade leaves them alone.
    steps: Vec<(usize, usize)>,
    /// Each aim in two bytes, as a universe's slot, its coarse and its fine
    /// one: a crossfade mixes them as the one number they are.
    wide: Vec<(usize, usize, usize)>,
    arena: Arena,
    frame: Frame,
    /// What a crossfade back to the show starts from: the frame sent
    /// before it began (made room for off the audio thread).
    from: Frame,
    /// The engine sample the next frame shows, when the tick said.
    shows: Option<u64>,
    /// Where the lights that play next find what the safety stage remembers
    /// ([`ItemLights::with_wire`]).
    wire: Option<Wire>,
    /// Frames it still looks there: it began with nothing remembered.
    looking: u32,
    /// What it found, copied: freed with these lights, not in a frame.
    found: Option<light_safety_engine::SafetyState>,
}

/// What the safety stage remembers of what's on the wire, between lights on
/// different tracks: a song's on one, the next song's on another. The one
/// that stops playing leaves it, the one that starts takes it, or its heads
/// would turn at any speed from nobody knows where.
pub type Wire = Arc<std::sync::Mutex<Option<light_safety_engine::SafetyState>>>;

/// Lights let go of while they play (their track's player gone) leave what
/// they remember.
impl Drop for ItemLights {
    fn drop(&mut self) {
        if self.state.last_k.is_some() {
            self.leave();
        }
    }
}

/// A head with movement limits at one of its addresses.
#[derive(Clone)]
struct LimitedHead {
    chan: ChanId,
    /// The frame's slot of its universe, and its channels there.
    slot: usize,
    channels: std::ops::Range<usize>,
    /// Those that aim it.
    aim: Vec<usize>,
}

/// A copy (a setlist song's lights built ahead, offered each time the song
/// comes in, kept for the next): everything as it is, with an arena of its
/// own as big (it's a frame's scratch, emptied every frame).
impl Clone for ItemLights {
    fn clone(&self) -> ItemLights {
        ItemLights {
            state: self.state.clone(),
            safety: self.safety.clone(),
            reading: self.reading,
            byte_safety: self.byte_safety.clone(),
            limited: self.limited.clone(),
            steps: self.steps.clone(),
            wide: self.wide.clone(),
            arena: Arena::with_capacity(self.arena.allocated_bytes()),
            frame: self.frame.clone(),
            from: self.from.clone(),
            shows: None,
            wire: self.wire.clone(),
            looking: self.looking,
            found: None,
        }
    }
}

/// A cue of the show taken by hand, played on wall time over the items
/// (the `show` contract's "hand and timeline": it takes over what it sets,
/// a dimmer is the higher of it and what's under it).
#[derive(Clone)]
struct HandTake {
    cue: (show::CueListId, show::CueId),
    player: CuePlayer,
    /// Seconds since it was taken, on wall time.
    elapsed: f32,
    /// Not shown yet: its time starts at its first frame.
    fresh: bool,
}

/// A cue taken by hand, as [`PlayingItems`] plays it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TakenCue {
    pub list: show::CueListId,
    pub cue: show::CueId,
    /// The cue of the same list a hand had taken before: what it fades from.
    pub from: Option<show::CueId>,
}

impl HandTake {
    /// `taken` as its list has it: with what tracks into it from the cues
    /// before, fading from the one taken before (landed), or from what's
    /// under it. None when it's in no list.
    fn of(taken: TakenCue, lists: &Lists, show: &Show<'_>) -> Option<HandTake> {
        let cues = lists.get(&taken.list)?;
        let place = |cue| cues.iter().position(|(id, _)| *id == cue);
        let at = place(taken.cue)?;
        // By hand each is a take of its own, wherever in the song it sits.
        let by_hand = |cue: &light_show::Cue| light_show::Cue {
            at: None,
            resolved: None,
            trig: light_show::cue::Trig::Go,
            ..cue.clone()
        };
        let mut player = CuePlayer::new(cues.iter().map(|(_, cue)| by_hand(cue)).collect());
        if let Some(from) = taken.from.and_then(place) {
            player.jump_to_end_of(from, show);
            player.pin();
        }
        player.load(at);
        player.go(show);
        player.prepare(show);
        Some(HandTake {
            cue: (taken.list, taken.cue),
            player,
            elapsed: 0.0,
            fresh: true,
        })
    }

    /// Its fade still runs, or hasn't begun.
    fn fading(&self) -> bool {
        self.fresh || self.elapsed < self.player.fade_secs()
    }
}

/// What [`ItemLights::build`] plays.
pub struct PlayingItems<'s> {
    pub stage: Arc<Stage>,
    /// The show's cue lists, for clips that play a cue.
    pub lists: &'s Lists,
    /// The items (of any kind: the lighting ones play).
    pub items: &'s [Item],
    pub tempo: &'s TempoMap,
    pub rate: SampleRate,
    pub hz: u32,
    /// The cue taken by hand, if one is: played over the items.
    pub hand: Option<TakenCue>,
}

/// What a contribution found in a frame plays from.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    /// A prepared clip, by index.
    Clip(usize),
    /// An item's cue stack, by index.
    Stack(usize),
    /// A prepared clip from the live desk overlay, by index.
    Overlay(usize),
}

/// One contribution found in a frame: what it plays from, where in its
/// content it is, and how it stacks.
#[derive(Clone, Copy)]
struct Found {
    clip: Source,
    at: f64,
    played: f64,
    speed: f64,
    level: f64,
    /// Its fades alone: how far it has crossfaded from what's under it.
    fade: f64,
    blend: Blend,
    priority: u8,
}

impl ItemLights {
    /// Build on the control side: every clip's content taken and prepared,
    /// the rest values, and an arena as big as the items' frames need
    /// (found by evaluating a spread of them here, on a copy).
    #[must_use]
    pub fn build(playing: &PlayingItems<'_>) -> ItemLights {
        ItemLights::make(playing, Some((0, &[])), None)
    }

    /// [`ItemLights::build`] with the working memory the build before
    /// needed (`at_least`, [`ItemLights::working_memory`]): a rebuild after
    /// an edit sizes it from a few frames and never below what the show
    /// has needed, so a player rebuilding on every edit doesn't evaluate a
    /// spread of the whole show each time (#1149: a press placed took
    /// seconds on Room 138).
    #[must_use]
    pub fn rebuild(playing: &PlayingItems<'_>, at_least: usize) -> ItemLights {
        ItemLights::make(playing, Some((at_least, &[])), None)
    }

    /// [`ItemLights::rebuild`] after an edit to items alone: its working
    /// memory sized from frames inside `spans` only (the edited items'
    /// stretches, before and after, in seconds: the only frames whose need
    /// it can change), each widened by a second, 16 frames a span (about as
    /// close as 256 through a whole show), never below `at_least`.
    /// The sizing over the whole show was most of an edit (0.6 of 0.8 s on
    /// a 275-item light show).
    ///
    /// Its cue stack resumed from `before` (what the build before played,
    /// [`ItemLights::played`]) at the last take the edit can't have
    /// changed, and played on from there: the takes after it are all that
    /// is worked out again. With what it played, for the next.
    #[must_use]
    pub fn rebuild_around(playing: &PlayingItems<'_>, at_least: usize, spans: &[(f64, f64)], before: &Played) -> (ItemLights, Played) {
        let lights = ItemLights::make(playing, Some((at_least, spans)), before.0.as_deref());
        let played = Played::of(&lights.state.stacks, (playing.rate, playing.hz, lights.state.start));
        (lights, played)
    }

    /// What this build's cue stack played through to, for
    /// [`ItemLights::rebuild_around`] to resume from: taken straight after
    /// it's built, before any frame is read through it.
    #[must_use]
    pub fn played(&self) -> Played {
        Played::of(&self.state.stacks, (self.state.rate, self.state.hz, self.state.start))
    }

    /// Attach a prepared live desk overlay to these lights before handing them
    /// to the tick.
    #[must_use]
    pub fn with_overlay(mut self, overlay: DeskOverlay) -> ItemLights {
        self.state.overlay = overlay;
        self
    }

    /// The show's timeline start time in seconds (`items::show_start`), needed
    /// to prepare a matching [`DeskOverlay`].
    #[must_use]
    pub fn start(&self) -> f64 {
        self.state.start
    }

    /// The working memory this build sized (what [`ItemLights::rebuild`]
    /// takes next).
    #[must_use]
    pub fn working_memory(&self) -> usize {
        self.arena.allocated_bytes()
    }

    /// [`ItemLights::build`] for a caller that isn't real-time (a picture
    /// worked out off the window thread): its working memory starts small
    /// and grows as frames need, so building doesn't first evaluate a
    /// spread of the show's frames to size it (most of `build`'s time on a
    /// whole show: about 2,000 frames).
    #[must_use]
    pub fn build_growing(playing: &PlayingItems<'_>) -> ItemLights {
        ItemLights::make(playing, None, None)
    }

    /// `sized`: the working memory sized for the real-time thread, at least
    /// this, from frames in these spans (none: spread through the show);
    /// `None`: grown as frames need.
    /// `before`: what the build before played, to resume its cue stack from.
    fn make(playing: &PlayingItems<'_>, sized: Option<(usize, &[(f64, f64)])>, before: Option<&PlayedStack>) -> ItemLights {
        let PlayingItems {
            stage,
            lists,
            items,
            tempo,
            rate,
            hz,
            hand,
        } = playing;
        let items: Vec<(Item, LightingItem)> = items
            .iter()
            .filter(|item| item.kind == lighting_item::KIND)
            .filter_map(|item| LightingItem::from_data(&item.data).map(|read| (item.clone(), stage.looks_named(read))))
            .collect();
        let song = crate::list::song_tempo(tempo);
        let start = crate::items::show_start(items.iter().map(|(item, _)| item));
        let clips = prepare(stage, lists, &items, tempo, start);
        let stacks = stacks(stage, &items, tempo, &song, (*rate, *hz, start), before);
        let triggers = hits(stage, &items, tempo, &song);
        let hand = hand.and_then(|taken| {
            #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
            let bpm = tempo.tempo_at(Seconds(0.0)) as f32;
            let mut speeds = default_speeds();
            speeds.insert("Song".to_string(), bpm);
            let show = stage.show(&speeds);
            HandTake::of(taken, lists, &show)
        });
        let end = items.iter().map(|(item, _)| item.end()).fold(0.0, f64::max);
        let per_frame = per_frame_playing(stage, &clips);
        let playable_items: Vec<usize> = (0..items.len())
            .filter(|&index| {
                clips.iter().any(|c| c.item == index)
                    || stacks.iter().any(|s| s.clips.iter().any(|(i, _)| *i == index))
                    || items[index].1.clips.values().any(|c| matches!(c.content, ClipContent::Item { .. }))
            })
            .collect();
        let state = State {
            stage: stage.clone(),
            defaults: GlobalMap::collect(stage.defaults.iter().map(|(k, v)| (k.clone(), *v))),
            tempo: (*tempo).clone(),
            song,
            rate: *rate,
            hz: *hz,
            speeds: default_speeds(),
            items,
            playable_items,
            clips,
            stacks,
            hand,
            triggers,
            start,
            last_k: None,
            last_at: Seconds(0.0),
            silent: false,
            per_frame,
            overlay: DeskOverlay::default(),
            shown: Shown::All,
        };
        let frame = Frame::new(&stage.table.universes());
        let mut trial = ItemLights {
            safety: None,
            byte_safety: Vec::new(),
            limited: Vec::new(),
            steps: Vec::new(),
            wide: Vec::new(),
            reading: light_safety_engine::SafetyReading::default(),
            state,
            arena: Arena::new(),
            from: frame.clone(),
            frame,
            shows: None,
            wire: None,
            looking: 0,
            found: None,
        };
        let Some((at_least, spans)) = sized else {
            // Off the audio thread: its working memory grows as frames need.
            return trial;
        };
        // The most a frame needs, from 256 frames spread through the show
        // or 16 through each span edited (twice that, and never less than
        // the build before needed). Sized directly on `trial` without cloning
        // the entire show's players or recompiling Luau effects, then reset.
        let frames = crate::list::frames_for(end, *rate, *hz) + 1;
        let mut most = at_least / 2;
        if spans.is_empty() {
            let stride = (frames / 256).max(4);
            for k in (0..frames).step_by(usize::try_from(stride).unwrap_or(4)) {
                trial.evaluate(k);
                most = most.max(trial.arena.allocated_bytes());
            }
        }
        for (start, stop) in spans {
            let from = crate::list::frames_for((start - 1.0).max(0.0), *rate, *hz);
            let until = crate::list::frames_for(stop + 1.0, *rate, *hz).min(frames);
            let stride = ((until.saturating_sub(from)) / 16).max(1);
            for k in (from..until).step_by(usize::try_from(stride).unwrap_or(1)) {
                trial.evaluate(k);
                most = most.max(trial.arena.allocated_bytes());
            }
        }
        trial.state.last_k = None;
        if let Some(hand) = trial.state.hand.as_mut() {
            (hand.elapsed, hand.fresh) = (0.0, true);
        }
        let target_cap = most.saturating_mul(2).max(1 << 20);
        if trial.arena.allocated_bytes() < target_cap {
            trial.arena = Arena::with_capacity(target_cap);
        } else {
            trial.arena.reset();
        }
        trial
    }

    /// Lights that send nothing at all: a track whose items another
    /// track's player plays.
    #[must_use]
    pub fn silent(stage: Arc<Stage>, rate: SampleRate, hz: u32) -> ItemLights {
        let state = State {
            stage,
            defaults: GlobalMap::collect([]),
            tempo: TempoMap::constant(120.0, tempo_map::TimeSignature::COMMON),
            song: song_map::TempoMap::default(),
            rate,
            hz,
            speeds: default_speeds(),
            items: Vec::new(),
            playable_items: Vec::new(),
            clips: Vec::new(),
            stacks: Vec::new(),
            hand: None,
            triggers: TriggerBus::new(Vec::new()),
            start: 0.0,
            last_k: None,
            last_at: Seconds(0.0),
            silent: true,
            per_frame: None,
            overlay: DeskOverlay::default(),
            shown: Shown::All,
        };
        ItemLights {
            safety: None,
            byte_safety: Vec::new(),
            limited: Vec::new(),
            steps: Vec::new(),
            wide: Vec::new(),
            reading: light_safety_engine::SafetyReading::default(),
            state,
            arena: Arena::new(),
            frame: Frame::new(&[]),
            from: Frame::new(&[]),
            shows: None,
            wire: None,
            looking: 0,
            found: None,
        }
    }

    /// These lights with a safety stage: every frame clamped by `rules`
    /// (the strobe ceiling, protected fixtures, where moving heads may
    /// point, panic) before it's encoded.
    /// Built on the control side; a frame allocates nothing.
    #[must_use]
    pub fn with_safety(mut self, rules: &light_safety::SafetyRules) -> ItemLights {
        let stage = self.state.stage.clone();
        let resolve =
            |selection: &patch::Selection| light_patch::selection::resolve_with(selection, &stage.groups, &stage.rig, &stage.roles);
        let heads = stage.table.iter().filter_map(|(chan, patched)| {
            // Half a step of a channel with no fine one beside it, degrees.
            let step = |coarse, fine, travel: f64| match (patched.map.offset_of(&coarse), patched.map.offset_of(&fine)) {
                (None, _) => None,
                (Some(_), Some(_)) => Some(0.0),
                (Some(_), None) => Some(travel / 255.0 / 2.0),
            };
            let pan = step(Attribute::Pan, Attribute::PanFine, 2.0 * f64::from(light_safety::PAN_REACH_DEG));
            let tilt = step(Attribute::Tilt, Attribute::TiltFine, 2.0 * f64::from(light_safety::TILT_REACH_DEG));
            (pan.is_some() || tilt.is_some()).then(|| {
                let rounding_deg = pan.unwrap_or(0.0) + tilt.unwrap_or(0.0);
                let darkens = darkens(patched, stage.defaults.get(&(chan, Attribute::Strobe)).copied());
                (
                    chan,
                    light_safety_engine::movement::Head {
                        placement: stage.rig.placement(chan),
                        rounding_deg,
                        darkens,
                    },
                )
            })
        });
        let state = light_safety_engine::SafetyState::for_rules(rules, stage.table.iter().map(|(chan, _)| chan), resolve)
            .with_movement(rules, heads, resolve)
            .with_shutters(stage.table.iter().filter_map(|(chan, patched)| {
                let open = stage.defaults.get(&(chan, Attribute::Strobe)).copied();
                Some((chan, shutter(patched, open)?))
            }))
            .taking_back();
        let slot_of = |universe: u16| self.frame.numbers.iter().position(|n| *n == universe && universe != 0);
        self.limited = state
            .limited()
            .filter_map(|chan| Some((chan, stage.table.by_chan(chan)?)))
            .flat_map(|(chan, patched)| {
                patched.addresses().filter_map(move |address| {
                    let start = usize::from(address.start_channel.saturating_sub(1));
                    let aims = |attribute: &Attribute| {
                        matches!(
                            attribute,
                            Attribute::Pan | Attribute::PanFine | Attribute::Tilt | Attribute::TiltFine
                        )
                    };
                    Some(LimitedHead {
                        chan,
                        slot: slot_of(address.universe)?,
                        channels: start.min(CHANNELS)..(start + usize::from(patched.map.footprint)).min(CHANNELS),
                        aim: patched
                            .map
                            .channels
                            .iter()
                            .filter(|(_, a)| aims(a))
                            .map(|(o, _)| start + usize::from(*o))
                            .filter(|at| *at < CHANNELS)
                            .collect(),
                    })
                })
            })
            .collect();
        self.steps = stage
            .table
            .iter()
            .flat_map(|(_, patched)| {
                let stepped = |a: &Attribute| matches!(a, Attribute::Strobe | Attribute::ColorWheel { .. } | Attribute::GoboWheel { .. });
                let offsets = patched.map.channels.iter().filter(move |(_, a)| stepped(a));
                offsets.flat_map(move |(offset, _)| {
                    patched
                        .addresses()
                        .map(move |a| (a.universe, usize::from(a.start_channel.saturating_sub(1).saturating_add(*offset))))
                })
            })
            .filter_map(|(universe, at)| Some((slot_of(universe)?, at)).filter(|_| at < CHANNELS))
            .collect();
        let slots = &self.frame.numbers;
        self.wide = stage
            .table
            .iter()
            .flat_map(|(_, patched)| {
                [(Attribute::Pan, Attribute::PanFine), (Attribute::Tilt, Attribute::TiltFine)]
                    .into_iter()
                    .filter_map(move |(coarse, fine)| Some((patched.map.offset_of(&coarse)?, patched.map.offset_of(&fine)?)))
                    .flat_map(move |(coarse, fine)| {
                        patched.addresses().filter_map(move |a| {
                            let slot = slots.iter().position(|n| *n == a.universe && a.universe != 0)?;
                            let at = |offset: u16| usize::from(a.start_channel.saturating_sub(1).saturating_add(offset));
                            Some((slot, at(coarse), at(fine))).filter(|(_, coarse, fine)| *coarse < CHANNELS && *fine < CHANNELS)
                        })
                    })
            })
            .collect();
        self.safety = Some((rules.clone(), state));
        let mut dimmers: std::collections::BTreeMap<usize, Vec<usize>> = std::collections::BTreeMap::new();
        for (_, patched) in stage.table.iter() {
            for (offset, attribute) in &patched.map.channels {
                if *attribute != Attribute::Dimmer {
                    continue;
                }
                for address in patched.addresses() {
                    if let Some(slot) = self
                        .frame
                        .numbers
                        .iter()
                        .position(|n| *n == address.universe && address.universe != 0)
                    {
                        dimmers
                            .entry(slot)
                            .or_default()
                            .push(usize::from(address.start_channel.saturating_sub(1).saturating_add(*offset)));
                    }
                }
            }
        }
        self.byte_safety = dimmers
            .into_iter()
            .map(|(slot, mut at)| {
                at.sort_unstable();
                at.dedup();
                let state = light_safety_engine::SafetyState::for_channels(at.len()).taking_back();
                (slot, at, state)
            })
            .collect();
        self
    }

    /// These lights go on from what the ones before them on `wire` sent, and
    /// leave there what they sent.
    #[must_use]
    pub fn with_wire(mut self, wire: Wire) -> ItemLights {
        self.wire = Some(wire);
        self.looking = self.state.hz;
        self
    }

    /// Leave what the safety stage remembers for the lights that play next.
    fn leave(&mut self) {
        if let (Some(wire), Some((_, state))) = (self.wire.take(), self.safety.as_mut()) {
            let mut left = wire.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            // What was there before is freed with these lights.
            let spent = left.replace(std::mem::take(state));
            *state = spent.unwrap_or_default();
        }
    }

    /// Take what the lights before left, once it's there. Allocates nothing.
    fn look(&mut self) {
        if self.looking == 0 {
            return;
        }
        self.looking -= 1;
        let (Some(wire), Some((_, state))) = (&self.wire, self.safety.as_mut()) else {
            return;
        };
        if let Ok(mut left) = wire.try_lock()
            && let Some(old) = left.take()
        {
            state.carry_from(&old, Some);
            self.found = Some(old);
            self.looking = 0;
        }
    }

    /// What the safety stage did to the last frame evaluated.
    #[must_use]
    pub fn safety_reading(&self) -> light_safety_engine::SafetyReading {
        self.reading
    }

    /// The arena's room, in bytes.
    #[must_use]
    pub fn room(&self) -> usize {
        self.arena.allocated_bytes()
    }

    /// Work out timeline frame `k` (its state at the last sample of its
    /// span). Allocates nothing.
    pub fn evaluate(&mut self, k: u64) -> &Frame {
        self.evaluate_with(k, 0.0)
    }

    /// [`ItemLights::evaluate`], a hand take run on by `wall_dt` seconds of
    /// wall time first (its fades go on while the transport stands still).
    pub fn evaluate_with(&mut self, k: u64, wall_dt: f32) -> &Frame {
        let at = seconds_of(k, self.state.rate, self.state.hz);
        self.evaluate_at(k, at, wall_dt)
    }

    /// Frame `k` of a run worked out at the timeline time `at` instead of
    /// the time its last sample is (a frame-golden harness's exact
    /// instants: `light-frames`). `k` only tells play (the next frame)
    /// from a jump. Allocates nothing.
    pub fn evaluate_at(&mut self, k: u64, at: Seconds, wall_dt: f32) -> &Frame {
        if self.state.silent {
            return &self.frame;
        }
        self.look();
        let shows = self.shows.take();
        let rate = self.state.rate.hz();
        let again = self.state.last_k == Some(k);
        let jumped = self.state.last_k.is_none_or(|last| last + 1 != k) && !again;
        let last_k = self.state.last_k;
        self.state.last_k = Some(k);
        let since_last = at.0 - self.state.last_at.0;
        self.state.last_at = at;
        if jumped {
            self.state.replay_hits(k, &mut self.arena);
        }
        self.arena.reset();
        // How the show is seen, as the overlay asks: hidden or held at
        // once; seen again, crossfaded from the frame sent last.
        self.state.shown = match (self.state.shown, self.state.overlay.show) {
            (_, ShowAs::Hidden) => Shown::Only,
            (held @ Shown::Held { .. }, ShowAs::Held) => held,
            (_, ShowAs::Held) => Shown::Held { at: None },
            // A hold over the show let go: the show at once, exactly.
            (Shown::Only, ShowAs::Seen) => Shown::All,
            // Resynced from by hand: crossfaded back in.
            (Shown::Held { .. }, ShowAs::Seen) => {
                #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a fade's frames")]
                let frames = (f64::from(self.state.overlay.resync.max(0.0)) * f64::from(self.state.hz)).round() as u64;
                if frames == 0 || self.from.numbers != self.frame.numbers {
                    Shown::All
                } else {
                    self.from.levels.copy_from_slice(&self.frame.levels[..]);
                    Shown::Returning { done: 0, frames }
                }
            }
            (Shown::Returning { done, frames }, ShowAs::Seen) => {
                let done = match last_k {
                    Some(last) if k >= last && k - last <= frames => done + (k - last),
                    // Frames worked out ahead, worked out again.
                    Some(last) if k < last && last - k <= AHEAD => done.saturating_sub(last - k),
                    _ => done + 1,
                };
                if done < frames {
                    Shown::Returning { done, frames }
                } else {
                    Shown::All
                }
            }
            (_, ShowAs::Seen) => Shown::All,
        };
        // How much of the show is seen (0: none), where it's held, and how
        // far a crossfade back to it is.
        let (seen, held_at, crossfade) = match &mut self.state.shown {
            Shown::All => (true, None, None),
            Shown::Only => (false, None, None),
            Shown::Held { at: held } => (true, Some(*held.get_or_insert(at)), None),
            #[expect(clippy::cast_precision_loss, reason = "frames of a fade")]
            Shown::Returning { done, frames } => (true, None, Some(*done as f32 / (*frames).max(1) as f32)),
        };
        let alloc = Alloc::Arena(&self.arena);
        // How long the safety stage's frame is: played on, the time since
        // the last (a harness's frames may be further apart than the wire's).
        #[expect(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            reason = "frames a second; seconds of a frame"
        )]
        let frame_seconds = if jumped || again || since_last <= 0.0 {
            1.0 / self.state.hz.max(1) as f32
        } else {
            since_last as f32
        };
        let State {
            stage,
            defaults,
            tempo,
            song,
            speeds,
            items,
            playable_items,
            clips,
            stacks,
            hand,
            triggers,
            start,
            per_frame,
            overlay,
            ..
        } = &mut self.state;
        let bpm = tempo.tempo_at(at);
        if let Some(song) = speeds.get_mut("Song") {
            #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
            let bpm = bpm as f32;
            *song = bpm;
        }
        let show = Show {
            tempo: Some(&*song),
            alloc,
            ..stage.show(speeds)
        };
        // The show's own time (#1160); the hand take, played over it, on it too.
        #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
        let clock = (at.0 - *start) as f32;
        let song_clock = crate::items::song_clock(tempo, *start, at);
        let position = bars_at(tempo, at);
        // The hits: what rings, added over everything below.
        if !again {
            triggers.advance(position, clock);
            if overlay.has_triggers {
                overlay.triggers.advance(position, clock);
            }
        }
        // The show's hits ring only where it's seen and plays; the desk's always.
        let ringing = if seen && held_at.is_none() {
            triggers.output_in(&show, clock)
        } else {
            alloc.map()
        };
        let overlay_ringing = overlay.has_triggers.then(|| overlay.triggers.output_in(&show, clock));
        // Every contribution, in stacking order: by priority, then items
        // and their clips as walked (a stable sort, by insertion).
        let mut found: List<'_, Found> = alloc.list();
        let nested = |id: ItemId, f: &mut dyn FnMut(&LightingItem)| {
            if let Some((_, read)) = items.iter().find(|(item, _)| item.id == id) {
                f(read);
            }
        };
        // Held by hand: the show where it was; hidden: none of it.
        let show_at = held_at.unwrap_or(at);
        for &index in playable_items.iter().filter(|_| seen) {
            let (item, read) = &items[index];
            read.visit(item, show_at, tempo, &nested, &mut |c: ContributionRef<'_>| {
                let stacked = match c.path {
                    [id] => stacks.iter().position(|s| s.clips.binary_search(&(index, *id)).is_ok()),
                    _ => None,
                };
                let clip = match stacked {
                    // The stack plays once, where its first clip is, as far up
                    // as the most of its items: one fading out takes none of
                    // the others down.
                    Some(s) => {
                        if let Some(first) = found.iter_mut().find(|f| f.clip == Source::Stack(s)) {
                            (first.level, first.fade) = (first.level.max(c.level), first.fade.max(c.fade));
                            return;
                        }
                        Source::Stack(s)
                    }
                    None => match clips.binary_search_by(|p| (p.item, p.path.as_slice()).cmp(&(index, c.path))) {
                        Ok(clip) => Source::Clip(clip),
                        Err(_) => return,
                    },
                };
                let place = found.iter().rposition(|f| f.priority <= c.priority).map_or(0, |p| p + 1);
                found.insert(
                    place,
                    Found {
                        clip,
                        at: c.at,
                        played: c.played,
                        speed: c.speed,
                        level: c.level,
                        fade: c.fade,
                        blend: c.blend,
                        priority: c.priority,
                    },
                );
            });
        }
        if let Some((desk_item, desk_read)) = &overlay.item {
            desk_read.visit(desk_item, at, tempo, &nested, &mut |c: ContributionRef<'_>| {
                let Ok(clip) = overlay.clips.binary_search_by(|p| (p.item, p.path.as_slice()).cmp(&(0, c.path))) else {
                    return;
                };
                let place = found.iter().rposition(|f| f.priority <= c.priority).map_or(0, |p| p + 1);
                found.insert(
                    place,
                    Found {
                        clip: Source::Overlay(clip),
                        at: c.at,
                        played: c.played,
                        speed: c.speed,
                        level: c.level,
                        fade: c.fade,
                        blend: c.blend,
                        priority: c.priority,
                    },
                );
            });
        }
        // Within a priority, an effect after what it plays over.
        found.sort_by_key(|f| {
            let modulates = match f.clip {
                Source::Clip(clip) => clips[clip].modulates,
                Source::Overlay(clip) => overlay.clips[clip].modulates,
                Source::Stack(_) => false,
            };
            (f.priority, modulates)
        });
        let mut out: Map<'_, (ChanId, Attribute), f32> = alloc.map();
        let mut intents = alloc.map();
        let mut dimmed: Map<'_, ChanId, u8> = alloc.map();
        let (none, floor) = (alloc.set(), alloc.map());
        // Where the song is, for what per-frame effects hear of it.
        let song_beat = tempo.beats_at(at).0;
        #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
        let bar_phase = ((position.beat - 1.0) / 4.0).rem_euclid(1.0) as f32;
        // Relative movers' pan and tilt offsets, added over the frame's once
        // every contribution is in (whatever its lane, it moves the aim).
        let mut moved: Map<'_, (ChanId, Attribute), f32> = alloc.map();
        // Where in the room each head is aimed, and how many metres effects
        // move that (a circle on the floor), solved once it's all in.
        let mut aims: Map<'_, ChanId, patch::Vec3> = alloc.map();
        let mut nudged: Map<'_, ChanId, patch::Vec3> = alloc.map();
        let song_clock_now = song_clock;
        for found in &found {
            let mut relative = false;
            let mut modulates = false;
            // Fixtures this effect recoloured: their colour is its triple.
            let mut recoloured = alloc.set();
            let mut played_per_frame = false;
            let mut from_overlay = false;
            // How fast it plays: its clip's speed; on the desk, half time,
            // double time, FX speed. A cue stack's cues are at the song's.
            #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
            let mut song_clock = song_clock * found.speed as f32;
            let (player, on) = match found.clip {
                Source::Clip(clip) => {
                    let prepared = &mut clips[clip];
                    relative = prepared.relative;
                    modulates = prepared.modulates;
                    #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
                    let elapsed = crate::items::elapsed(tempo, show_at, found.at, found.played) as f32;
                    if let (Some(clip), Some(playing)) = (prepared.per_frame.as_deref(), per_frame.as_mut()) {
                        let Playing {
                            player, values, scratch, ..
                        } = playing;
                        let music = match stage.music.as_deref() {
                            Some(music) => music.at(song_beat, scratch),
                            None => crate::per_frame::MusicAt::default(),
                        };
                        #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
                        let at = PerFrameAt {
                            secs: elapsed,
                            beats: found.at as f32,
                            bar_phase,
                            tempo: bpm as f32,
                            music,
                        };
                        player.frame(clip, at, values);
                        played_per_frame = true;
                    }
                    prepared.player.set_elapsed(elapsed);
                    (&mut prepared.player, prepared.on.as_deref())
                }
                Source::Overlay(clip) => {
                    let prepared = &mut overlay.clips[clip];
                    relative = prepared.relative;
                    modulates = prepared.modulates;
                    from_overlay = true;
                    let beats = f64::from(song_clock_now) * bpm / 60.0;
                    prepared.ahead.at(found.speed, beats, found.played);
                    #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
                    {
                        song_clock += (prepared.ahead.looped * 60.0 / bpm.max(1.0)) as f32;
                    }
                    let content = found.at + prepared.ahead.content;
                    #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
                    let elapsed = crate::items::elapsed(tempo, at, found.at, found.played) as f32;
                    if let (Some(clip), Some(playing)) = (prepared.per_frame.as_deref(), overlay.per_frame.as_mut().or(per_frame.as_mut()))
                    {
                        let Playing {
                            player, values, scratch, ..
                        } = playing;
                        let music = match stage.music.as_deref() {
                            Some(music) => music.at(song_beat, scratch),
                            None => crate::per_frame::MusicAt::default(),
                        };
                        #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
                        let at = PerFrameAt {
                            secs: crate::items::elapsed(tempo, at, content, found.played) as f32,
                            beats: content as f32,
                            bar_phase,
                            tempo: bpm as f32,
                            music,
                        };
                        player.frame(clip, at, values);
                        played_per_frame = true;
                    }
                    prepared.player.set_elapsed(elapsed);
                    (&mut prepared.player, prepared.on.as_deref())
                }
                // Held by hand, the cue it was held in.
                Source::Stack(s) => match stacks[s].at(bars_at(tempo, show_at), show_at) {
                    Some(player) => {
                        song_clock = song_clock_now;
                        (player, None)
                    }
                    None => continue,
                },
            };
            player.set_clock(clock);
            // What loops on the song's beat loops at its pace, still on the beat.
            player.set_song_clock(song_clock);
            // An effect plays over what the layers below show: its steps'
            // deltas move their level and colour (#1149: a desk FX column's
            // chase held the wall bars at their level, or dark without one).
            let mut below = alloc.map();
            if modulates {
                below.extend(defaults.get().iter().map(|(k, v)| (k.clone(), *v)));
                below.extend(out.iter().map(|(k, v)| (k.clone(), *v)));
            }
            let active_playing = if from_overlay {
                overlay.per_frame.as_ref().or(per_frame.as_ref())
            } else {
                per_frame.as_ref()
            };
            // A per-frame effect's relative values: what's below, moved (a
            // stutter's drop-outs, a hit stop), landed as they are.
            let mut moved_below = alloc.set();
            let (values, own, aimed, deltas) = match active_playing.filter(|_| played_per_frame) {
                // A per-frame effect's values; a relative one over what
                // the layers below show.
                Some(playing) => {
                    let mut values = alloc.map();
                    for v in &playing.values {
                        let key = (v.chan, v.attr.clone());
                        let under = || {
                            out.get(&key)
                                .copied()
                                .unwrap_or_else(|| defaults.get().get(&key).copied().unwrap_or(0.0))
                        };
                        let value = if v.relative { under() + v.value } else { v.value };
                        if v.relative {
                            moved_below.insert(key.clone());
                        }
                        values.insert(key, value);
                    }
                    (values, alloc.map(), alloc.map(), alloc.map())
                }
                None => {
                    let out = player.output_aimed_in(&show, &none, if modulates { &below } else { &floor });
                    (out.values, out.intents, out.aims, out.deltas)
                }
            };
            let plays = |chan: &ChanId| on.is_none_or(|on| on.binary_search(chan).is_ok());
            #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
            let level = found.level as f32;
            #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
            let fade = found.fade as f32;
            for (chan, delta) in deltas.iter().filter(|(chan, _)| plays(chan)) {
                crate::items::nudge(nudged.entry(*chan).or_insert(crate::items::NO_NUDGE), *delta, level);
            }
            for (key, value) in values {
                if !plays(&key.0) {
                    continue;
                }
                if relative && matches!(key.1, Attribute::Pan | Attribute::Tilt) {
                    let rest = defaults.get().get(&key).copied().unwrap_or(0.0);
                    *moved.entry(key).or_insert(0.0) += value - rest;
                    continue;
                }
                if modulates {
                    let under = below.get(&key).copied().unwrap_or(0.0);
                    let moved = crate::items::modulated(under, value, level);
                    // A colour it moves is the triple it made, not the
                    // look's intent beneath (as a hit's, below).
                    if matches!(key.1, Attribute::ColorAdd { .. }) && (moved - under).abs() > f32::EPSILON {
                        recoloured.insert(key.0);
                    }
                    if key.1 == Attribute::Pan && (moved - under).abs() > f32::EPSILON {
                        // Moved about it, it's aimed where it was.
                        if let Some(point) = aimed.get(&key.0).filter(|_| level >= 1.0) {
                            aims.insert(key.0, *point);
                        }
                    }
                    out.insert(key, moved);
                    continue;
                }
                // What's below, moved: it lands, by the column's level, not
                // weighed against what it moved (at one priority a dimmer
                // takes the highest, so a drop toward dark never showed).
                if moved_below.contains(&key) {
                    let under = out
                        .get(&key)
                        .copied()
                        .unwrap_or_else(|| defaults.get().get(&key).copied().unwrap_or(0.0));
                    // A white moved alone lands beside the look's colour.
                    let mixes = matches!(
                        key.1,
                        Attribute::ColorAdd {
                            channel: fixture::ColorChannel::Red | fixture::ColorChannel::Green | fixture::ColorChannel::Blue
                        }
                    );
                    if mixes && ((value - under) * level).abs() > f32::EPSILON {
                        recoloured.insert(key.0);
                    }
                    out.insert(key, (value - under).mul_add(level, under));
                    continue;
                }
                if key.1 == Attribute::Pan {
                    match aimed.get(&key.0).filter(|_| found.blend == Blend::Ltp) {
                        Some(point) => aims.insert(key.0, *point),
                        None => aims.remove(&key.0),
                    };
                }
                // A colour set outright is that, not the look's named one
                // beneath.
                if (played_per_frame || !own.contains_key(&key.0))
                    && matches!(
                        key.1,
                        Attribute::ColorAdd {
                            channel: fixture::ColorChannel::Red | fixture::ColorChannel::Green | fixture::ColorChannel::Blue
                        }
                    )
                {
                    recoloured.insert(key.0);
                }
                let value = if key.1 == Attribute::Dimmer { value * level } else { value };
                match found.blend {
                    Blend::Ltp if key.1 == Attribute::Dimmer && dimmed.get(&key.0) == Some(&found.priority) => {
                        let slot = out.entry(key).or_insert(value);
                        *slot = slot.max(value);
                    }
                    // A level over the layers below crossfades from them
                    // (`items::faded_over`), as the cook does.
                    Blend::Ltp if key.1 == Attribute::Dimmer => {
                        dimmed.insert(key.0, found.priority);
                        let below = out
                            .get(&key)
                            .copied()
                            .unwrap_or_else(|| defaults.get().get(&key).copied().unwrap_or(0.0));
                        out.insert(key, crate::items::faded_over(below, value, fade));
                    }
                    Blend::Ltp => {
                        out.insert(key, value);
                    }
                    Blend::Htp => {
                        let slot = out.entry(key).or_insert(value);
                        *slot = slot.max(value);
                    }
                    Blend::Add => *out.entry(key).or_insert(0.0) += value,
                }
            }
            if found.blend == Blend::Ltp {
                intents.extend(own.into_iter().filter(|(chan, _)| plays(chan)));
            }
            for chan in recoloured.iter().filter(|chan| stage.mixes(**chan)) {
                intents.remove(chan);
            }
        }
        for (chan, delta) in nudged.iter() {
            let aim = aims.get(chan).copied();
            if let Some((pan, tilt)) = aim.and_then(|aim| crate::items::turned(*chan, aim, *delta, show.rig)) {
                *moved.entry((*chan, Attribute::Pan)).or_insert(0.0) += pan;
                *moved.entry((*chan, Attribute::Tilt)).or_insert(0.0) += tilt;
            }
        }
        for (key, offset) in moved.iter() {
            let base = out
                .get(key)
                .copied()
                .unwrap_or_else(|| defaults.get().get(key).copied().unwrap_or(0.0));
            out.insert(key.clone(), base + offset);
        }
        // The hand take, over everything: the latest for what it sets, the
        // higher of the two for a dimmer.
        if let Some(hand) = hand.as_mut().filter(|_| seen && held_at.is_none()) {
            if !std::mem::take(&mut hand.fresh) {
                hand.elapsed += wall_dt.max(0.0);
            }
            hand.player.set_elapsed(hand.elapsed);
            hand.player.set_clock(clock);
            hand.player.set_song_clock(song_clock);
            // It fades in from what's under it.
            let mut under = alloc.map();
            under.extend(defaults.get().iter().map(|(k, v)| (k.clone(), *v)));
            under.extend(out.iter().map(|(k, v)| (k.clone(), *v)));
            let (light_show::cue::Resolved { values, intents: own, .. }, between) =
                hand.player.output_over_in(&show, &none, &under, &intents);
            for (key, value) in values {
                // A colour it sets outright isn't the look's named one.
                if matches!(
                    key.1,
                    Attribute::ColorAdd {
                        channel: fixture::ColorChannel::Red | fixture::ColorChannel::Green | fixture::ColorChannel::Blue
                    }
                ) && !own.contains_key(&key.0)
                    && under.get(&key).is_none_or(|under| (under - value).abs() > f32::EPSILON)
                    && stage.mixes(key.0)
                {
                    intents.remove(&key.0);
                }
                if key.1 == Attribute::Dimmer {
                    let slot = out.entry(key).or_insert(value);
                    *slot = slot.max(value);
                } else {
                    out.insert(key, value);
                }
            }
            intents.extend(own);
            for chan in between.iter().filter(|chan| stage.mixes(**chan)) {
                intents.remove(chan);
            }
        }
        for (key, value) in defaults.get() {
            out.entry(key.clone()).or_insert(*value);
        }
        // A hit that sets a fixture's emitters directly (a lamp's ring
        // red, its blinder alone) is what that fixture shows while it
        // rings: the cue's colour beneath isn't solved over the hit's
        // values (old Studio's viz `playback.rs`, the recital show,
        // voyager f2941105).
        for (chan, attr) in ringing.keys() {
            if matches!(attr, Attribute::ColorAdd { .. }) && stage.mixes(*chan) {
                intents.remove(chan);
            }
        }
        // Hits sum over everything: two landing together are two hits.
        for (key, delta) in ringing {
            *out.entry(key).or_insert(0.0) += delta;
        }
        if let Some(ringing) = overlay_ringing {
            for (chan, attr) in ringing.keys() {
                if matches!(attr, Attribute::ColorAdd { .. }) && stage.mixes(*chan) {
                    intents.remove(chan);
                }
            }
            for (key, delta) in ringing {
                *out.entry(key).or_insert(0.0) += delta;
            }
            overlay.triggers.retire(&show, clock);
        }
        triggers.retire(&show, clock);
        let parked = std::collections::BTreeMap::new();
        if let Some((rules, safety)) = self.safety.as_mut() {
            let seconds = shows.map_or(frame_seconds, |shows| safety.showing(shows, rate, frame_seconds));
            // Its colour is solved below, from the intent, over the emitters.
            let colour = |chan: ChanId| {
                let rgb = intents.get(&chan)?.rgb()?;
                Some(rgb.red.max(rgb.green).max(rgb.blue).clamp(0.0, 1.0))
            };
            self.reading = light_safety_engine::clamp_colours(&mut out, colour, rules, safety, seconds);
            if let Some(shows) = shows {
                safety.showed(shows);
            }
        }
        let bytes = encode_in(&stage.table, &out, &intents, &parked, alloc);
        let frame = &mut self.frame;
        for levels in frame.levels.iter_mut() {
            levels.fill(0);
        }
        for (universe, channel, level) in bytes {
            if let Some(slot) = frame.numbers.iter().position(|n| *n == universe && universe != 0)
                && let Some(byte) = frame.levels[slot].get_mut(usize::from(channel))
            {
                *byte = level;
            }
        }
        // Back to the show: from the frame sent before, byte by byte. Not in
        // a panic: the frame before is lit, and only its dimmer bytes are
        // clamped below.
        let panic = self.safety.as_ref().is_some_and(|(rules, _)| rules.panic);
        if let Some(t) = crossfade.filter(|_| !panic) {
            // A head with movement limits is where the safety stage has it,
            // and dark when it says so: a byte between two aims is neither.
            for head in &self.limited {
                let (from, now) = (&mut self.from.levels[head.slot], &frame.levels[head.slot]);
                for at in &head.aim {
                    from[*at] = now[*at];
                }
                if self.safety.as_ref().is_some_and(|(_, state)| state.is_dark(head.chan)) {
                    from[head.channels.clone()].copy_from_slice(&now[head.channels.clone()]);
                }
            }
            // Nor is a strobe between two speeds as slow as either, or a wheel
            // between two colours one of them.
            for (slot, at) in &self.steps {
                self.from.levels[*slot][*at] = frame.levels[*slot][*at];
            }
            let t = t.clamp(0.0, 1.0);
            let mut wide = alloc.list();
            for (slot, coarse, fine) in &self.wide {
                let word = |levels: &[u8; CHANNELS]| f32::from(u16::from_be_bytes([levels[*coarse], levels[*fine]]));
                let (was, now) = (word(&self.from.levels[*slot]), word(&frame.levels[*slot]));
                #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a word between two words")]
                let mixed = (was + (now - was) * t).round() as u16;
                wide.push((*slot, *coarse, *fine, mixed.to_be_bytes()));
            }
            for (levels, old) in frame.levels.iter_mut().zip(self.from.levels.iter()) {
                for (byte, was) in levels.iter_mut().zip(old.iter()) {
                    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a byte between two bytes")]
                    let mixed = (f32::from(*was) + (f32::from(*byte) - f32::from(*was)) * t).round() as u8;
                    *byte = mixed;
                }
            }
            for (slot, coarse, fine, [high, low]) in wide.iter().copied() {
                frame.levels[slot][coarse] = high;
                frame.levels[slot][fine] = low;
            }
        }
        // In a panic the values left them dark, but the protected that stay
        // lit, which these bytes don't know: only their flashes are held.
        if let Some((rules, _)) = self.safety.as_ref() {
            for (slot, dimmers, state) in &mut self.byte_safety {
                let seconds = shows.map_or(frame_seconds, |shows| state.showing(shows, rate, frame_seconds));
                let held = light_safety_engine::clamp_dimmer_bytes(&mut frame.levels[*slot], dimmers, rules, state, seconds);
                if let Some(shows) = shows {
                    state.showed(shows);
                }
                self.reading.strobe_limited += held.strobe_limited;
            }
        }
        &self.frame
    }
}

/// The heads `rules` keep out of a zone, and how fast each turns at most,
/// degrees a second.
#[must_use]
pub fn kept_out(stage: &Stage, rules: &light_safety::SafetyRules) -> std::collections::BTreeMap<ChanId, f32> {
    let mut heads = std::collections::BTreeMap::new();
    for limit in rules.movement.iter().filter(|limit| !limit.keep_out.is_empty()) {
        let Some(speed) = limit.max_deg_per_second else { continue };
        for chan in light_patch::selection::resolve_with(&limit.target, &stage.groups, &stage.rig, &stage.roles) {
            let slowest = heads.entry(chan).or_insert(speed);
            *slowest = speed.min(*slowest);
        }
    }
    heads
}

/// The rig dark as a panic under `rules` has it, by (universe, channel from
/// 0, byte): the dimmer and the emitters (the shutter, with neither) of every
/// fixture but the protected that stay lit through one.
#[must_use]
pub fn dark(stage: &Stage, rules: &light_safety::SafetyRules) -> Vec<(u16, u16, u8)> {
    let kept = rules.protected.iter().filter(|protected| protected.survives_blackout);
    let kept: std::collections::BTreeSet<ChanId> = kept
        .flat_map(|protected| light_patch::selection::resolve_with(&protected.target, &stage.groups, &stage.rig, &stage.roles))
        .collect();
    let mut dark = std::collections::BTreeMap::new();
    let mut lit = std::collections::BTreeSet::new();
    for (chan, patched) in stage.table.iter() {
        let levels = |(_, attr): &(u16, Attribute)| matches!(attr, Attribute::Dimmer | Attribute::ColorAdd { .. });
        let has_level = patched.map.channels.iter().any(levels);
        for (_, attr) in &patched.map.channels {
            // A lamp of a fixture patched lamp by lamp has its own emitters;
            // the dimmer and the shutter are all its lamps'.
            let its = match attr {
                Attribute::Dimmer => true,
                Attribute::Strobe => !has_level,
                Attribute::ColorAdd { .. } => patched.cell.as_ref().is_none_or(|(_, mine)| mine.contains(attr)),
                _ => false,
            };
            if !its {
                continue;
            }
            dmx_encode::each_byte(&patched.map, attr, 0.0, |offset, byte| {
                for address in patched.addresses() {
                    let at = (address.universe, address.start_channel.saturating_sub(1).saturating_add(offset));
                    if kept.contains(&chan) {
                        lit.insert(at);
                    } else {
                        dark.insert(at, byte);
                    }
                }
            });
        }
    }
    dark.into_iter()
        .filter(|(at, _)| !lit.contains(at))
        .map(|((universe, channel), byte)| (universe, channel, byte))
        .collect()
}

/// `patched`'s shutter as the strobe ceiling slows it, `open` where it rests;
/// `None` with no strobe channel.
fn shutter(patched: &dmx_encode::Patched, open: Option<f32>) -> Option<light_safety_engine::strobe::Shutter> {
    use light_safety_engine::strobe::Shutter;
    let map = &patched.map;
    map.offset_of(&Attribute::Strobe)?;
    let sent = |byte: u8| dmx_encode::attribute_value_of_byte(map, &Attribute::Strobe, byte);
    let dims = |(_, attr): &(u16, Attribute)| matches!(attr, Attribute::Dimmer | Attribute::ColorAdd { .. });
    Some(Shutter {
        open: open.unwrap_or(0.0).clamp(0.0, 1.0),
        speeds: patched.profile.strobes.iter().map(|range| speed(range, sent)).collect(),
        dims: map.channels.iter().any(dims),
    })
}

/// How fast a shutter strobes over `range`, each byte's value by `sent`.
fn speed(range: &fixture::StrobeRange, sent: impl Fn(u8) -> f32) -> light_safety_engine::strobe::Speed {
    use light_safety_engine::strobe::Speed;
    let guessed = || Speed::guessed(sent(range.from), sent(range.to), range.falling);
    let Some((from, to)) = range.hz else { return guessed() };
    let span = f32::from(range.to.saturating_sub(range.from)).max(1.0);
    let hz = |byte: u8| (to - from).mul_add(f32::from(byte.saturating_sub(range.from)) / span, from);
    let steps: Vec<(f32, f32)> = (range.from..=range.to).map(|byte| (sent(byte), hz(byte))).collect();
    Speed::known(&steps).unwrap_or_else(guessed)
}

/// The rig's fixtures as the strobe ceiling reads them off the wire, each at
/// each of its addresses. One patched lamp by lamp is there as a whole (its
/// lamps in turn flash it) and lamp by lamp (one lit steadily doesn't hide
/// another's flashing).
#[must_use]
pub fn lamps(stage: &Stage, rules: &light_safety::SafetyRules) -> Vec<light_safety_engine::wire::Lamp> {
    use light_safety_engine::strobe::{Shutter, Speed};
    use light_safety_engine::wire::{Lamp, Level, Strobe};
    let mut least: std::collections::BTreeMap<ChanId, f32> = std::collections::BTreeMap::new();
    for protected in rules.protected.iter().filter(|protected| protected.min_level > 0.0) {
        for chan in light_patch::selection::resolve_with(&protected.target, &stage.groups, &stage.rig, &stage.roles) {
            least.entry(chan).or_insert(protected.min_level);
        }
    }
    let mut whole: std::collections::BTreeMap<(u16, u16), Lamp> = std::collections::BTreeMap::new();
    let mut lamps = Vec::new();
    for (chan, patched) in stage.table.iter() {
        let map = &patched.map;
        let byte = |attr: &Attribute, value: f32| dmx_encode::encode_attribute_byte(map, attr, value);
        for address in patched.addresses() {
            let at = |offset: u16| address.start_channel.saturating_sub(1).saturating_add(offset);
            let mut lamp = Lamp {
                universe: address.universe,
                dimmers: Vec::new(),
                emitters: Vec::new(),
                strobe: None,
                least: least.get(&chan).copied().unwrap_or(0.0),
                rests: Vec::new(),
            };
            for (offset, attr) in &map.channels {
                if runs_itself(attr) {
                    let rest = stage.defaults.get(&(chan, attr.clone())).copied().unwrap_or(0.0);
                    lamp.rests.push((at(*offset), byte(attr, rest)));
                }
                let light = match attr {
                    Attribute::Dimmer => &mut lamp.dimmers,
                    Attribute::ColorAdd { .. } if patched.cell.as_ref().is_none_or(|(_, mine)| mine.contains(attr)) => &mut lamp.emitters,
                    Attribute::Custom(_) if colours(attr).is_some() => &mut lamp.emitters,
                    _ => continue,
                };
                // A cyan flag takes light away: full is out of the beam.
                let (dark, full) = if colours(attr) == Some(Colours::Flag) {
                    (1.0, 0.0)
                } else {
                    (0.0, 1.0)
                };
                light.push(Level {
                    channel: at(*offset),
                    dark: byte(attr, dark),
                    full: byte(attr, full),
                });
            }
            // A relay pack: what it switches is all its light. (Beside a light
            // of the fixture's own, a lamp channel strikes the lamp.)
            if lamp.dimmers.is_empty() && lamp.emitters.is_empty() {
                let relays = map.channels.iter().filter(|(_, attr)| switches(attr));
                lamp.emitters.extend(relays.map(|(offset, _)| Level {
                    channel: at(*offset),
                    dark: 127,
                    full: 128,
                }));
            }
            let strobes = map.channels.iter().filter(|(_, attr)| *attr == Attribute::Strobe);
            let channels: Vec<u16> = strobes.map(|(offset, _)| at(*offset)).collect();
            if !channels.is_empty() {
                let sent = |byte: u8| f32::from(byte) / 255.0;
                let open = stage.defaults.get(&(chan, Attribute::Strobe)).copied().unwrap_or(0.0);
                lamp.strobe = Some(Strobe {
                    channels,
                    closed: byte(&Attribute::Strobe, 0.0),
                    shutter: Shutter {
                        open: sent(byte(&Attribute::Strobe, open)),
                        speeds: patched
                            .profile
                            .strobes
                            .iter()
                            .map(|range| speed(range, sent))
                            .collect::<Vec<Speed>>(),
                        dims: !lamp.dimmers.is_empty() || !lamp.emitters.is_empty(),
                    },
                });
            }
            if patched.cell.is_none() {
                lamps.push(lamp);
                continue;
            }
            match whole.entry((address.universe, address.start_channel)) {
                std::collections::btree_map::Entry::Vacant(first) => {
                    first.insert(lamp.clone());
                }
                std::collections::btree_map::Entry::Occupied(mut all) => {
                    let all = all.get_mut();
                    for (all, its) in [(&mut all.dimmers, &lamp.dimmers), (&mut all.emitters, &lamp.emitters)] {
                        for level in its {
                            if !all.contains(level) {
                                all.push(*level);
                            }
                        }
                    }
                    all.least = all.least.max(lamp.least);
                    for rest in &lamp.rests {
                        if !all.rests.contains(rest) {
                            all.rests.push(*rest);
                        }
                    }
                    if let Some(strobe) = &mut all.strobe {
                        strobe.shutter.dims = !all.dimmers.is_empty() || !all.emitters.is_empty();
                    }
                }
            }
            // Its light alone: the shutter is the whole fixture's.
            lamps.push(Lamp { strobe: None, ..lamp });
        }
    }
    lamps.extend(whole.into_values());
    // One with no light and no shutter has nothing to hold.
    lamps.retain(|lamp| !(lamp.dimmers.is_empty() && lamp.emitters.is_empty() && lamp.strobe.is_none()));
    lamps
}

/// How a channel the engine has no attribute of its own for colours light.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Colours {
    /// A second white, lit beside the others.
    Lamp,
    /// Cyan, magenta or yellow slid into the beam.
    Flag,
}

/// `attr`, if it's one: an effect can name it, so it can flash.
fn colours(attr: &Attribute) -> Option<Colours> {
    use light_fixture::{Function, Known};
    let Attribute::Custom(name) = attr else { return None };
    match light_fixture::resolve(name) {
        Function::Known(Known::CoolWhite) => Some(Colours::Lamp),
        Function::Known(Known::Cyan | Known::Magenta | Known::Yellow) => Some(Colours::Flag),
        _ => None,
    }
}

/// Whether a channel switches a lamp, on from half.
fn switches(attr: &Attribute) -> bool {
    use light_fixture::{Function, Known};
    matches!(attr, Attribute::Custom(name) if light_fixture::resolve(name) == Function::Known(Known::Lamp))
}

/// Whether a channel may start a program of the fixture's own (a macro, sound
/// to light, a mode, or one nobody has a name for): what its light then does
/// can't be read off the wire.
fn runs_itself(attr: &Attribute) -> bool {
    use light_fixture::{Function, Known};
    let Attribute::Custom(name) = attr else { return false };
    matches!(
        light_fixture::resolve(name),
        Function::Unknown(_)
            | Function::Known(Known::Macro | Known::ColorMacro | Known::Program | Known::Sound | Known::Control | Known::Reset)
    )
}

/// What takes `patched`'s light away: its dimmer or emitters, else its
/// shutter, where the type says it closes at 0: it rests (`rest`) lifted off
/// 0, "the byte a shutter wants in order to be open", and 0 is the byte sent.
/// One that rests at 0 is open there, as a par's strobe is, or nobody said.
fn darkens(patched: &dmx_encode::Patched, rest: Option<f32>) -> light_safety_engine::movement::Darkens {
    use light_safety_engine::movement::Darkens;
    if patched
        .map
        .channels
        .iter()
        .any(|(_, a)| matches!(a, Attribute::Dimmer | Attribute::ColorAdd { .. }))
    {
        return Darkens::ByLevel;
    }
    let closed = dmx_encode::encode_attribute(&patched.map, &Attribute::Strobe, 0.0);
    let closes = rest.is_some_and(|rest| rest > 0.0) && !closed.is_empty() && closed.iter().all(|(_, byte)| *byte == 0);
    if closes { Darkens::ByShutter } else { Darkens::Not }
}

impl crate::tick::Evaluate for ItemLights {
    type Hand = DeskOverlay;
    fn evaluate(&mut self, k: u64, wall_dt: f32) -> &Frame {
        ItemLights::evaluate_with(self, k, wall_dt)
    }
    fn showing(&mut self, shows: u64) {
        self.shows = Some(shows);
    }
    fn rate_hz(&self) -> (u32, u32) {
        (self.state.rate.hz(), self.state.hz)
    }
    /// A new build keeps the hand take's place in its fade when it's the
    /// same cue (an edit while it fades doesn't start it again).
    fn carry_from(&mut self, older: &mut Self) {
        if let (Some(new), Some(old)) = (self.state.hand.as_mut(), older.state.hand.as_ref())
            && new.cue == old.cue
        {
            (new.elapsed, new.fresh) = (old.elapsed, old.fresh);
        }
        // What the safety stage remembers: an edit doesn't start the count
        // of the last second's flashes again.
        if let (Some((_, new)), Some((_, old))) = (self.safety.as_mut(), older.safety.as_ref()) {
            new.carry_from(old, Some);
            self.looking = 0;
            // It plays on here: nothing left for another track's.
            older.wire = None;
        } else if self.state.silent {
            older.leave();
        }
        for (slot, at, state) in &mut self.byte_safety {
            let number = self.frame.numbers[*slot];
            let Some((_, was, old)) = older.byte_safety.iter().find(|(slot, _, _)| older.frame.numbers[*slot] == number) else {
                continue;
            };
            state.carry_from(old, |i| {
                let byte = at.get(usize::try_from(i).ok()?)?;
                was.binary_search(byte).ok().and_then(|i| ChanId::try_from(i).ok())
            });
        }
        self.state.overlay.plays_on_from(&older.state.overlay);
        // Hidden, held where it was, or crossfading back: as it was.
        self.state.shown = older.state.shown;
        if self.from.numbers == older.from.numbers {
            self.from.levels.copy_from_slice(&older.from.levels[..]);
        } else {
            self.state.shown = match self.state.shown {
                Shown::Returning { .. } => Shown::All,
                other => other,
            };
        }
    }
    /// A head turning at its movement limit's speed goes on turning while the
    /// transport stands still: its frames are the engine clock's. So does the
    /// fade of a cue taken by hand, where the show is seen.
    fn hand_on(&self) -> bool {
        let seen = matches!(self.state.shown, Shown::All | Shown::Returning { .. });
        self.safety.as_ref().is_some_and(|(_, state)| state.moving()) || (seen && self.state.hand.as_ref().is_some_and(HandTake::fading))
    }
    fn safety(&self) -> light_safety_engine::SafetyReading {
        self.reading
    }
    fn hold(&mut self, ago: Option<usize>) {
        if let Some((_, state)) = self.safety.as_mut() {
            state.hold(ago);
        }
    }
    fn release(&mut self) {
        if let Some((_, state)) = self.safety.as_mut() {
            state.release();
        }
    }
    fn take_hand(&mut self, hand: &mut DeskOverlay) {
        std::mem::swap(&mut self.state.overlay, hand);
        self.state.overlay.plays_on_from(hand);
    }
    fn holds_still(&self) -> bool {
        self.state.overlay.show == ShowAs::Held
    }
    fn keep_hand(&mut self, older: &mut Self) {
        std::mem::swap(&mut self.state.overlay, &mut older.state.overlay);
    }
    fn silent(&self) -> bool {
        self.state.silent
    }
}

impl State {
    /// After a jump to frame `k`: the hits as play-through has them
    /// ringing there, the bus replayed from a little before. Allocates
    /// nothing.
    fn replay_hits(&mut self, k: u64, arena: &mut Arena) {
        let from = k.saturating_sub(HIT_TAIL);
        let before = bars_at(&self.tempo, seconds_of(from.saturating_sub(1), self.rate, self.hz));
        #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
        let clock_at = |j: u64| (seconds_of(j, self.rate, self.hz).0 - self.start) as f32;
        let clock = clock_at(from);
        // Fired on the first frame that shows it.
        let started = |seconds: f64| {
            #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a frame's number")]
            let near = (seconds.max(0.0) * f64::from(self.hz)) as u64;
            let shows = |j: &u64| seconds_of(*j, self.rate, self.hz).0 >= seconds - EDGE;
            clock_at((near.saturating_sub(2)..near + 2).find(shows).unwrap_or(near))
        };
        #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
        let bpm = self.tempo.tempo_at(seconds_of(from, self.rate, self.hz)) as f32;
        if let Some(song) = self.speeds.get_mut("Song") {
            *song = bpm;
        }
        // A hit is as far on as its age at the tempo then; the furthest it got,
        // over its age at the tempo now.
        let most = |started: f32| {
            let age = clock - started;
            let furthest = (1..=64_u8).map(|n| {
                let age = age * f32::from(n) / 64.0;
                #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
                let bpm = self.tempo.tempo_at(Seconds(self.start + f64::from(started + age))) as f32;
                age * bpm
            });
            furthest.fold(0.0, f32::max) / (age * bpm).max(f32::MIN_POSITIVE)
        };
        arena.reset();
        let show = Show {
            tempo: Some(&self.song),
            alloc: Alloc::Arena(arena),
            ..self.stage.show(&self.speeds)
        };
        self.triggers.locate(before);
        // One ringing or held down since before that is still.
        self.triggers.ring_from_before(&show, clock, started, most);
        self.triggers.hold_from_before(clock);
        if self.overlay.has_triggers {
            self.overlay.triggers.locate(before);
            self.overlay.triggers.ring_from_before(&show, clock, started, most);
            self.overlay.triggers.hold_from_before(clock);
        }
        for j in from..k {
            let at = seconds_of(j, self.rate, self.hz);
            #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
            let (clock, bpm) = ((at.0 - self.start) as f32, self.tempo.tempo_at(at) as f32);
            if let Some(song) = self.speeds.get_mut("Song") {
                *song = bpm;
            }
            let pos = bars_at(&self.tempo, at);
            self.triggers.advance(pos, clock);
            if self.overlay.has_triggers {
                self.overlay.triggers.advance(pos, clock);
            }
            arena.reset();
            let show = Show {
                tempo: Some(&self.song),
                alloc: Alloc::Arena(arena),
                ..self.stage.show(&self.speeds)
            };
            self.triggers.retire(&show, clock);
            if self.overlay.has_triggers {
                self.overlay.triggers.retire(&show, clock);
            }
        }
    }
}

/// How near an item's edge, in seconds, a time counts as on it.
const EDGE: f64 = 1e-6;

/// Hits are placed to a millionth of a beat.
const BEAT_GRID: f64 = 1e6;

/// Where an item's content is on the song: the song's beat it starts at, how
/// fast it runs, and the song's beats it's heard between.
struct Within<'c> {
    origin: f64,
    rate: f64,
    from: f64,
    to: f64,
    /// Its clips' target, where neither they nor their lane has one.
    target: Option<&'c palette::Target>,
    /// How strong it's played: the intensities of the clips it's nested in.
    strength: f64,
}

/// An effect clip that may be a hit, at a beat of the song.
struct Hit<'c> {
    clip: &'c lighting_item::Clip,
    beat: f64,
    target: &'c palette::Target,
    strength: f64,
}

/// How often a looped clip's content is gone through for its hits: one of a
/// hair's length isn't gone through for ever.
const MOST_PASSES: u16 = 4096;

/// `read`'s effect clips, and those of the items nested in it (each time
/// through, where its clip loops), lane by lane.
fn hits_in<'c>(
    read: &'c LightingItem,
    items: &'c [(Item, LightingItem)],
    within: &Within<'c>,
    inside: &mut Vec<ItemId>,
    f: &mut dyn FnMut(Hit<'c>),
) {
    let mut lane_clips: Vec<&lighting_item::Clip> = Vec::new();
    for lane in read.lanes.iter().filter(|lane| !lane.muted) {
        lane_clips.clear();
        lane_clips.extend(read.clips.values().filter(|clip| clip.lane == lane.id && !clip.muted));
        lane_clips.sort_unstable_by(|a, b| a.start.total_cmp(&b.start).then(a.id.cmp(&b.id)));
        for clip in lane_clips.iter().copied() {
            let beat = within.origin + clip.start / within.rate;
            let target = clip.target.as_ref().or(lane.target.as_ref()).or(within.target);
            match &clip.content {
                ClipContent::Effect { .. } => {
                    if let Some(target) = target
                        && beat >= within.from - 1.0 / BEAT_GRID
                        && beat < within.to - 1.0 / BEAT_GRID
                    {
                        f(Hit {
                            clip,
                            beat,
                            target,
                            strength: within.strength * clip.intensity,
                        });
                    }
                }
                ClipContent::Item { item } if !inside.contains(item) && inside.len() <= lighting_item::MAX_NESTING => {
                    let Some((_, nested)) = items.iter().find(|(other, _)| other.id == *item) else {
                        continue;
                    };
                    let speed = clip.speed.max(f64::MIN_POSITIVE);
                    let rate = within.rate * speed;
                    let (from, to) = (within.from.max(beat), within.to.min(within.origin + clip.end() / within.rate));
                    let origin = beat - clip.offset / rate;
                    // As the clip is walked (`LightingItem::visit`).
                    let period = clip.loop_beats.unwrap_or_else(|| nested.length());
                    let around = (clip.looped && period > 0.0).then_some(period / rate);
                    // The first time through that reaches what's heard.
                    let first = around.map_or(0.0, |long| ((from - origin) / long).floor());
                    inside.push(*item);
                    for pass in (0..MOST_PASSES).map(|n| first + f64::from(n)) {
                        let starts = around.map_or(origin, |long| pass.mul_add(long, origin));
                        if starts >= to {
                            break;
                        }
                        let of_it = Within {
                            origin: starts,
                            rate,
                            from: if around.is_some() { from.max(starts) } else { from },
                            to: around.map_or(to, |long| to.min(starts + long)),
                            target,
                            strength: within.strength * clip.intensity,
                        };
                        hits_in(nested, items, &of_it, inside, f);
                        if around.is_none() {
                            break;
                        }
                    }
                    inside.pop();
                }
                _ => {}
            }
        }
    }
}

/// The hit clips of `items` as triggers, each at its clip's start on its
/// target, its shape the library's FX palette of that name. A hit whose
/// shape isn't in the library is left out.
fn hits(stage: &Stage, items: &[(Item, LightingItem)], tempo: &TempoMap, song: &song_map::TempoMap) -> TriggerBus {
    let mut triggers = Vec::new();
    let speeds = default_speeds();
    let show = Show {
        tempo: Some(song),
        ..stage.show(&speeds)
    };
    for (item, read) in items.iter().filter(|(item, _)| !item.muted) {
        let within = Within {
            origin: lighting_item::beats_from(tempo, lighting_item::content_start(item)),
            rate: item.rate.max(f64::MIN_POSITIVE),
            from: f64::NEG_INFINITY,
            to: f64::INFINITY,
            target: None,
            strength: 1.0,
        };
        hits_in(read, items, &within, &mut vec![item.id], &mut |hit| {
            let ClipContent::Effect { effect, params, .. } = &hit.clip.content else {
                return;
            };
            // A hit held down on the desk: snapped to its peak and held
            // there until the next trigger fires (its own let-go's).
            let hold = params.get("hold").is_some_and(|held| *held > 0.5);
            let Some(shape) = stage.profile.effects.get(effect).filter(|shape| shape.timing.once) else {
                return;
            };
            // As long, as deep and with the tricks its clip says.
            let played = crate::matricks::EffectPlay::of(&hit.clip.content, 0.0)
                .map(|effect| effect.recipe(Some(hit.target.selection()), &show, &stage.trick_presets));
            let Some(mut recipe) = played.and_then(|recipe| recipe.resolve(&show).into_iter().next()) else {
                return;
            };
            // Its pace stays the library's: a hit is let go by its length, and
            // at a speed of none it would never be.
            recipe.timing = light_show::Timing {
                measure: recipe.timing.measure,
                ..shape.timing.clone()
            };
            // To a millionth of a beat: hits on the same beat in two
            // items (each item's start a rounding off) land together,
            // so they ring in track order, as hits on one item's lanes do.
            let at = Seconds(lighting_item::seconds_from(tempo, (hit.beat * BEAT_GRID).round() / BEAT_GRID));
            // Beats and back can land a hair before the item's start: a
            // hit on its first beat is in it.
            if at.0 < item.position - EDGE || at.0 >= item.end() - EDGE {
                return;
            }
            let bars = bars_at(tempo, at);
            triggers.push(light_show::Trigger {
                at: song_map::Position::Absolute(bars),
                resolved: None,
                recipe,
                name: effect.clone(),
                hold,
                #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
                strength: hit.strength as f32,
            });
        });
    }
    let mut bus = TriggerBus::new(triggers);
    bus.time(|bars| crate::list::seconds_of_bars(tempo, bars).0);
    bus.prepare(&show);
    bus
}

/// The cues a palettes clip is played as: the clips it follows on its lane,
/// oldest first (each that tracks reaching back to the one before), then
/// its own, each a cue that blocks unless its clip tracks, fading over its
/// clip's fade in, `fade_secs` of it.
fn chain<'c>(
    read: &'c LightingItem,
    clip: &'c lighting_item::Clip,
    on: &patch::Selection,
    show: &Show<'_>,
    stage: &Stage,
    fade_secs: &dyn Fn(&lighting_item::Clip) -> f64,
) -> (Vec<Cue>, Vec<&'c lighting_item::Clip>) {
    let mut clips = vec![clip];
    let mut at = clip;
    while (at.tracks || std::ptr::eq(at, clip)) && clips.len() <= lighting_item::MAX_NESTING * 4 {
        let Some(before) = read.follows(at) else { break };
        clips.push(before);
        at = before;
        if !before.tracks {
            break;
        }
    }
    clips.reverse();
    let cues = clips
        .iter()
        .filter_map(|c| {
            let palettes = stage.set_of(&c.content)?;
            #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
            let fade_secs = fade_secs(c) as f32;
            let cue = Cue {
                block: !c.tracks,
                fade_secs,
                ..crate::items::palettes_cue(palettes, on.clone(), c.phase, show, stage)
            };
            Some(crate::matricks::fanned(cue, c.fan.as_ref()))
        })
        .collect();
    (cues, clips)
}

/// Every clip of `items` that can play, its content taken and prepared,
/// sorted by item and path.
/// On the show's own time, from `start` (`items::show_start`).
fn prepare(stage: &Stage, lists: &Lists, items: &[(Item, LightingItem)], tempo: &TempoMap, start: f64) -> Vec<Prepared> {
    let nested = |id: ItemId, f: &mut dyn FnMut(&LightingItem)| {
        if let Some((_, read)) = items.iter().find(|(item, _)| item.id == id) {
            f(read);
        }
    };
    let mut clips = Vec::new();
    let mut speeds = default_speeds();
    for (index, (item, read)) in items.iter().enumerate() {
        // Taken at the tempo where the item starts.
        #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
        let bpm = tempo.tempo_at(Seconds(item.position)) as f32;
        speeds.insert("Song".to_string(), bpm);
        let show = stage.show(&speeds);
        let origin = lighting_item::beats_from(tempo, lighting_item::content_start(item));
        let taken_at = |clip: &lighting_item::Clip| {
            take_time(lighting_item::seconds_from(tempo, origin + clip.start / item.rate.max(f64::MIN_POSITIVE)) - start)
        };
        read.leaves(&nested, &mut |c: ContributionRef<'_>| {
            let own = match c.path {
                [id] => read.clip(*id),
                _ => None,
            };
            // A clip of the cue stack plays in it.
            if own.is_some_and(lighting_item::Clip::stacks) {
                return;
            }
            // A clip's beats are of the tempo where it starts.
            #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
            let there = own
                .map(|clip| origin + clip.start / item.rate.max(f64::MIN_POSITIVE))
                .map(|beat| tempo.tempo_at(tempo.seconds_at(time::Beats(beat))) as f32)
                .filter(|there| (there - bpm).abs() > f32::EPSILON)
                .map(|there| {
                    let mut speeds = speeds.clone();
                    speeds.insert("Song".to_string(), there);
                    speeds
                });
            let retimed = there.as_ref().map(|speeds| stage.show(speeds));
            let show = retimed.as_ref().unwrap_or(&show);
            // A clip of the item itself that follows another plays as the
            // chain of them, as a cue list takes each cue in turn.
            if let [id] = c.path
                && c.content.is_set()
                && let Some(clip) = read.clip(*id)
                && read.follows(clip).is_some()
            {
                let everyone = || patch::Selection::Chans(show.rig.fixtures().iter().map(|f| f.chan).collect());
                let on = c.target.map_or_else(everyone, palette::Target::selection);
                let fade_secs = |clip: &lighting_item::Clip| {
                    let rate = item.rate.max(f64::MIN_POSITIVE);
                    let from = origin + clip.start / rate;
                    tempo.seconds_at(time::Beats(from + clip.fade_in / rate)).0 - tempo.seconds_at(time::Beats(from)).0
                };
                let (cues, from) = chain(read, clip, &on, show, stage, &fade_secs);
                let mut player = CuePlayer::new(cues.clone());
                for before in &from {
                    player.set_clock(taken_at(before));
                    player.go(show);
                }
                player.prepare(show);
                let mut chans = light_patch::selection::resolve_with(&on, show.groups, show.rig, show.roles);
                chans.sort_unstable();
                chans.dedup();
                clips.push(Prepared {
                    item: index,
                    path: c.path.to_vec(),
                    player,
                    on: c.target.map(|_| chans),
                    taken: Some(taken_at(clip)),
                    relative: false,
                    modulates: false,
                    per_frame: None,
                    ahead: Ahead::default(),
                });
                return;
            }
            let taken_time = own.map(taken_at);
            // Let go on the desk (`desk_items::LET_GO_PARAM`): a hit rings out
            // on the trigger bus; an effect that goes round stops there.
            if matches!(c.content, ClipContent::Effect { effect, params, .. }
                if params.contains_key("let-go") && !crate::items::fires_once(effect, show))
            {
                return;
            }
            if let ClipContent::Effect {
                effect,
                params,
                trick_preset,
                tricks,
                timing,
                ..
            } = c.content
                && stage.per_frame.as_ref().is_some_and(|effects| effects.plays(effect))
            {
                let everyone = || patch::Selection::Chans(show.rig.fixtures().iter().map(|f| f.chan).collect());
                let on = c.target.map_or_else(everyone, palette::Target::selection);
                clips.push(Prepared {
                    item: index,
                    path: c.path.to_vec(),
                    player: CuePlayer::new(Vec::new()),
                    on: None,
                    taken: taken_time,
                    relative: false,
                    modulates: false,
                    per_frame: Some(Arc::new(PerFrameClip {
                        tricks: per_frame_tricks(tricks.as_deref(), timing),
                        ..per_frame_clip(effect, params, trick_preset.as_deref(), &on, show, stage)
                    })),
                    ahead: Ahead::default(),
                });
                return;
            }
            let relative = matches!(c.content, ClipContent::Effect { effect, .. } if crate::items::moves_relatively(effect, show));
            if let Some((player, on)) = taken(&c, lists, show, stage, taken_time.unwrap_or(0.0)) {
                clips.push(Prepared {
                    item: index,
                    path: c.path.to_vec(),
                    player,
                    on,
                    taken: taken_time,
                    relative,
                    modulates: crate::items::modulates(c.content, show),
                    per_frame: None,
                    ahead: Ahead::default(),
                });
            }
        });
    }
    clips.sort_by(|a, b| (a.item, &a.path).cmp(&(b.item, &b.path)));
    clips.dedup_by(|a, b| a.item == b.item && a.path == b.path);
    clips
}

/// A clip of the per-frame effect `effect`: who it lights (in selection
/// order), each with its place, groups and attributes.
fn per_frame_clip(
    effect: &str,
    params: &std::collections::BTreeMap<String, f64>,
    matricks: Option<&str>,
    on: &patch::Selection,
    show: &Show<'_>,
    stage: &Stage,
) -> PerFrameClip {
    let mut chans = light_patch::selection::resolve_with(on, show.groups, show.rig, show.roles);
    let mut seen = std::collections::BTreeSet::new();
    chans.retain(|chan| seen.insert(*chan));
    #[expect(clippy::cast_possible_truncation, reason = "the effect runtime counts in f32")]
    let fixtures = chans
        .into_iter()
        .map(|chan| PerFrameFixture {
            chan,
            place: show
                .rig
                .get(chan)
                .and_then(|f| f.placement.as_ref())
                .map_or([0.0; 3], |p| [p.position.x as f32, p.position.y as f32, p.position.z as f32]),
            groups: stage
                .groups
                .iter()
                .filter(|g| g.chans.contains(&chan))
                .map(|g| g.name.clone())
                .collect(),
            can: stage
                .defaults
                .keys()
                .filter(|(c, _)| *c == chan)
                .map(|(_, attr)| attr.clone())
                .collect(),
        })
        .collect();
    #[expect(clippy::cast_possible_truncation, reason = "the effect runtime counts in f32")]
    let params = params.iter().map(|(name, value)| (name.clone(), *value as f32)).collect();
    PerFrameClip {
        effect: effect.to_string(),
        matricks: matricks.map(str::to_string),
        tricks: None,
        params,
        fixtures,
    }
}

/// A clip's own tricks and phase along X as the MAtricks a per-frame
/// effect reads: `Block`, `Group`, `Wings`, `Width` (rows) and a shuffle,
/// on X; any other trick has no MAtricks of its own there. `None` when
/// the clip sets none.
fn per_frame_tricks(
    chain: Option<&[lighting_item::Trick]>,
    timing: &lighting_item::TimingOverride,
) -> Option<crate::per_frame::PerFrameTricks> {
    use lighting_item::Trick;
    let mut tricks = crate::per_frame::PerFrameTricks::default();
    for trick in chain.unwrap_or_default() {
        let trick = match trick {
            Trick::OnAxis(patch::Axis::X, inner) => inner.as_ref(),
            other => other,
        };
        match *trick {
            Trick::Block(n) => tricks.block = Some(n),
            Trick::Group(n) => tricks.group = Some(n),
            Trick::Wings(n) => tricks.wings = Some(n),
            Trick::Width(n) => tricks.interleave = Some(n),
            Trick::Shuffle(seed) | Trick::ShuffleLines(seed) => tricks.shuffle = Some(seed),
            _ => {}
        }
    }
    #[expect(clippy::cast_possible_truncation, reason = "the effect runtime counts in f32")]
    if let Some(phase) = timing.phase_x {
        tricks.phase = Some((phase.from as f32, phase.to as f32));
    }
    (tricks != crate::per_frame::PerFrameTricks::default()).then_some(tricks)
}

/// One clip's content as a cue player that has taken it, prepared, and who
/// it plays on (`items::content`'s cue, made once). `None` for content
/// that names nothing there is.
fn taken(c: &ContributionRef<'_>, lists: &Lists, show: &Show<'_>, stage: &Stage, take_at: f32) -> Option<(CuePlayer, Option<Vec<ChanId>>)> {
    let beams = &stage.beams;
    let target = c.target.map(palette::Target::selection);
    let everyone = || patch::Selection::Chans(show.rig.fixtures().iter().map(|f| f.chan).collect());
    let cue = match c.content {
        ClipContent::Preset { kind: PresetKind::Set, .. } => crate::items::palettes_cue(
            stage.set_of(c.content)?,
            target.clone().unwrap_or_else(everyone),
            c.phase,
            show,
            stage,
        ),
        // A hit rings on the trigger bus, not as a clip's cue.
        ClipContent::Effect { effect, .. } if crate::items::fires_once(effect, show) => return None,
        ClipContent::Cue { list, cue } => lists.get(list)?.iter().find(|(id, _)| id == cue)?.1.clone(),
        ClipContent::Look { look } => Cue {
            recipes: vec![RecipeRef::Look { look: look.clone() }],
            ..Cue::default()
        },
        ClipContent::Effect { .. } => Cue {
            recipes: crate::matricks::EffectPlay::of(c.content, c.phase)
                .map(|effect| effect.recipe(target.clone(), show, &stage.trick_presets))
                .into_iter()
                .collect(),
            ..Cue::default()
        },
        ClipContent::Preset { kind, name, .. } => {
            let on = target.clone().unwrap_or_else(everyone);
            match kind {
                PresetKind::Colour if show.palettes.splits.iter().any(|split| &split.name == name) => Cue {
                    recipes: vec![RecipeRef::Inline(Recipe::new(on, RecipeApply::Split(Ref::Named(name.clone()))))],
                    ..Cue::default()
                },
                PresetKind::Colour => Cue {
                    recipes: vec![RecipeRef::Inline(Recipe::new(on, RecipeApply::Color(Ref::Named(name.clone()))))],
                    ..Cue::default()
                },
                PresetKind::Position => Cue {
                    recipes: vec![RecipeRef::Inline(Recipe::new(
                        on,
                        RecipeApply::FocusPoint(Ref::Named(name.clone())),
                    ))],
                    ..Cue::default()
                },
                PresetKind::Set => return None,
                PresetKind::Beam => {
                    let beam = beams.get(name)?;
                    let chans = light_patch::selection::resolve_with(&on, show.groups, show.rig, show.roles);
                    Cue {
                        values: chans
                            .into_iter()
                            .flat_map(|chan| {
                                beam.values.iter().map(move |(attr, value)| CueValue {
                                    chan,
                                    attr: attr.clone(),
                                    value: *value,
                                })
                            })
                            .collect(),
                        ..Cue::default()
                    }
                }
            }
        }
        // A press is the desk's to play (`desk-items` resolves it).
        ClipContent::Item { .. } | ClipContent::Press { .. } => return None,
    };
    let mut player = CuePlayer::new(vec![crate::matricks::fanned(cue, c.fan)]);
    player.set_clock(take_at);
    player.go(show);
    player.prepare(show);
    let on = target.as_ref().map(|selection| {
        let mut chans = light_patch::selection::resolve_with(selection, show.groups, show.rig, show.roles);
        chans.sort_unstable();
        chans.dedup();
        chans
    });
    Some((player, on))
}

impl Stack {
    /// The player showing the take under `position` (timeline second
    /// `at`), put at that time; `None` before the first take. Allocates
    /// nothing.
    fn at(&mut self, position: show::Bars, at: Seconds) -> Option<&mut CuePlayer> {
        let take = self.landed.first()?.index_at(position)?;
        #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
        let since = (at.0 - self.starts.get(take)?) as f32;
        match self.fading.get_mut(take) {
            Some(Some(fading)) if since < self.fades[take] => {
                fading.set_elapsed(since.max(0.0));
                Some(fading)
            }
            _ => self.landed.get_mut(take),
        }
    }
}

/// Each item's cue stack: its takes as cues at their places
/// (`items::stack_cues`), played forward over the frame grid as the cue
/// list is (`live::landed`: the clock set and the player sought at each
/// frame a take first shows), a copy kept as each lands; and, for a take
/// that crossfades, the one before it taken on at its start. Every one
/// prepared.
///
/// On the show's own time, from `start` (`items::show_start`). From
/// `before` (the build before's, at this rate and start), the takes it
/// left that this list's cues don't change kept as they were, and the
/// play-through resumed from the last of them.
fn stacks(
    stage: &Stage,
    items: &[(Item, LightingItem)],
    tempo: &TempoMap,
    song: &song_map::TempoMap,
    (rate, hz, start): (SampleRate, u32, f64),
    before: Option<&PlayedStack>,
) -> Vec<Stack> {
    let mut out = Vec::new();
    let all: Vec<(&Item, &LightingItem)> = items.iter().map(|(item, read)| (item, read)).collect();
    // One stack for every item: the show's (`items::folded`).
    if let Some(fold) = crate::items::folded(&all, tempo) {
        let (item, read) = (&fold.item, &fold.read);
        let Some(stack) = crate::items::stack_cues(stage, item, read, tempo, song) else {
            return out;
        };
        let crate::items::StackCues {
            cues,
            starts,
            fades,
            clips,
        } = stack;
        let mut clips: Vec<(usize, ClipId)> = clips
            .iter()
            .filter_map(|id| fold.from.get((id.0 as usize).checked_sub(1)?).copied())
            .collect();
        clips.sort_unstable();
        let takes = cues.len();
        let before = before.filter(|before| before.rate == rate && before.hz == hz && before.start.total_cmp(&start).is_eq());
        let kept = before.map_or(0, |before| kept_takes(before.landed.first().map_or(&[], CuePlayer::cues), &cues));
        let mut player = CuePlayer::new(cues);
        let empty = player.clone();
        let mut landed: Vec<Option<CuePlayer>> = vec![None; takes];
        let mut landed_at: Vec<Option<u64>> = vec![None; takes];
        let last = starts.last().copied().unwrap_or(0.0).min(item.end());
        let mut current: Option<usize> = None;
        let mut frames = crate::items::stack_frames(item, last, rate, hz);
        if let Some(before) = before {
            for take in 0..kept {
                landed_at[take] = before.landed_at[take];
                if landed_at[take].is_some() {
                    let mut kept = before.landed[take].clone();
                    kept.resume_with(&empty);
                    landed[take] = Some(kept);
                }
            }
            // On from the last take kept that landed, as it landed.
            if let Some((take, at)) = (0..kept).rev().find_map(|take| Some((take, landed_at[take]?))) {
                player.clone_from(landed[take].as_ref().unwrap_or(&empty));
                current = Some(take);
                frames = at + 1..=*frames.end();
            }
        }
        for k in frames {
            let at = seconds_of(k, rate, hz);
            let position = bars_at(tempo, at);
            let now = player.index_at(position);
            if now == current {
                continue;
            }
            current = now;
            let speeds = crate::items::speeds_at(tempo, at);
            let show = Show {
                tempo: Some(song),
                ..stage.show(&speeds)
            };
            player.set_clock(take_time(at.0 - start));
            player.seek(position, &show);
            if let Some(i) = now
                && landed.get(i).is_some_and(Option::is_none)
            {
                landed[i] = Some(player.clone());
                landed_at[i] = Some(k);
            }
        }
        let mut landed: Vec<CuePlayer> = landed.into_iter().map(|slot| slot.unwrap_or_else(|| empty.clone())).collect();
        let mut fading = Vec::with_capacity(takes);
        for (i, fade) in fades.iter().enumerate() {
            if *fade <= 0.0 {
                fading.push(None);
                continue;
            }
            if let Some(Some(was)) = before.filter(|_| i < kept).and_then(|before| before.fading.get(i)) {
                let mut was = was.clone();
                was.resume_with(&empty);
                fading.push(Some(was));
                continue;
            }
            let speeds = crate::items::speeds_at(tempo, Seconds(starts[i]));
            let show = Show {
                tempo: Some(song),
                ..stage.show(&speeds)
            };
            // From where the take before had got to, when it was still fading.
            let going = i.checked_sub(1).and_then(|b| {
                let since = crate::items::runs_into(&starts, &fades, b)?;
                let mut before: CuePlayer = fading.get(b)?.clone()?;
                before.set_elapsed(since);
                Some(before)
            });
            // Else as the take before had arrived; one no frame landed on
            // (shorter than a frame) is played to its end here.
            let arrived = || {
                let b = i.checked_sub(1)?;
                let on = (0..=b).rev().find(|take| landed_at[*take].is_some());
                let mut before = on.map_or(&empty, |take| &landed[take]).clone();
                before.jump_to_end_of(b, &show);
                Some(before)
            };
            let mut before = going.or_else(arrived).unwrap_or_else(|| empty.clone());
            // The fade is from what that shows, whatever its own had been.
            before.pin();
            before.set_clock(take_time(starts[i] - start));
            before.go(&show);
            before.prepare(&show);
            fading.push(Some(before));
        }
        let speeds = default_speeds();
        let show = Show {
            tempo: Some(song),
            ..stage.show(&speeds)
        };
        for player in landed.iter_mut().skip(kept) {
            player.prepare(&show);
        }
        out.push(Stack {
            clips,
            starts,
            fades,
            landed,
            fading,
            landed_at,
        });
    }
    out
}

/// How many takes of a stack whose cues were `was` land as they did
/// with `now`'s: those whose cues up to them and
/// [`light_show::cue::LOOK_AHEAD`] past them are alike (all of them
/// when the lists are).
fn kept_takes(was: &[Cue], now: &[Cue]) -> usize {
    let alike = was.iter().zip(now).take_while(|(was, now)| was == now).count();
    if alike == was.len() && alike == now.len() {
        alike
    } else {
        alike.saturating_sub(light_show::cue::LOOK_AHEAD)
    }
}

#[cfg(test)]
mod tests {
    use light_show::cue::LOOK_AHEAD;

    use super::*;

    fn cues(names: &[&str]) -> Vec<Cue> {
        names
            .iter()
            .map(|name| Cue {
                name: (*name).to_string(),
                ..Cue::default()
            })
            .collect()
    }

    #[test]
    fn the_takes_kept_are_those_before_a_change_less_the_look_ahead() {
        let was: Vec<String> = (0..LOOK_AHEAD + 20).map(|n| format!("{n}")).collect();
        let was: Vec<&str> = was.iter().map(String::as_str).collect();
        assert_eq!(kept_takes(&cues(&was), &cues(&was)), was.len(), "nothing changed: every take");
        let mut now = was.clone();
        now[LOOK_AHEAD + 10] = "changed";
        assert_eq!(kept_takes(&cues(&was), &cues(&now)), 10);
        now.truncate(LOOK_AHEAD + 5);
        assert_eq!(
            kept_takes(&cues(&was), &cues(&now)),
            5,
            "a shorter list: the ones before its end less the look-ahead"
        );
        assert_eq!(kept_takes(&cues(&was[..3]), &cues(&now)), 0);
    }
}
