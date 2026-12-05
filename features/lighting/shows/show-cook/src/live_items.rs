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

use dmx_encode::encode_in;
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
    taken: Option<f32>,
    /// An effect that only moves relatively ([`crate::items::moves_relatively`]):
    /// its pan and tilt are offsets from the rest, added over the frame's.
    relative: bool,
    /// An effect played over what the layers below show (`items::modulates`).
    modulates: bool,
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
    /// A cue taken by hand (GO, back, go to), over every clip.
    hand: Option<HandTake>,
    /// Every clip that can play, by item and path.
    clips: Vec<Prepared>,
    /// Each item's cue stack, by item.
    stacks: Vec<Stack>,
    /// The hit clips, each a trigger at its clip's start: old Studio's
    /// trigger bus, advanced frame by frame with the playhead.
    triggers: TriggerBus,
    /// The frame evaluated last, to tell a jump from play.
    last_k: Option<u64>,
    silent: bool,
}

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
    arena: Arena,
    frame: Frame,
}

/// A copy (a setlist song's lights built ahead, offered each time the song
/// comes in, kept for the next): everything as it is, with an arena of its
/// own as big (it's a frame's scratch, emptied every frame).
impl Clone for ItemLights {
    fn clone(&self) -> ItemLights {
        ItemLights {
            state: self.state.clone(),
            safety: self.safety.clone(),
            reading: self.reading.clone(),
            byte_safety: self.byte_safety.clone(),
            arena: Arena::with_capacity(self.arena.allocated_bytes()),
            frame: self.frame.clone(),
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
    /// The cue taken by hand, if one is (list, cue): played over the items.
    pub hand: Option<(show::CueListId, show::CueId)>,
}

/// What a contribution found in a frame plays from.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    /// A prepared clip, by index.
    Clip(usize),
    /// An item's cue stack, by index.
    Stack(usize),
}

/// One contribution found in a frame: what it plays from, where in its
/// content it is, and how it stacks.
#[derive(Clone, Copy)]
struct Found {
    clip: Source,
    at: f64,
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
        ItemLights::make(playing, Some(0))
    }

    /// [`ItemLights::build`] with the working memory the build before
    /// needed (`at_least`, [`ItemLights::working_memory`]): a rebuild after
    /// an edit sizes it from a few frames and never below what the show
    /// has needed, so a player rebuilding on every edit doesn't evaluate a
    /// spread of the whole show each time (#1149: a press placed took
    /// seconds on Room 138).
    #[must_use]
    pub fn rebuild(playing: &PlayingItems<'_>, at_least: usize) -> ItemLights {
        ItemLights::make(playing, Some(at_least))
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
        ItemLights::make(playing, None)
    }

