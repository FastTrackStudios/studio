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

use std::sync::Arc;

use dmx_encode::encode_in;
use fixture::{Attribute, ChanId};
use item::{Item, ItemId};
use light_arena::{Alloc, Arena, GlobalMap, List, Map};
use light_colour::Ref;
use light_show::recipe::RecipeApply;
use light_show::{Cue, CuePlayer, CueValue, Recipe, RecipeRef, Show, SpeedMasters};
use lighting_item::{Blend, ClipContent, ClipId, ContributionRef, LightingItem, PresetKind};
use tempo_map::TempoMap;
use time::{SampleRate, Seconds};

use crate::items::Lists;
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
}

/// What a frame reads and changes, besides its working memory.
#[derive(Clone)]
struct State {
    stage: Arc<Stage>,
    defaults: GlobalMap<(ChanId, Attribute), f32>,
    tempo: TempoMap,
    rate: SampleRate,
    hz: u32,
    speeds: SpeedMasters,
    /// The lighting items, each read.
    items: Vec<(Item, LightingItem)>,
    /// A cue taken by hand (GO, back, go to), over every clip.
    hand: Option<HandTake>,
    /// Every clip that can play, by item and path.
    clips: Vec<Prepared>,
    silent: bool,
}

/// A track's lighting items as they play now, and the memory to evaluate
/// them in.
pub struct ItemLights {
    state: State,
    arena: Arena,
    frame: Frame,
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

/// One contribution found in a frame: its clip, where in its content it
/// is, and how it stacks.
#[derive(Clone, Copy)]
struct Found {
    clip: usize,
    at: f64,
    level: f64,
    blend: Blend,
    priority: u8,
}

impl ItemLights {
    /// Build on the control side: every clip's content taken and prepared,
    /// the rest values, and an arena as big as the items' frames need
    /// (found by evaluating a spread of them here, on a copy).
    #[must_use]
    pub fn build(playing: &PlayingItems<'_>) -> ItemLights {
        let PlayingItems { stage, lists, items, tempo, rate, hz, hand } = playing;
        let items: Vec<(Item, LightingItem)> = items
            .iter()
            .filter(|item| item.kind == lighting_item::KIND)
            .filter_map(|item| LightingItem::from_data(&item.data).map(|read| (item.clone(), read)))
            .collect();
        let clips = prepare(stage, lists, &items, tempo);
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
            rate: *rate,
            hz: *hz,
            speeds: default_speeds(),
            items,
            clips,
            hand,
            silent: false,
        };
        let frame = Frame::new(&stage.table.universes());
        let mut trial = ItemLights {
            state: state.clone(),
            arena: Arena::new(),
            frame: frame.clone(),
        };
        let frames = crate::list::frames_for(end, *rate, *hz) + 1;
        let stride = (frames / 2_000).max(4);
        let mut most = 0;
        for k in (0..frames).step_by(usize::try_from(stride).unwrap_or(4)) {
            trial.evaluate(k);
            most = most.max(trial.arena.allocated_bytes());
        }
        ItemLights {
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
            rate,
            hz,
            speeds: default_speeds(),
            items: Vec::new(),
            clips: Vec::new(),
            hand: None,
            silent: true,
        };
        ItemLights {
            state,
            arena: Arena::new(),
            frame: Frame::new(&[]),
        }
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
        if self.state.silent {
            return &self.frame;
        }
        self.arena.reset();
        let alloc = Alloc::Arena(&self.arena);
        let State {
            stage,
            defaults,
            tempo,
            rate,
            hz,
            speeds,
            items,
            clips,
            hand,
            ..
        } = &mut self.state;
        let at = seconds_of(k, *rate, *hz);
        let bpm = tempo.tempo_at(at);
        if let Some(song) = speeds.get_mut("Song") {
            #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
            let bpm = bpm as f32;
            *song = bpm;
        }
        let show = Show {
            alloc,
            ..stage.show(speeds)
        };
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
                let Ok(clip) = clips.binary_search_by(|p| (p.item, p.path.as_slice()).cmp(&(index, c.path))) else {
                    return;
                };
                let place = found.iter().rposition(|f| f.priority <= c.priority).map_or(0, |p| p + 1);
                found.insert(
                    place,
                    Found {
                        clip,
                        at: c.at,
                        level: c.level,
                        blend: c.blend,
                        priority: c.priority,
                    },
                );
            });
        }
        let seconds_per_beat = 60.0 / bpm.max(1.0);
        #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
        let clock = at.0 as f32;
        let mut out: Map<'_, (ChanId, Attribute), f32> = alloc.map();
        let mut intents = alloc.map();
        let mut dimmed: Map<'_, ChanId, u8> = alloc.map();
        let (none, floor) = (alloc.set(), alloc.map());
        for found in &found {
            let prepared = &mut clips[found.clip];
            #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
            let elapsed = (found.at * seconds_per_beat) as f32;
            prepared.player.set_elapsed(elapsed);
            prepared.player.set_clock(clock);
            let (values, own) = prepared.player.output_in(&show, &none, &floor);
            let on = prepared.on.as_deref();
            let plays = |chan: &ChanId| on.is_none_or(|on| on.binary_search(chan).is_ok());
            #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
            let level = found.level as f32;
            for (key, value) in values {
                if !plays(&key.0) {
                    continue;
                }
                let value = if key.1 == Attribute::Dimmer { value * level } else { value };
                match found.blend {
                    Blend::Ltp if key.1 == Attribute::Dimmer && dimmed.get(&key.0) == Some(&found.priority) => {
                        let slot = out.entry(key).or_insert(value);
                        *slot = slot.max(value);
                    }
                    Blend::Ltp => {
                        if key.1 == Attribute::Dimmer {
                            dimmed.insert(key.0, found.priority);
                        }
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
        let parked = std::collections::BTreeMap::new();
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
        read.leaves(&nested, &mut |c: ContributionRef<'_>| {
            if let Some((player, on)) = taken(&c, lists, &show, &stage.beams) {
                clips.push(Prepared {
                    item: index,
                    path: c.path.to_vec(),
                    player,
                    on,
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
fn taken(
    c: &ContributionRef<'_>,
    lists: &Lists,
    show: &Show<'_>,
    beams: &std::collections::BTreeMap<String, light_show::library::Beam>,
) -> Option<(CuePlayer, Option<Vec<ChanId>>)> {
    let target = c.target.map(lighting_item::Target::selection);
    let everyone = || patch::Selection::Chans(show.rig.fixtures().iter().map(|f| f.chan).collect());
    let cue = match c.content {
        ClipContent::Cue { list, cue } => lists.get(list)?.iter().find(|(id, _)| id == cue)?.1.clone(),
        ClipContent::Look { look } => Cue {
            recipes: vec![RecipeRef::Look { look: look.clone() }],
            ..Cue::default()
        },
        ClipContent::Effect { effect, bars, params } => Cue {
            #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
            recipes: vec![RecipeRef::Named {
                effect: effect.clone(),
                name: None,
                note: None,
                cue_timing: None,
                target: target.clone(),
                bars: bars.map(|b| b as f32),
                tricks: None,
                params: params.iter().map(|(k, v)| (k.clone(), *v as f32)).collect(),
                filter: None,
                speed: None,
            }],
            ..Cue::default()
        },
        ClipContent::Preset { kind, name } => {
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
        ClipContent::Item { .. } => return None,
    };
    let mut player = CuePlayer::new(vec![cue]);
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
