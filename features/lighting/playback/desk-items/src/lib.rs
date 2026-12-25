//! **The desk, live, as a lighting item** (#1149 step 3): what's selected
//! and held on a show's desk ([`playback::Live`]) turned into one lighting
//! item the engine plays with the timeline's, so the desk's columns reach
//! the wire by the same evaluator, blends and safety stage as everything
//! else.
//!
//! - A lane per column, on the column's target, in the desk's order (a
//!   later column on top of an earlier one at the same tier).
//! - A clip per live entry and per held flash, as long as anything plays,
//!   at a priority above every timeline clip ([`priority`]: a look column
//!   at [`LOOK_PRIORITY`], a pin over it, a hit over everything), so a
//!   column overrides what the timeline sets of its family and leaves the
//!   rest; nothing selected, nothing played: the timeline shows through.
//! - What an entry plays ([`content`]): a colour, position or beam palette
//!   as the palettes the show lays by name; an intensity palette as its
//!   level; an FX palette as its effect; a scene by name; an OFF as dark
//!   (an intensity, colour, hit or look column) or as nothing (FX,
//!   position, beam: the timeline's shows); an automation's button as
//!   nothing.
//! - Its parameters ([`playback::Params`]): level as the clip's intensity,
//!   rate as its speed, phase as its phase. An entry's fade waits for
//!   presses that carry their time (#1149 step 5): a desk clip starts with
//!   the timeline. Size is the effect's to read (none does yet).
//!
//! **The timeline's presses** (#1149 step 4): a lighting item's lane that
//! plays a column ([`Lane::column`]) holds presses of its entries
//! ([`ClipContent::Press`]). [`resolve`] makes each the clip a hand
//! selecting that entry makes (the same content, on the column's target),
//! over the press's own time, fades, level, rate and phase: what the
//! timeline presses and what a hand presses light alike. It stays the
//! timeline's: at its own priority as written (at least its tier's on the
//! timeline's scale, [`timeline_priority`]), so a look's presses stack in
//! their item's cue stack, tracking and crossfading as the timeline's
//! looks do; the desk's own clips (a hand's, the automation's) are above
//! every timeline clip ([`priority`]).
//! [`unreachable`] lists what an item plays that no press could.
//!
//! **The override rule** (#1149 step 5, stated in `playback`): a hand's
//! select holds its column from when it was pressed until the column's next
//! press on the timeline, [`playback::HOLD_BARS`] bars where there is none,
//! or until released when locked ([`holds`]). Each hold is a window of the
//! timeline: the hand's clip plays inside it and the timeline's presses of
//! that column are cut out of it ([`resolve`]), so a frame anywhere, played
//! to or sought to, is the rule's without a rebuild per frame.

use std::collections::BTreeMap;

use lighting_item::{Blend, Clip, ClipContent, ClipId, Lane, LaneId, LightingItem, Palettes, PresetKind};
use palette::{Body, PaletteKind, Position};
use playback::{Column, ColumnId, Content, Desk, Entry, Family, HOLD_BARS, Live, Masters, Owner, Params, Tier};
use tempo_map::TempoMap;
use time::Seconds;

/// A look column's priority: above every timeline clip (the timeline's
/// run 2 to 4, Daslight's).
pub const LOOK_PRIORITY: u8 = 10;
/// The priorities under a column's own for what it fades from.
const LEAVING: u8 = playback::LEAVING as u8;
/// A pin column's.
pub const PIN_PRIORITY: u8 = LOOK_PRIORITY + 1 + LEAVING;
/// A hit column's: over everything.
pub const HIT_PRIORITY: u8 = PIN_PRIORITY + 1 + LEAVING;

/// How long a desk clip lasts, beats: longer than anything plays.
pub const FOREVER_BEATS: f64 = 1.0e7;

/// The priority a column of `tier` plays at.
#[must_use]
pub fn priority(tier: Tier) -> u8 {
    match tier {
        Tier::Look => LOOK_PRIORITY,
        Tier::Pin => PIN_PRIORITY,
        Tier::Hit => HIT_PRIORITY,
    }
}