    /// `sized`: the working memory sized for the real-time thread, at least
    /// this; `None`: grown as frames need.
    fn make(playing: &PlayingItems<'_>, sized: Option<usize>) -> ItemLights {
        let PlayingItems { stage, lists, items, tempo, rate, hz, hand } = playing;
        let items: Vec<(Item, LightingItem)> = items
            .iter()
            .filter(|item| item.kind == lighting_item::KIND)
            .filter_map(|item| LightingItem::from_data(&item.data).map(|read| (item.clone(), stage.looks_named(read))))
            .collect();
        let song = crate::list::song_tempo(tempo);
        let clips = prepare(stage, lists, &items, tempo);
        let stacks = stacks(stage, &items, tempo, &song, *rate, *hz);
        let triggers = hits(stage, &items, tempo, &song);
        let hand = hand.and_then(|(list, cue)| {
            let taken = lists.get(&list)?.iter().find(|(id, _)| *id == cue)?.1.clone();
            #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
            let bpm = tempo.tempo_at(Seconds(0.0)) as f32;
            let mut speeds = default_speeds();
            speeds.insert("Song".to_string(), bpm);
            let show = stage.show(&speeds);
            let mut player = CuePlayer::new(vec![taken]);
            player.go(&show);
            player.prepare(&show);
            Some(HandTake { cue: (list, cue), player, elapsed: 0.0 })
        });
        let end = items.iter().map(|(item, _)| item.end()).fold(0.0, f64::max);
        let state = State {
            stage: stage.clone(),
            defaults: GlobalMap::collect(stage.defaults.iter().map(|(k, v)| (k.clone(), *v))),
            tempo: (*tempo).clone(),
            song,
            rate: *rate,
            hz: *hz,
            speeds: default_speeds(),
            items,
            clips,
            stacks,
            hand,
            triggers,
            last_k: None,
            silent: false,
        };
        let frame = Frame::new(&stage.table.universes());
        let mut trial = ItemLights {
            safety: None,
            byte_safety: Vec::new(),
            reading: light_safety_engine::SafetyReading::default(),
            state: state.clone(),
            arena: Arena::new(),
            frame: frame.clone(),
        };
        let Some(at_least) = sized else {
            // Off the audio thread: its working memory grows as frames need.
            return trial;
        };
        // The most a frame needs, from 256 frames spread through the show
        // (twice that, and never less than the build before needed).
        let frames = crate::list::frames_for(end, *rate, *hz) + 1;
        let stride = (frames / 256).max(4);
        let mut most = at_least / 2;
        for k in (0..frames).step_by(usize::try_from(stride).unwrap_or(4)) {
            trial.evaluate(k);
            most = most.max(trial.arena.allocated_bytes());
        }
        ItemLights {
            safety: None,
            byte_safety: Vec::new(),
            reading: light_safety_engine::SafetyReading::default(),
            state,
            arena: Arena::with_capacity(most.saturating_mul(2).max(1 << 20)),
            frame,
        }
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
            clips: Vec::new(),
            stacks: Vec::new(),
            hand: None,
            triggers: TriggerBus::new(Vec::new()),
            last_k: None,
            silent: true,
        };
        ItemLights {
            safety: None,
            byte_safety: Vec::new(),
            reading: light_safety_engine::SafetyReading::default(),
            state,
            arena: Arena::new(),
            frame: Frame::new(&[]),
        }
    }

    /// These lights with a safety stage: every frame clamped by `rules`
    /// (the strobe ceiling, protected fixtures, panic) before it's encoded.
    /// Built on the control side; a frame allocates nothing.
    #[must_use]
    pub fn with_safety(mut self, rules: &light_safety::SafetyRules) -> ItemLights {
        let stage = self.state.stage.clone();
        let state = light_safety_engine::SafetyState::for_rules(rules, stage.table.iter().map(|(chan, _)| chan), |selection| {
            light_patch::selection::resolve_with(selection, &stage.groups, &stage.rig, &stage.roles)
        });
        self.safety = Some((rules.clone(), state));
        let mut dimmers: std::collections::BTreeMap<usize, Vec<usize>> = std::collections::BTreeMap::new();
        for (_, patched) in stage.table.iter() {
            for (offset, attribute) in &patched.map.channels {
                if *attribute != Attribute::Dimmer {
                    continue;
                }
                for address in patched.addresses() {
                    if let Some(slot) = self.frame.numbers.iter().position(|n| *n == address.universe && address.universe != 0) {
                        dimmers.entry(slot).or_default().push(usize::from(address.start_channel.saturating_sub(1).saturating_add(*offset)));
                    }
                }
            }
        }
        self.byte_safety = dimmers
            .into_iter()
            .map(|(slot, mut at)| {
                at.sort_unstable();
                at.dedup();
                let state = light_safety_engine::SafetyState::for_channels(at.len());
                (slot, at, state)
            })
            .collect();
        self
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
        let again = self.state.last_k == Some(k);
        let jumped = self.state.last_k.is_none_or(|last| last + 1 != k) && !again;
        self.state.last_k = Some(k);
        if jumped {
            self.state.replay_hits(k, &mut self.arena);
        }
        self.arena.reset();
        let alloc = Alloc::Arena(&self.arena);
        #[expect(clippy::cast_precision_loss, reason = "frames a second")]
        let frame_seconds = 1.0 / self.state.hz.max(1) as f32;
        let State {
            stage,
            defaults,
            tempo,
            song,
            speeds,
            items,
            clips,
            stacks,
            hand,
            triggers,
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
        #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
        let clock = at.0 as f32;
        // The hits: what rings, added over everything below.
        if !again {
            triggers.advance(bars_at(tempo, at), clock);
        }
        let ringing = triggers.output_in(&show, clock);
        // Every contribution, in stacking order: by priority, then items
        // and their clips as walked (a stable sort, by insertion).
        let mut found: List<'_, Found> = alloc.list();
        let nested = |id: ItemId, f: &mut dyn FnMut(&LightingItem)| {
            if let Some((_, read)) = items.iter().find(|(item, _)| item.id == id) {
                f(read);
            }
        };
        for (index, (item, read)) in items.iter().enumerate() {
            read.visit(item, at, tempo, &nested, &mut |c: ContributionRef<'_>| {
                let stacked = match c.path {
                    [id] => stacks.iter().position(|s| s.clips.binary_search(&(index, *id)).is_ok()),
                    _ => None,
                };
                let clip = match stacked {
                    // The stack plays once, where its first clip is.
                    Some(s) if found.iter().any(|f| f.clip == Source::Stack(s)) => return,
                    Some(s) => Source::Stack(s),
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
                        level: c.level,
                        fade: c.fade,
                        blend: c.blend,
                        priority: c.priority,
                    },
                );
            });
        }
        // Within a priority, an effect after what it plays over.
        found.sort_by_key(|f| (f.priority, matches!(f.clip, Source::Clip(clip) if clips[clip].modulates)));
        let seconds_per_beat = 60.0 / bpm.max(1.0);
        let mut out: Map<'_, (ChanId, Attribute), f32> = alloc.map();
        let mut intents = alloc.map();
        let mut dimmed: Map<'_, ChanId, u8> = alloc.map();
        let (none, floor) = (alloc.set(), alloc.map());
        let position = bars_at(tempo, at);
        // Relative movers' pan and tilt offsets, added over the frame's once
        // every contribution is in (whatever its lane, it moves the aim).
        let mut moved: Map<'_, (ChanId, Attribute), f32> = alloc.map();
        for found in &found {
            let mut relative = false;
            let mut modulates = false;
            // Fixtures this effect recoloured: their colour is its triple.
            let mut recoloured = alloc.set();
            let (player, on) = match found.clip {
                Source::Clip(clip) => {
                    let prepared = &mut clips[clip];
                    relative = prepared.relative;
                    modulates = prepared.modulates;
                    #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
                    let elapsed = (found.at * seconds_per_beat) as f32;
                    prepared.player.set_elapsed(elapsed);
                    (&mut prepared.player, prepared.on.as_deref())
                }
                Source::Stack(s) => match stacks[s].at(position, at) {
                    Some(player) => (player, None),
                    None => continue,
                },
            };
            player.set_clock(clock);
            // An effect plays over what the layers below show: its steps'
            // deltas move their level and colour (#1149: a desk FX column's
            // chase held the wall bars at their level, or dark without one).
            let mut below = alloc.map();
            if modulates {
                below.extend(defaults.get().iter().map(|(k, v)| (k.clone(), *v)));
                below.extend(out.iter().map(|(k, v)| (k.clone(), *v)));
            }
            let (values, own) = player.output_in(&show, &none, if modulates { &below } else { &floor });
            let plays = |chan: &ChanId| on.is_none_or(|on| on.binary_search(chan).is_ok());
            #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
            let level = found.level as f32;
            #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
            let fade = found.fade as f32;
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
                    out.insert(key, moved);
                    continue;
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
                        let below = out.get(&key).copied().unwrap_or_else(|| defaults.get().get(&key).copied().unwrap_or(0.0));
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
            for chan in recoloured.iter() {
                intents.remove(chan);
            }
        }
        for (key, offset) in moved.iter() {
            let base = out.get(key).copied().unwrap_or_else(|| defaults.get().get(key).copied().unwrap_or(0.0));
            out.insert(key.clone(), base + offset);
        }
        // The hand take, over everything: the latest for what it sets, the
        // higher of the two for a dimmer.
        if let Some(hand) = hand.as_mut() {
            hand.elapsed += wall_dt.max(0.0);
            hand.player.set_elapsed(hand.elapsed);
            hand.player.set_clock(clock);
            let (values, own) = hand.player.output_in(&show, &none, &floor);
            for (key, value) in values {
                if key.1 == Attribute::Dimmer {
                    let slot = out.entry(key).or_insert(value);
                    *slot = slot.max(value);
                } else {
                    out.insert(key, value);
                }
            }
            intents.extend(own);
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
            if matches!(attr, Attribute::ColorAdd { .. }) {
                intents.remove(chan);
            }
        }
        // Hits sum over everything: two landing together are two hits.
        for (key, delta) in ringing {
            *out.entry(key).or_insert(0.0) += delta;
        }
        triggers.retire(&show, clock);
        let parked = std::collections::BTreeMap::new();
        if let Some((rules, safety)) = self.safety.as_mut() {
            self.reading = light_safety_engine::clamp(&mut out, rules, safety, frame_seconds);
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
        if let Some((rules, _)) = self.safety.as_ref() {
            for (slot, dimmers, state) in &mut self.byte_safety {
                light_safety_engine::clamp_dimmer_bytes(&mut frame.levels[*slot], dimmers, rules, state, frame_seconds);
            }
        }
        &self.frame
    }
}

