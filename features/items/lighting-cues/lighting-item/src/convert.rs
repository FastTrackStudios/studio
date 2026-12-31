//! A cue list to a timeline item, and a timeline back to cues.
//!
//! **Cue list → item** is what old Studio already does to put a song's
//! show on a Daslight desk (`daslight/examples/support/song_show.rs`): one
//! block per cue, from the cue's beat to the next cue's, fading in over the
//! cue's fade. Here each positioned cue becomes a [`ClipContent::Cue`]
//! clip on one lane; a cue with no position (one taken by GO only) has no
//! place on a timeline and is returned, not dropped silently. Clip times
//! are beats from bar 1: place the item at 0 s.
//!
//! **Item → cue list** gives the show actions that make a cue list say
//! what the lane says: a cue clip moves its cue to the clip's start and
//! takes the clip's fade; a look or effect clip becomes a new cue with
//! that part, at its start. A preset or nested-item clip has no cue form
//! and is returned.

use alloc::{string::String, vec::Vec};

use show::{Bars, CueId, CueList, CueListId, EffectPart, Part, Position, ShowAction};
use tempo_map::{BarPosition, TempoMap};
use time::{Beats, Seconds};

use crate::{Clip, ClipContent, ClipId, Lane, LaneId, LightingItem};

/// The largest whole number not above a non-negative `x`.
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a bar's beat, small and non-negative"
)]
fn floor(x: f64) -> f64 {
    (x.max(0.0) as u64) as f64
}

/// Where `bars` (the show's bar and 1-based beat) is in beats from bar 1.
#[must_use]
pub fn beats_of(bars: Bars, tempo: &TempoMap) -> f64 {
    let whole = floor(bars.beat);
    #[expect(clippy::as_conversions, clippy::cast_possible_truncation, reason = "bars and beats are small")]
    let position = BarPosition {
        bar: i32::try_from(bars.bar).unwrap_or(i32::MAX),
        beat: whole as i32,
        fraction: bars.beat - whole,
    };
    tempo.beats_at_bar(position).0
}

/// Where `beats` from bar 1 is in the show's bars.
#[must_use]
pub fn bars_of(beats: f64, tempo: &TempoMap) -> Bars {
    let position = tempo.bar_at_beats(Beats(beats));
    Bars::new(
        u32::try_from(position.bar.max(1)).unwrap_or(1),
        f64::from(position.beat.max(1)) + position.fraction,
    )
}

/// A span of seconds starting at `beat`, in beats at the tempo there.
fn beats_for(seconds: f64, beat: f64, tempo: &TempoMap) -> f64 {
    let start = tempo.seconds_at(Beats(beat));
    tempo.beats_at(Seconds(start.0 + seconds)).0 - beat
}

/// Where a cue sits, if it sits anywhere: its resolved bar, an absolute
/// position, or a bar trigger.
fn bars_of_cue(cue: &show::Cue) -> Option<Bars> {
    cue.resolved.or(match (&cue.at, &cue.trig) {
        (Some(Position::Absolute(bars)), _) | (_, show::Trig::At(bars)) => Some(*bars),
        _ => None,
    })
}

/// `list` as a timeline item with one lane, `lane` named `name`: a clip
/// per positioned cue, from its beat to the next one's (the last to
/// `end_beat`), its fade the cue's. Clip ids count from 1 in time order.
/// Returns the item and the cues with no position.
#[must_use]
pub fn from_cue_list(list: &CueList, tempo: &TempoMap, lane: LaneId, name: &str, end_beat: f64) -> (LightingItem, Vec<CueId>) {
    let mut placed: Vec<(f64, &show::Cue)> = Vec::new();
    let mut unplaced = Vec::new();
    for cue in &list.cues {
        match bars_of_cue(cue) {
            Some(bars) => placed.push((beats_of(bars, tempo), cue)),
            None => unplaced.push(cue.id),
        }
    }
    placed.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut item = LightingItem {
        lanes: alloc::vec![Lane::new(lane, name)],
        ..LightingItem::default()
    };
    for (i, (start, cue)) in placed.iter().enumerate() {
        let end = placed.get(i + 1).map_or(end_beat, |(next, _)| *next);
        if end <= *start {
            continue;
        }
        let length = end - start;
        let id = ClipId(u32::try_from(i + 1).unwrap_or(u32::MAX));
        let clip = Clip {
            fade_in: beats_for(f64::from(cue.fade_secs), *start, tempo).clamp(0.0, length),
            ..Clip::new(
                id,
                lane,
                *start,
                length,
                ClipContent::Cue {
                    list: list.id,
                    cue: cue.id,
                },
            )
        };
        item.clips.insert(id, clip);
    }
    (item, unplaced)
}