/// The least a timeline press of a column of `tier` plays at, on the
/// timeline's own scale (a look 2, pinned over looks 3, a hit 4: Daslight's
/// and the lighting lens's).
#[must_use]
pub fn timeline_priority(tier: Tier) -> u8 {
    match tier {
        Tier::Look => lighting_item::NORMAL_PRIORITY,
        Tier::Pin => lighting_item::NORMAL_PRIORITY + 1,
        Tier::Hit => lighting_item::NORMAL_PRIORITY + 2,
    }
}

/// What `entry` of a column of `family` plays, with the show's `palettes`;
/// none when it plays nothing (an automation's button, an OFF of a family
/// whose rest is the timeline's, a palette the show doesn't have).
#[must_use]
pub fn content(entry: &Entry, family: Family, palettes: &palette::Palettes) -> Option<ClipContent> {
    let set = |palettes: Palettes| ClipContent::Preset {
        kind: PresetKind::Set,
        name: entry.name.clone(),
        palettes,
    };
    match &entry.content {
        Content::Nothing => None,
        Content::Off => match family {
            Family::Intensity | Family::Colour | Family::Hit | Family::Look | Family::Special => Some(set(Palettes {
                level: Some(0.0),
                ..Palettes::default()
            })),
            Family::Fx | Family::Position | Family::Beam | Family::Auto => None,
        },
        Content::Scene { scene } => Some(ClipContent::Preset {
            kind: PresetKind::Set,
            name: scene.clone(),
            palettes: Palettes::default(),
        }),
        Content::Palette { palette } => match palette.kind {
            PaletteKind::Colour => Some(set(Palettes {
                colour: Some(palette.name.clone()),
                ..Palettes::default()
            })),
            PaletteKind::Beam => Some(set(Palettes {
                beam: Some(palette.name.clone()),
                ..Palettes::default()
            })),
            PaletteKind::Position => match palettes.find(palette).map(|p| &p.body) {
                Some(Body::Position(Position::Direction { x, y, z })) => Some(set(Palettes {
                    direction: Some(patch::Vec3 { x: *x, y: *y, z: *z }),
                    ..Palettes::default()
                })),
                Some(Body::Position(Position::FocusPoint { .. } | Position::PanTilt { .. })) => Some(set(Palettes {
                    position: Some(palette.name.clone()),
                    ..Palettes::default()
                })),
                _ => None,
            },
            PaletteKind::Intensity => match palettes.find(palette).map(|p| &p.body) {
                Some(Body::Intensity(intensity)) => Some(set(Palettes {
                    level: Some(f64::from(intensity.level)),
                    ..Palettes::default()
                })),
                _ => None,
            },
            PaletteKind::Fx => match palettes.find(palette).map(|p| &p.body) {
                Some(Body::Fx(fx)) => Some(ClipContent::Effect {
                    effect: fx.effect.clone(),
                    bars: fx.bars,
                    params: fx.params.clone(),
                    tricks: None,
                    trick_preset: fx.trick_preset.clone(),
                    timing: lighting_item::TimingOverride::default(),
                }),
                _ => None,
            },
        },
    }
}

/// One clip of `column`'s lane playing `content` with `params`, numbered
/// `id`, from beat `start` for `length`, fading in over `fade` beats. An
/// effect's column takes the busk's masters: its speed times the FX speed,
/// its intensity times the FX size (the clip has no size of its own).
fn clip(
    id: u32,
    column: &Column,
    content: ClipContent,
    params: &Params,
    masters: &Masters,
    (start, length): (f64, f64),
    fade: f64,
) -> Clip {
    let fx = column.family == Family::Fx;
    let (size, speed) = if fx { (masters.fx_size, masters.fx_speed) } else { (1.0, 1.0) };
    Clip {
        intensity: f64::from((params.level * size).clamp(0.0, 1.0)),
        speed: f64::from((params.rate * speed).clamp(0.125, 8.0)),
        phase: f64::from(params.phase / 360.0).clamp(0.0, 1.0),
        blend: Blend::Ltp,
        priority: priority(column.tier),
        fade_in: fade.clamp(0.0, length),
        ..Clip::new(ClipId(id), LaneId(column.id.0), start, length, content)
    }
}

