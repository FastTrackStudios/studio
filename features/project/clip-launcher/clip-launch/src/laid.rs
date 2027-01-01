//! The song as it's heard: on a launched track, its clip's item copied one
//! round after another, and its own items only where the arrangement plays.

use std::collections::BTreeSet;

use item::{Fade, Item, ItemId};
use project::{InBeats, ProjectState};
use time::{Beats, Seconds};
use timebase::Ruler;
use track::TrackId;

use super::{Launcher, Line, SAME, Voice, Window, extent, mixed};

/// How long a recording cut where a clip comes or goes fades, seconds: it
/// would click.
const EDGE: f64 = 0.005;

/// What a track plays from `from` to `to` of the song, in quarter notes;
/// `offset` more is in beats played.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Span {
    from: f64,
    to: f64,
    offset: f64,
    voice: Voice,
}

/// The track's stretches, in order, those that play on as one joined.
fn spans(line: &Line, window: &Window, length: impl Fn(Voice) -> Option<f64>) -> Vec<Span> {
    let next_round = window.round.map(|(start, end)| (start, window.from, window.offset + end - start));
    let this = (window.from, window.to, window.offset);
    let mut spans: Vec<Span> = Vec::new();
    for (from, to, offset) in next_round.into_iter().chain([this]) {
        let turn = line.next.map_or(f64::INFINITY, |next| next.at - offset);
        let then = line.next.map_or(line.now, |next| next.to);
        for (from, to, voice) in [(from, to.min(turn), line.now), (from.max(turn), to, then)] {
            if to - from <= SAME {
                continue;
            }
            let span = Span { from, to, offset, voice };
            match spans.last_mut() {
                Some(last) if goes_on(last, &span, &length) => last.to = to,
                _ => spans.push(span),
            }
        }
    }
    // The arrangement is there beyond what's laid, too.
    if let Some(first) = spans.first_mut().filter(|span| span.voice == Voice::Arrangement) {
        first.from = f64::NEG_INFINITY;
    }
    if let Some(last) = spans.last_mut().filter(|span| span.voice == Voice::Arrangement) {
        last.to = f64::INFINITY;
    }
    spans
}

/// Whether `next` is `last` played on.
fn goes_on(last: &Span, next: &Span, length: impl Fn(Voice) -> Option<f64>) -> bool {
    if (next.from - last.to).abs() > SAME || last.voice != next.voice {
        return false;
    }
    let Voice::Clip { .. } = next.voice else { return true };
    length(next.voice).is_some_and(|length| {
        let rounds = (next.offset - last.offset) / length;
        (rounds - rounds.round()).abs() * length < SAME
    })
}

/// Hands out ids nothing in the song has: the same one for the same thing
/// each time it's laid, so what sounds goes on sounding.
struct Ids<'p> {
    project: &'p ProjectState,
    used: BTreeSet<ItemId>,
}

impl Ids<'_> {
    fn of(&mut self, track: TrackId, item: ItemId, at: f64) -> ItemId {
        let tick = (at * 960.0).round() as i64;
        // Under 2^53: a number any reader keeps.
        let mut id = (mixed(&[track.0, item.0, tick.cast_unsigned()]) >> 12) | (1 << 51);
        while self.project.items.get(ItemId(id)).is_some() || !self.used.insert(ItemId(id)) {
            id += 1;
        }
        ItemId(id)
    }
}

/// `item` only from `from` to `to`, seconds, what's cut of a recording faded.
fn between(project: &ProjectState, item: &Item, from: f64, to: f64) -> Option<Item> {
    let (start, end) = (from.max(item.position), to.min(item.end()));
    if end - start <= 1e-6 {
        return None;
    }
    let (cut_start, cut_end) = (start > item.position + 1e-9, end < item.end() - 1e-9);
    if !cut_start && !cut_end {
        return Some(item.clone());
    }
    let mut part = InBeats(&project.tempo).part(item, start, end)?;
    let edge = if item.ruler == Ruler::Project {
        0.0
    } else {
        EDGE.min((end - start) / 2.0)
    };
    if cut_start {
        part.fade_in = Fade::linear(edge);
    }
    if cut_end {
        part.fade_out = Fade::linear(edge);
    }
    part.beats = None;
    Some(part)
}