/// What [`to_cue_list`] couldn't say as cues.
#[derive(Debug, Clone, PartialEq)]
pub struct NotCues {
    /// Clips with no cue form (a preset, a nested item, a clip with a
    /// fan, an effect with MAtricks: a cue's effect part carries none).
    pub clips: Vec<ClipId>,
}

/// The show actions that make cue list `list` say what `lane` says: each
/// cue clip moves its cue to the clip's start with the clip's fade (in
/// seconds at the tempo there); each look or effect clip adds a new cue,
/// ids from `first_new`, named after its content. Clips in time order.
#[must_use]
pub fn to_cue_list(item: &LightingItem, lane: LaneId, list: CueListId, tempo: &TempoMap, first_new: u64) -> (Vec<ShowAction>, NotCues) {
    let mut actions = Vec::new();
    let mut skipped = Vec::new();
    let mut next_id = first_new;
    for clip in item.clips_on(lane) {
        let at = Some(Position::Absolute(bars_of(clip.start, tempo)));
        let start = tempo.seconds_at(Beats(clip.start)).0;
        #[expect(clippy::as_conversions, clippy::cast_possible_truncation, reason = "a fade in seconds")]
        let fade_secs = (tempo.seconds_at(Beats(clip.start + clip.fade_in)).0 - start) as f32;
        let part = match &clip.content {
            _ if clip.fan.is_some() => {
                skipped.push(clip.id);
                continue;
            }
            ClipContent::Cue { list: from, cue } if *from == list => {
                actions.push(ShowAction::SetPosition { list, cue: *cue, at });
                actions.push(ShowAction::SetTiming {
                    list,
                    cue: *cue,
                    fade_secs,
                    timing: show::CueTiming::default(),
                });
                continue;
            }
            ClipContent::Look { look } => (look.clone(), Part::Look { look: look.clone() }),
            ClipContent::Effect {
                effect,
                bars,
                params,
                tricks: None,
                trick_preset: None,
                timing,
            } if timing.is_default() => {
                #[expect(clippy::as_conversions, clippy::cast_possible_truncation, reason = "effect parameters are small")]
                let part = EffectPart {
                    bars: bars.map(|b| b as f32),
                    params: params.iter().map(|(k, v)| (k.clone(), *v as f32)).collect(),
                    ..EffectPart::named(effect.clone())
                };
                (effect.clone(), Part::Effect(part))
            }
            ClipContent::Cue { .. }
            | ClipContent::Effect { .. }
            | ClipContent::Preset { .. }
            | ClipContent::Item { .. }
            | ClipContent::Press { .. }
            | ClipContent::Step { .. } => {
                skipped.push(clip.id);
                continue;
            }
        };
        let (name, part): (String, Part) = part;
        let cue = show::Cue {
            fade_secs,
            at: at.clone(),
            resolved: Some(bars_of(clip.start, tempo)),
            parts: alloc::vec![part],
            ..show::Cue::new(CueId(next_id), name)
        };
        next_id += 1;
        actions.push(ShowAction::AddCue {
            list,
            index: usize::MAX,
            cue,
        });
    }
    (actions, NotCues { clips: skipped })
}