/// A hold of the override rule: from `since` until `until` seconds of the
/// timeline (`until` infinite: until released).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hold {
    pub since: f64,
    pub until: f64,
    /// Seconds it fades in over, from `since`.
    pub fade: f64,
    /// Where the timeline's own presses stop: once it has faded in over
    /// them, or at `since` when it fades in over what a hand had there.
    pub cut: f64,
}

/// Every column someone other than the timeline holds, and when.
pub type Holds = BTreeMap<ColumnId, Hold>;

/// Where a timeline item's content is: its beats as seconds and back.
#[derive(Debug, Clone, Copy)]
struct Place {
    /// The tempo map's beat where its content starts.
    origin: f64,
    rate: f64,
}

impl Place {
    fn of(item: &item::Item, tempo: &TempoMap) -> Place {
        Place {
            origin: lighting_item::beats_from(tempo, lighting_item::content_start(item)),
            rate: item.rate,
        }
    }

    fn seconds(self, beat: f64, tempo: &TempoMap) -> f64 {
        lighting_item::seconds_from(tempo, self.origin + beat / self.rate)
    }

    /// Beat of the content at `seconds`; infinite stays infinite.
    fn beat(self, seconds: f64, tempo: &TempoMap) -> f64 {
        if seconds.is_finite() {
            (tempo.beats_at(Seconds(seconds)).0 - self.origin) * self.rate
        } else {
            seconds
        }
    }
}

/// When each column's presses start on the timeline, in seconds, by start:
/// every press of `items` (lighting items on the timeline, not muted) on a
/// lane that plays a column, inside its item. A column a lane plays with
/// no press in it is there, with none.
#[must_use]
pub fn press_starts(items: &[item::Item], tempo: &TempoMap) -> BTreeMap<ColumnId, Vec<f64>> {
    let mut starts: BTreeMap<ColumnId, Vec<f64>> = BTreeMap::new();
    for item in items.iter().filter(|item| item.kind == lighting_item::KIND && !item.muted) {
        let Some(lighting) = LightingItem::from_data(&item.data) else {
            continue;
        };
        let place = Place::of(item, tempo);
        for lane in lighting.lanes.iter().filter(|lane| !lane.muted) {
            let Some(column) = lane.column else { continue };
            let found = starts.entry(column).or_default();
            for clip in lighting
                .clips_on(lane.id)
                .filter(|clip| !clip.muted && matches!(clip.content, ClipContent::Press { .. }))
            {
                let at = place.seconds(clip.start, tempo);
                if at >= item.position && at < item.position + item.length {
                    found.push(at);
                }
            }
        }
    }
    for found in starts.values_mut() {
        found.sort_by(f64::total_cmp);
    }
    starts
}

/// The override rule over `live`: each column someone other than the
/// timeline has something selected on, held from its `since` until the
/// column's next press in `starts` ([`press_starts`]), [`HOLD_BARS`] bars
/// where it has none, or until released when locked or when no lane of the
/// timeline plays it.
#[must_use]
pub fn holds(live: &Live, starts: &BTreeMap<ColumnId, Vec<f64>>, tempo: &TempoMap) -> Holds {
    live.columns
        .iter()
        .filter(|(_, state)| state.owner != Owner::Timeline && !state.live.is_empty())
        .map(|(column, state)| {
            let since = state.since.unwrap_or(0.0);
            let until = match starts.get(column) {
                _ if state.locked => f64::INFINITY,
                None => f64::INFINITY,
                Some(starts) => starts.iter().copied().find(|at| *at > since).unwrap_or_else(|| {
                    let bar = tempo.bar_at(Seconds(since));
                    tempo
                        .seconds_at_bar(tempo_map::BarPosition {
                            bar: bar.bar + HOLD_BARS,
                            ..bar
                        })
                        .0
                }),
            };
            let fade = if state.arrived {
                0.0
            } else {
                f64::from(state.params.fade).max(0.0)
            };
            // Under what was itself still coming in, the song's goes on too.
            let over_song = state.leaving.first().is_none_or(|first| first.fade > 0.0);
            let cut = if over_song { (since + fade).min(until) } else { since };
            (*column, Hold { since, until, fade, cut })
        })
        .collect()
}