impl crate::tick::Evaluate for ItemLights {
    type Hand = ();
    fn evaluate(&mut self, k: u64, wall_dt: f32) -> &Frame {
        ItemLights::evaluate_with(self, k, wall_dt)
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
            new.elapsed = old.elapsed;
        }
    }
    fn take_hand(&mut self, (): &mut ()) {}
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
        self.triggers.locate(bars_at(&self.tempo, seconds_of(from.saturating_sub(1), self.rate, self.hz)));
        for j in from..k {
            let at = seconds_of(j, self.rate, self.hz);
            #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
            let (clock, bpm) = (at.0 as f32, self.tempo.tempo_at(at) as f32);
            if let Some(song) = self.speeds.get_mut("Song") {
                *song = bpm;
            }
            self.triggers.advance(bars_at(&self.tempo, at), clock);
            arena.reset();
            let show = Show {
                tempo: Some(&self.song),
                alloc: Alloc::Arena(arena),
                ..self.stage.show(&self.speeds)
            };
            self.triggers.retire(&show, clock);
        }
    }
}

/// How near an item's edge, in seconds, a time counts as on it.
const EDGE: f64 = 1e-6;

/// Hits are placed to a millionth of a beat.
const BEAT_GRID: f64 = 1e6;

/// The hit clips of `items` as triggers, each at its clip's start on its
/// target, its shape the library's FX palette of that name. A hit whose
/// shape isn't in the library is left out.
fn hits(stage: &Stage, items: &[(Item, LightingItem)], tempo: &TempoMap, song: &song_map::TempoMap) -> TriggerBus {
    let mut triggers = Vec::new();
    for (item, read) in items {
        let origin = tempo.beats_at(Seconds(item.position - item.offset)).0;
        for lane in read.lanes.iter().filter(|lane| !lane.muted) {
            for clip in read.clips_in_order(lane.id).filter(|clip| !clip.muted) {
                let ClipContent::Effect { effect, .. } = &clip.content else { continue };
                let Some(target) = clip.target.as_ref().or(lane.target.as_ref()) else { continue };
                let Some(shape) = stage.profile.effects.get(effect).filter(|shape| shape.timing.once) else { continue };
                // To a millionth of a beat: hits on the same beat in two
                // items (each item's start a rounding off) land together,
                // so they ring in track order, as hits on one item's lanes do.
                let beats = (origin + clip.start / item.rate.max(f64::MIN_POSITIVE)) * BEAT_GRID;
                let at = tempo.seconds_at(time::Beats(beats.round() / BEAT_GRID));
                // Beats and back can land a hair before the item's start: a
                // hit on its first beat is in it.
                if at.0 < item.position - EDGE || at.0 >= item.end() - EDGE {
                    continue;
                }
                let bars = bars_at(tempo, at);
                let mut recipe = shape.clone();
                recipe.target = target.selection();
                let trigger = serde_json::json!({
                    "at": { "bar": bars.bar, "beat": bars.beat },
                    "name": effect,
                    "hold": false,
                    "recipe": recipe,
                });
                triggers.extend(serde_json::from_value::<light_show::Trigger>(trigger).ok());
            }
        }
    }
    let mut bus = TriggerBus::new(triggers);
    let speeds = default_speeds();
    bus.prepare(&Show {
        tempo: Some(song),
        ..stage.show(&speeds)
    });
    bus
}