/// `part`, cut from an item where it lies, as it plays at the beat `at` of
/// the song: over the same beats, whatever the tempo is there.
fn at_beat(project: &ProjectState, part: &Item, at: f64) -> Item {
    let tempo = &project.tempo;
    let beats = tempo.beats_at(Seconds(part.end())).0 - tempo.beats_at(Seconds(part.position)).0;
    let start = tempo.seconds_at(Beats(at)).0;
    let length = tempo.seconds_at(Beats(at + beats)).0 - start;
    let mut placed = InBeats(tempo).moved(part, start);
    placed.length = length;
    let faster = part.length / length;
    if part.ruler != Ruler::Project && (faster - 1.0).abs() > 1e-9 {
        placed.rate *= faster;
        placed.snap_offset /= faster;
        placed.fade_in.seconds /= faster;
        placed.fade_out.seconds /= faster;
    }
    // Heard from the grid even when it's muted where it lies.
    placed.muted = false;
    (placed.beats, placed.lane, placed.group) = (None, None, None);
    placed
}

impl Launcher {
    /// `project` as it's heard with what's launched; none when that's as it
    /// is. As it was last laid by [`Launcher::advance`].
    #[must_use]
    pub fn heard(&self, project: &ProjectState) -> Option<ProjectState> {
        let window = self.window.as_ref()?;
        let mut ids = Ids {
            project,
            used: BTreeSet::new(),
        };
        let mut heard = project.clone();
        let mut copies: Vec<(ItemId, Item)> = Vec::new();
        for (track, line) in &self.tracks {
            let clip_of = |voice| match voice {
                Voice::Clip { scene, .. } => project.clip_grid.clip(*track, scene),
                Voice::Arrangement | Voice::Nothing => None,
            };
            let length = |voice| Some(extent(project, clip_of(voice)?)?.1);
            let spans = spans(line, window, length);
            silence(project, &mut heard, *track, &spans, &mut ids, &mut copies);
            for span in &spans {
                let Voice::Clip { from, .. } = span.voice else { continue };
                let Some(clip) = clip_of(span.voice) else { continue };
                rounds(project, clip, from - span.offset, span, &mut ids, &mut copies);
            }
        }
        heard.add_copies(copies);
        Some(heard)
    }
}

/// `track`'s own items, only where the arrangement plays in `spans`. One
/// that isn't heard at all is muted, not gone: the track keeps its player.
fn silence(
    project: &ProjectState,
    heard: &mut ProjectState,
    track: TrackId,
    spans: &[Span],
    ids: &mut Ids<'_>,
    copies: &mut Vec<(ItemId, Item)>,
) {
    let second = |beat: f64| {
        if beat.is_finite() {
            project.tempo.seconds_at(Beats(beat)).0
        } else {
            beat
        }
    };
    let plays: Vec<(f64, f64)> = spans
        .iter()
        .filter(|span| span.voice == Voice::Arrangement)
        .map(|span| (second(span.from), second(span.to)))
        .collect();
    let mut cut: Vec<(ItemId, Item)> = Vec::new();
    for item in project.items.on(track).filter(|item| !item.muted) {
        if plays.iter().any(|(from, to)| *from <= item.position && item.end() <= *to) {
            continue;
        }
        let mut own = Item {
            muted: true,
            ..item.clone()
        };
        for part in plays.iter().filter_map(|(from, to)| between(project, item, *from, *to)) {
            if part.position == item.position {
                own = part;
            } else {
                let beat = project.tempo.beats_at(Seconds(part.position)).0;
                copies.push((
                    item.id,
                    Item {
                        id: ids.of(track, item.id, beat),
                        ..part
                    },
                ));
            }
        }
        cut.push((item.id, own));
    }
    for (id, item) in cut {
        heard.items.update_one(id, |_| Some(item));
    }
}

/// `clip` round after round over `span`, a round starting at `from`, the
/// song's beats.
fn rounds(project: &ProjectState, clip: &clip_grid::Clip, from: f64, span: &Span, ids: &mut Ids<'_>, copies: &mut Vec<(ItemId, Item)>) {
    let tempo = &project.tempo;
    let second = |beat: f64| tempo.seconds_at(Beats(beat)).0;
    let (Some(item), Some((start, length))) = (project.items.get(clip.item), extent(project, clip)) else {
        return;
    };
    let Some(part) = between(project, item, second(start), second(start + length)) else {
        return;
    };
    let mut round = ((span.from - from) / length + SAME).floor();
    loop {
        let at = from + round * length;
        if at >= span.to - SAME {
            return;
        }
        round += 1.0;
        // Before the song's start there is nothing.
        let (left, right) = (span.from.max(0.0), span.to);
        if at + length <= left + SAME {
            continue;
        }
        let copy = if at < 0.0 {
            // Begun before the song did: what's left of it, from its start.
            let late = second(start - at);
            between(project, &part, late, f64::INFINITY).map(|rest| at_beat(project, &rest, 0.0))
        } else {
            Some(at_beat(project, &part, at))
        };
        let Some(copy) = copy.and_then(|copy| between(project, &copy, second(left), second(right))) else {
            continue;
        };
        let id = ids.of(clip.track, clip.item, at);
        copies.push((clip.item, Item { id, ..copy }));
    }
}