/// `live` at `now` seconds of the timeline, the holds that have ended
/// dropped: each such column's selects released, back to the timeline
/// (what `playback_read.desk_state` answers, and what a press starts from).
/// A hold ends at its column's next press in `items` or after its bars
/// ([`holds`]); a locked one, or one no lane plays, never ends by itself.
#[must_use]
pub fn expire(live: &Live, items: &[item::Item], tempo: &TempoMap, now: f64) -> Live {
    expire_from(live, &press_starts(items, tempo), tempo, now)
}

/// [`expire`], from the items' [`press_starts`] already worked out (a
/// batch of presses works them out once).
///
/// The playhead gone back behind a press still held (a loop, a jump, the next
/// song) doesn't put it off till that second comes round: it's held from
/// `now`. A hit let go is over once it's rung out, and doesn't fire again as
/// its second passes.
#[must_use]
pub fn expire_from(live: &Live, starts: &BTreeMap<ColumnId, Vec<f64>>, tempo: &TempoMap, now: f64) -> Live {
    let held = holds(live, starts, tempo);
    let ended: Vec<ColumnId> = held
        .iter()
        .filter(|(_, hold)| hold.until <= now)
        .map(|(column, _)| *column)
        .collect();
    let mut next = live.clone();
    let beats = tempo.beats_at(Seconds(now)).0;
    for (column, state) in &mut next.columns {
        if held.contains_key(column) && state.since.is_some_and(|since| since > now) {
            // Come in already: it doesn't fade in again.
            state.arrive(now);
        } else if held.contains_key(column) && !state.arrived && state.params.fade > 0.0 && state.is_in(now) {
            // Nor when the playhead goes back into its fade.
            state.leaving.clear();
            state.arrived = true;
        }
        if state.flashed.is_some_and(|down| down > now) {
            state.flashed = Some(now);
        }
        for (_, down) in &mut state.downs {
            *down = down.min(now);
        }
        state
            .released
            .retain(|(_, at, _)| *at <= now && beats - tempo.beats_at(Seconds(*at)).0 < RELEASED_BEATS);
    }
    for column in ended {
        if let Some(state) = next.columns.get_mut(&column) {
            state.live.clear();
            state.owner = Owner::Timeline;
            state.since = None;
            (state.leaving, state.arrived) = (Vec::new(), false);
        }
    }
    next.columns.retain(|_, state| *state != playback::ColumnState::default());
    next
}