/// The cues a palettes clip is played as: the clips it follows on its lane,
/// oldest first (each that tracks reaching back to the one before), then
/// its own, each a cue that blocks unless its clip tracks, fading over its
/// clip's fade in at `bpm`.
fn chain<'c>(read: &'c LightingItem, clip: &'c lighting_item::Clip, on: &patch::Selection, show: &Show<'_>, stage: &Stage, bpm: f64) -> (Vec<Cue>, Vec<&'c lighting_item::Clip>) {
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
            let fade_secs = (c.fade_in * 60.0 / bpm.max(1.0)) as f32;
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
fn prepare(stage: &Stage, lists: &Lists, items: &[(Item, LightingItem)], tempo: &TempoMap) -> Vec<Prepared> {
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
        let origin = tempo.beats_at(Seconds(item.position - item.offset)).0;
        let taken_at = |clip: &lighting_item::Clip| take_time(tempo.seconds_at(time::Beats(origin + clip.start / item.rate.max(f64::MIN_POSITIVE))).0);
        read.leaves(&nested, &mut |c: ContributionRef<'_>| {
            let own = match c.path {
                [id] => read.clip(*id),
                _ => None,
            };
            // A clip of the cue stack plays in it.
            if own.is_some_and(lighting_item::Clip::stacks) {
                return;
            }
            // A clip of the item itself that follows another plays as the
            // chain of them, as a cue list takes each cue in turn.
            if let [id] = c.path
                && c.content.is_set()
                && let Some(clip) = read.clip(*id)
                && read.follows(clip).is_some()
            {
                let everyone = || patch::Selection::Chans(show.rig.fixtures().iter().map(|f| f.chan).collect());
                let on = c.target.map_or_else(everyone, palette::Target::selection);
                let bpm = tempo.tempo_at(tempo.seconds_at(time::Beats(origin + clip.start)));
                let (cues, from) = chain(read, clip, &on, &show, stage, bpm);
                let mut player = CuePlayer::new(cues.clone());
                for before in &from {
                    player.set_clock(taken_at(before));
                    player.go(&show);
                }
                player.prepare(&show);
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
                });
                return;
            }
            let taken_time = own.map(taken_at);
            let relative = matches!(c.content, ClipContent::Effect { effect, .. } if crate::items::moves_relatively(effect, &show));
            if let Some((player, on)) = taken(&c, lists, &show, stage, taken_time.unwrap_or(0.0)) {
                clips.push(Prepared {
                    item: index,
                    path: c.path.to_vec(),
                    player,
                    on,
                    taken: taken_time,
                    relative,
                    modulates: crate::items::modulates(c.content, &show),
                });
            }
        });
    }
    clips.sort_by(|a, b| (a.item, &a.path).cmp(&(b.item, &b.path)));
    clips.dedup_by(|a, b| a.item == b.item && a.path == b.path);
    clips
}