/// The desk, as `live` has it, as one lighting item's content (on the
/// timeline from its start, beats from 0 s): a lane per column, a clip per
/// live entry and held flash. A held column's entries play over its hold
/// ([`Holds`]); the timeline's own selections and held flashes for as long
/// as anything plays. Empty (no lanes) for a desk with no columns.
#[must_use]
pub fn lights(desk: &Desk, live: &Live, palettes: &palette::Palettes, holds: &Holds, tempo: &TempoMap) -> LightingItem {
    let mut lanes = Vec::new();
    let mut clips = BTreeMap::new();
    let mut next = 1;
    let beat = |seconds: f64| tempo.beats_at(Seconds(seconds)).0;
    for column in &desk.columns {
        lanes.push(Lane {
            target: column.target.clone(),
            ..Lane::new(LaneId(column.id.0), column.name.clone())
        });
        let Some(state) = live.columns.get(&column.id) else { continue };
        let held = match holds.get(&column.id) {
            Some(hold) if hold.until.is_finite() => (beat(hold.since), beat(hold.until) - beat(hold.since)),
            Some(hold) => (beat(hold.since), FOREVER_BEATS),
            None => (0.0, FOREVER_BEATS),
        };
        // A hand's select fades in from when it was taken, its seconds
        // made beats there.
        let fade = match holds.get(&column.id) {
            Some(hold) if hold.fade > 0.0 => (beat(hold.since + hold.fade) - held.0).min(held.1),
            _ => 0.0,
        };
        let selected = state.live.iter().map(|id| (id, held, fade));
        // Held from when it went down (a one-shot plays from there).
        let down = |what: &playback::Flashed| state.down_since(what).map_or(0.0, beat);
        // At once, whatever the column fades its selects over.
        let flashed = state
            .held
            .iter()
            .map(|id| (id, (down(&playback::Flashed::Entry(*id)), FOREVER_BEATS), 0.0));
        // Library effects flashed with no entry: each as its own effect clip.
        // Held, it holds at its peak ([`HOLD_PARAM`]: a one-shot's trigger
        // snaps and holds); let go, it fires again from then, which lets the
        // held one go and plays from the peak into its fall-away.
        let flash = |effect: &str, held: bool| ClipContent::Effect {
            effect: effect.to_owned(),
            bars: None,
            params: if held {
                BTreeMap::from([(HOLD_PARAM.to_owned(), 1.0)])
            } else {
                BTreeMap::from([(LET_GO_PARAM.to_owned(), 1.0)])
            },
            tricks: None,
            trick_preset: None,
            timing: lighting_item::TimingOverride::default(),
        };
        for effect in &state.effects {
            let made = clip(
                next,
                column,
                flash(effect, true),
                &state.params,
                &live.masters,
                (down(&playback::Flashed::Effect(effect.clone())), FOREVER_BEATS),
                0.0,
            );
            clips.insert(made.id, made);
            next += 1;
        }
        // Let go as strong as it was held, whatever the column's level is since.
        for (effect, at, level) in &state.released {
            let made = clip(
                next,
                column,
                flash(effect, false),
                &Params {
                    level: *level,
                    ..state.params
                },
                &live.masters,
                (beat(*at), RELEASED_BEATS),
                0.0,
            );
            clips.insert(made.id, made);
            next += 1;
        }
        // What it had before, under what fades in over it (an effect moves
        // what's there, so there's no gap to fill).
        let ends = held.0 + fade;
        // One that says how bright under one that doesn't lets go of the level
        // as the other comes in.
        let levels = |id: &playback::EntryId| {
            let content = column.entry(*id).and_then(|entry| content(entry, column.family, palettes));
            !matches!(content, Some(ClipContent::Preset { palettes, .. }) if palettes.level.is_none() && palettes != Palettes::default())
        };
        let level_stays = state.live.iter().any(levels);
        let leaving = state.leaving.iter().filter(|_| fade > 0.0 && column.family != Family::Fx);
        for (under, left) in (1..=LEAVING)
            .rev()
            .skip(usize::from(LEAVING).saturating_sub(state.leaving.len()))
            .zip(leaving)
        {
            let start = beat(left.since);
            let coming = beat(left.since + left.fade) - start;
            for id in &left.live {
                let Some(content) = column.entry(*id).and_then(|entry| content(entry, column.family, palettes)) else {
                    continue;
                };
                let lets_go = levels(id) && !level_stays;
                let length = if lets_go { ends - start } else { (ends - start).max(coming) };
                let mut made = clip(next, column, content, &left.params, &live.masters, (start, length), coming);
                made.priority -= under;
                if lets_go {
                    made.fade_out = fade;
                }
                clips.insert(made.id, made);
                next += 1;
            }
        }
        for (id, time, fade) in selected.chain(flashed) {
            let Some(entry) = column.entry(*id) else { continue };
            let Some(content) = content(entry, column.family, palettes) else {
                continue;
            };
            if time.1 <= 0.0 {
                continue;
            }
            let made = clip(next, column, content, &state.params, &live.masters, time, fade);
            clips.insert(made.id, made);
            next += 1;
        }
    }
    LightingItem { lanes, clips }
}

/// The parameter that holds a flashed one-shot at its peak while a hand
/// holds it down (show-cook's triggers read it: `light_show::Trigger::hold`).
pub const HOLD_PARAM: &str = "hold";

/// The parameter of a flashed effect let go: a one-shot plays its fall-away,
/// one that goes round and round stops there (show-cook leaves it out).
pub const LET_GO_PARAM: &str = "let-go";

/// How long a let-go effect's clip lasts, in beats: room for its fall-away.
const RELEASED_BEATS: f64 = 4.0;

/// The desk as an item the engine plays beside the timeline's: on `track`,
/// from the timeline's start, as long as anything plays. None while
/// nothing on the desk plays (no clip).
#[must_use]
pub fn item(
    desk: &Desk,
    live: &Live,
    palettes: &palette::Palettes,
    holds: &Holds,
    tempo: &TempoMap,
    (id, track): (item::ItemId, track::TrackId),
) -> Option<item::Item> {
    let lights = lights(desk, live, palettes, holds, tempo);
    (!lights.clips.is_empty()).then(|| lights.item(id, track, 0.0, FOREVER_BEATS))
}

/// The column `lane` of `lighting` plays, as `desk` has it.
fn column_of<'d>(lighting: &LightingItem, lane: LaneId, desk: &'d Desk) -> Option<&'d Column> {
    desk.column(lighting.lane(lane)?.column?)
}

/// `clip` with `[from, to)` beats cut out of it: nothing, one piece or two
/// (the second numbered `new_id`). A cut piece starts or ends without the
/// fade it lost (a split's rule); the second's content starts where it was.
fn cut(clip: &Clip, (from, to): (f64, f64), new_id: ClipId) -> Vec<Clip> {
    if clip.end() <= from || clip.start >= to {
        return vec![clip.clone()];
    }
    let mut pieces = Vec::new();
    if clip.start < from {
        let length = from - clip.start;
        pieces.push(Clip {
            length,
            fade_in: clip.fade_in.min(length),
            fade_out: 0.0,
            ..clip.clone()
        });
    }
    if clip.end() > to {
        let length = clip.end() - to;
        pieces.push(Clip {
            id: if pieces.is_empty() { clip.id } else { new_id },
            start: to,
            length,
            offset: clip.offset + (to - clip.start) * clip.speed,
            fade_in: 0.0,
            fade_out: clip.fade_out.min(length),
            ..clip.clone()
        });
    }
    pieces
}

/// `lighting` with its presses resolved against the desk: each the clip a
/// hand selecting its entry makes, over the press's time less what a hold
/// of its column covers (`held`: the hold in this item's beats); a press
/// of an entry its column doesn't have, on a lane that plays no column, or
/// of an entry that plays nothing, gone. Its other clips as they are.
#[must_use]
pub fn resolve(
    lighting: &LightingItem,
    desk: &Desk,
    palettes: &palette::Palettes,
    held: &dyn Fn(ColumnId) -> Option<(f64, f64)>,
) -> LightingItem {
    let mut resolved = LightingItem {
        lanes: lighting.lanes.clone(),
        clips: BTreeMap::new(),
    };
    let mut spare = lighting.clips.keys().last().map_or(1, |id| id.0 + 1);
    for clip in lighting.clips.values() {
        let ClipContent::Press { entry } = &clip.content else {
            resolved.clips.insert(clip.id, clip.clone());
            continue;
        };
        let Some(column) = column_of(lighting, clip.lane, desk) else {
            continue;
        };
        let Some(content) = column
            .entries
            .iter()
            .find(|e| e.name == *entry)
            .and_then(|e| content(e, column.family, palettes))
        else {
            continue;
        };
        let pieces = match held(column.id) {
            Some(hold) => {
                spare += 1;
                cut(clip, hold, ClipId(spare - 1))
            }
            None => vec![clip.clone()],
        };
        for mut piece in pieces {
            piece.content = content.clone();
            piece.target.clone_from(&column.target);
            piece.priority = piece.priority.max(timeline_priority(column.tier));
            fold_intensity(&mut piece);
            resolved.clips.insert(piece.id, piece);
        }
    }
    resolved
}