/// One clip's content as a cue player that has taken it, prepared, and who
/// it plays on (`items::content`'s cue, made once). `None` for content
/// that names nothing there is.
fn taken(c: &ContributionRef<'_>, lists: &Lists, show: &Show<'_>, stage: &Stage, take_at: f32) -> Option<(CuePlayer, Option<Vec<ChanId>>)> {
    let beams = &stage.beams;
    let target = c.target.map(palette::Target::selection);
    let everyone = || patch::Selection::Chans(show.rig.fixtures().iter().map(|f| f.chan).collect());
    let cue = match c.content {
        ClipContent::Preset { kind: PresetKind::Set, .. } => crate::items::palettes_cue(stage.set_of(c.content)?, target.clone().unwrap_or_else(everyone), c.phase, show, stage),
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
                    recipes: vec![RecipeRef::Inline(Recipe::new(on, RecipeApply::FocusPoint(Ref::Named(name.clone()))))],
                    ..Cue::default()
                },
                PresetKind::Set => return None,
                PresetKind::Beam => {
                    let beam = beams.get(name)?;
                    let chans = light_patch::selection::resolve_with(&on, show.groups, show.rig, show.roles);
                    Cue {
                        values: chans
                            .into_iter()
                            .flat_map(|chan| beam.values.iter().map(move |(attr, value)| CueValue { chan, attr: attr.clone(), value: *value }))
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
fn stacks(stage: &Stage, items: &[(Item, LightingItem)], tempo: &TempoMap, song: &song_map::TempoMap, rate: SampleRate, hz: u32) -> Vec<Stack> {
    let mut out = Vec::new();
    let all: Vec<(&Item, &LightingItem)> = items.iter().map(|(item, read)| (item, read)).collect();
    // One stack for every item: the show's (`items::folded`).
    if let Some(fold) = crate::items::folded(&all, tempo) {
        let (item, read) = (&fold.item, &fold.read);
        let Some(stack) = crate::items::stack_cues(stage, item, read, tempo, song) else { return out };
        let crate::items::StackCues { cues, starts, fades, clips } = stack;
        let mut clips: Vec<(usize, ClipId)> = clips.iter().filter_map(|id| fold.from.get((id.0 as usize).checked_sub(1)?).copied()).collect();
        clips.sort_unstable();
        let takes = cues.len();
        let mut player = CuePlayer::new(cues);
        let empty = player.clone();
        let mut landed: Vec<Option<CuePlayer>> = vec![None; takes];
        let last = starts.last().copied().unwrap_or(0.0).min(item.end());
        let mut current: Option<usize> = None;
        for k in crate::items::stack_frames(item, last, rate, hz) {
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
            player.set_clock(take_time(at.0));
            player.seek(position, &show);
            if let Some(i) = now
                && landed.get(i).is_some_and(Option::is_none)
            {
                landed[i] = Some(player.clone());
            }
        }
        let mut landed: Vec<CuePlayer> = landed.into_iter().map(|slot| slot.unwrap_or_else(|| empty.clone())).collect();
        let mut fading = Vec::with_capacity(takes);
        for (i, fade) in fades.iter().enumerate() {
            if *fade <= 0.0 {
                fading.push(None);
                continue;
            }
            let speeds = crate::items::speeds_at(tempo, Seconds(starts[i]));
            let show = Show {
                tempo: Some(song),
                ..stage.show(&speeds)
            };
            let mut before = i.checked_sub(1).and_then(|b| landed.get(b)).cloned().unwrap_or_else(|| empty.clone());
            before.set_clock(take_time(starts[i]));
            before.go(&show);
            before.prepare(&show);
            fading.push(Some(before));
        }
        let speeds = default_speeds();
        let show = Show {
            tempo: Some(song),
            ..stage.show(&speeds)
        };
        for player in &mut landed {
            player.prepare(&show);
        }
        out.push(Stack {
            clips,
            starts,
            fades,
            landed,
            fading,
        });
    }
    out
}