/// A press's intensity folded into what it plays, so a press at any
/// intensity stacks where it is in its item's cue stack (#1149, from the
/// pilot: a clip at an intensity under 1 doesn't stack, so it played apart
/// from the stack, and which of two overlapping groups' colours won moved
/// with it): a level's palette level scaled by it; a colour, position or
/// beam (a set of no level) has no level for it to scale, so it's dropped.
/// An effect's or a scene's stays the clip's.
fn fold_intensity(clip: &mut Clip) {
    if let ClipContent::Preset {
        kind: PresetKind::Set,
        palettes,
        ..
    } = &mut clip.content
        && !palettes.is_empty()
        && palettes.effects.is_empty()
    {
        if let Some(level) = &mut palettes.level {
            *level *= clip.intensity;
        }
        clip.intensity = 1.0;
    }
}

/// Whether `lighting` presses anything.
#[must_use]
pub fn presses(lighting: &LightingItem) -> bool {
    lighting
        .clips
        .values()
        .any(|clip| matches!(clip.content, ClipContent::Press { .. }))
}

/// [`resolve`] for an item of the timeline's: a lighting item that presses
/// anything with its presses resolved under `holds`, any other as it is.
#[must_use]
pub fn resolve_item(item: &item::Item, desk: &Desk, palettes: &palette::Palettes, holds: &Holds, tempo: &TempoMap) -> item::Item {
    match (item.kind == lighting_item::KIND)
        .then(|| LightingItem::from_data(&item.data))
        .flatten()
    {
        Some(lighting) if presses(&lighting) => {
            let place = Place::of(item, tempo);
            let held = |column: ColumnId| {
                holds
                    .get(&column)
                    .map(|hold| (place.beat(hold.cut, tempo), place.beat(hold.until, tempo)))
            };
            item::Item {
                data: resolve(&lighting, desk, palettes, &held).to_data(),
                ..item.clone()
            }
        }
        _ => item.clone(),
    }
}

/// What the engine plays of the timeline's `items` and the desk: each item
/// with its presses resolved under the override rule, then the desk's own
/// item (as [`item`], numbered `desk_item`) when anything on it plays.
#[must_use]
pub fn played(
    items: &[item::Item],
    desk: &Desk,
    live: &Live,
    palettes: &palette::Palettes,
    tempo: &TempoMap,
    desk_item: (item::ItemId, track::TrackId),
) -> Vec<item::Item> {
    let holds = holds(live, &press_starts(items, tempo), tempo);
    let mut all: Vec<item::Item> = items.iter().map(|item| resolve_item(item, desk, palettes, &holds, tempo)).collect();
    all.extend(item(desk, live, palettes, &holds, tempo, desk_item));
    all
}

/// What `lighting` plays that no press of the desk could (the clips a
/// show written as presses has none of): every clip that isn't a press,
/// and every press on a lane that plays no column of `desk` or of an entry
/// its column doesn't have. By id.
#[must_use]
pub fn unreachable(lighting: &LightingItem, desk: &Desk) -> Vec<ClipId> {
    lighting
        .clips
        .values()
        .filter(|clip| match &clip.content {
            ClipContent::Press { entry } => {
                column_of(lighting, clip.lane, desk).is_none_or(|column| column.entries.iter().all(|e| e.name != *entry))
            }
            _ => true,
        })
        .map(|clip| clip.id)
        .collect()
}

mod convert;
pub mod look_history;
mod starting;
pub use convert::{Converted, convert};
pub use starting::{Needs, Starting, refreshed, starting_desk, starting_desk_needing};

#[cfg(test)]
mod tests;
