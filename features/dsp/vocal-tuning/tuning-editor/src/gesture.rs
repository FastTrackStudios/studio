//! What a drag on a note comes to: pure, from where it was pressed and where
//! the pointer is now. The same actions are the preview while it's held.

use item::ItemId;
use vocal_tuning::{
    MAX_AMOUNT, MAX_FORMANT, MAX_GAIN, MAX_MOVE, MAX_SHIFT, MIN_GAIN, MIN_NOTE, Note, NoteEdit, NoteId, Scale, Tuning, TuningAction,
    note_name,
};

use crate::{Blob, Key, Picked, Take, TuningTool, applied};

/// Two notes whose edges are this close, in seconds, are sung as one line:
/// an edge moved takes the other with it.
const TOUCHING: f64 = 1e-3;
/// A note this near its line, in seconds, is on it: finer than one is
/// written down.
const THERE: f64 = 1e-5;
/// Pixels dragged for a whole vibrato or drift, a semitone of formant, and a
/// decibel.
const WHOLE: f64 = 120.0;
const SEMITONE: f64 = 24.0;
const DECIBEL: f64 = 6.0;

/// Which part of a note is held, as it was sung: of one played backwards the
/// end is on the left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Body,
    Start,
    End,
}

/// How far the pointer has come since the press.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Drag {
    /// Seconds of the song, later positive.
    pub seconds: f64,
    /// Semitones on the grid, up positive.
    pub semitones: f64,
    /// Pixels, up positive.
    pub up: f64,
}

/// The picked notes, by item.
fn by_item(picked: &Picked) -> Vec<(ItemId, Vec<NoteId>)> {
    let mut out: Vec<(ItemId, Vec<NoteId>)> = Vec::new();
    for key in picked {
        match out.last_mut().filter(|(item, _)| *item == key.item) {
            Some((_, notes)) => notes.push(key.note),
            None => out.push((key.item, vec![key.note])),
        }
    }
    out
}

fn notes_of<'a>(takes: &'a [Take], picked: &'a Picked) -> impl Iterator<Item = (Key, &'a Note)> {
    picked.iter().filter_map(|key| {
        let take = takes.iter().find(|take| take.item == key.item)?;
        Some((*key, take.tuning.as_ref()?.note(key.note)?))
    })
}

/// The picked notes moved up or down with `held`: onto `scale`'s notes, or
/// anywhere without one.
#[must_use]
pub fn pitched(takes: &[Take], picked: &Picked, held: &Note, semitones: f64, scale: Option<Scale>) -> Vec<TuningAction> {
    let to = held.pitch() + semitones;
    let by = scale.map_or(to, |scale| f64::from(scale.nearest(to))) - held.pitch();
    // As far as the furthest moved can still go, all together.
    let (low, high) = notes_of(takes, picked).fold((-f64::MAX, f64::MAX), |(low, high), (_, note)| {
        (
            low.max((-MAX_SHIFT - note.edit.shift).max(-note.pitch())),
            high.min((MAX_SHIFT - note.edit.shift).min(127.0 - note.pitch())),
        )
    });
    let by = by.max(low).min(high);
    if by.abs() < 1e-9 {
        return Vec::new();
    }
    by_item(picked)
        .into_iter()
        .map(|(id, notes)| TuningAction::MoveTunedNotes { id, notes, semitones: by })
        .collect()
}

/// One value of the picked notes changed by a drag of `up` pixels: what
/// `tool` is for.
#[must_use]
pub fn valued(takes: &[Take], picked: &Picked, tool: TuningTool, up: f64) -> Vec<TuningAction> {
    notes_of(takes, picked)
        .filter_map(|(Key { item: id, note }, held)| {
            let (notes, edit) = (vec![note], held.edit);
            let amount = |was: f64| (was + up / WHOLE).clamp(0.0, MAX_AMOUNT);
            Some(match tool {
                TuningTool::Vibrato => TuningAction::SetTunedVibrato {
                    id,
                    notes,
                    amount: amount(edit.vibrato),
                },
                TuningTool::Drift => TuningAction::SetTunedDrift {
                    id,
                    notes,
                    amount: amount(edit.drift),
                },
                TuningTool::Formant => TuningAction::SetTunedFormant {
                    id,
                    notes,
                    semitones: (edit.formant + up / SEMITONE).clamp(-MAX_FORMANT, MAX_FORMANT),
                },
                TuningTool::Transition => TuningAction::SetTunedTransition {
                    id,
                    notes,
                    milliseconds: (edit.transition_ms + up).clamp(0.0, 200.0),
                },
                TuningTool::Gain => TuningAction::SetTunedGain {
                    id,
                    notes,
                    gain: (edit.gain + up / DECIBEL).clamp(MIN_GAIN, MAX_GAIN),
                },
                TuningTool::Main | TuningTool::Split => return None,
            })
        })
        .collect()
}

/// The `picked` notes of a take, or one edge of them, `by` seconds later in
/// the recording: as far as the notes round them leave room. A note joined
/// to its neighbour takes the neighbour's edge along.
#[must_use]
pub fn timed(id: ItemId, tuning: &Tuning, picked: &[NoteId], part: Part, by: f64) -> Vec<TuningAction> {
    // Every note's start and end in a row, and which of them move.
    let edges: Vec<f64> = tuning.notes.iter().flat_map(|note| <[f64; 2]>::from(note.plays())).collect();
    let sung: Vec<f64> = tuning.notes.iter().flat_map(|note| [note.start, note.end]).collect();
    let mut moves: Vec<bool> = tuning
        .notes
        .iter()
        .flat_map(|note| {
            let held = picked.contains(&note.id);
            [held && part != Part::End, held && part != Part::Start]
        })
        .collect();
    for end in (1..edges.len().saturating_sub(1)).step_by(2) {
        if edges[end + 1] - edges[end] < TOUCHING {
            let both = moves[end] || moves[end + 1];
            (moves[end], moves[end + 1]) = (both, both);
        }
    }
    let (mut least, mut most) = (-f64::MAX, f64::MAX);
    for n in (0..edges.len()).filter(|n| moves[*n]) {
        least = least.max(sung[n] - MAX_MOVE - edges[n]).max(-edges[n]);
        most = most.min(sung[n] + MAX_MOVE - edges[n]);
    }
    for left in (0..edges.len().saturating_sub(1)).filter(|n| moves[*n] != moves[n + 1]) {
        let room = (edges[left + 1] - edges[left] - if left % 2 == 0 { MIN_NOTE } else { 0.0 }).max(0.0);
        if moves[left] {
            most = most.min(room)
        } else {
            least = least.max(-room)
        }
    }
    let by = by.max(least).min(most.max(least));
    if by.abs() < 1e-6 {
        return Vec::new();
    }
    let place = |n: usize| edges[n] + if moves[n] { by } else { 0.0 };
    let moved = |n: &usize| moves[2 * n] || moves[2 * n + 1];
    let action = |n: usize| TuningAction::SetTunedTime {
        id,
        note: tuning.notes[n].id,
        start: place(2 * n),
        end: place(2 * n + 1),
    };
    // The one ahead gets out of the way first.
    let count = tuning.notes.len();
    if by > 0.0 {
        (0..count).rev().filter(moved).map(action).collect()
    } else {
        (0..count).filter(moved).map(action).collect()
    }
}

/// The picked notes moved in the song's time, or one edge of `held`.
#[must_use]
pub fn placed(takes: &[Take], picked: &Picked, held: &Blob, part: Part, seconds: f64) -> Vec<TuningAction> {
    let only = Picked::from([held.key]);
    let picked = if part == Part::Body { picked } else { &only };
    by_item(picked)
        .into_iter()
        .filter_map(|(id, notes)| {
            // Of the item held, the piece and the note under the pointer.
            let (take, note) = match id == held.key.item {
                true => (takes.get(held.take)?, held.key.note),
                false => (takes.iter().find(|take| take.item == id)?, *notes.first()?),
            };
            let tuning = take.tuning.as_ref()?;
            let (start, end) = tuning.note(note)?.plays();
            // How far that is in the recording, from where the note is heard:
            // an edge the item is trimmed past answers the item's own.
            let at = take.plays_at(if part == Part::End { end } else { start });
            let by = take.second_at(at + seconds) - take.second_at(at);
            Some(timed(id, tuning, &notes, part, by))
        })
        .flatten()
        .collect()
}

/// A note as [`quantised`] lays it out: seconds of the recording that go up
/// as the song does, so below 0 where it plays backwards.
struct Laid {
    id: NoteId,
    sung: (f64, f64),
    plays: (f64, f64),
}

/// The picked notes' starts moved to the line `nearest` each, both in the
/// song's seconds, `strength` of the way. Notes nearest one line keep the
/// distance between them, the closest going to it. An end joined to the next
/// note goes with that one's start; any other keeps the note's length, up to
/// the next note. A note that can't go there, or would leave one under half
/// its length, stays.
#[must_use]
pub fn quantised(takes: &[Take], picked: &Picked, nearest: impl Fn(f64) -> f64, strength: f64) -> Vec<TuningAction> {
    by_item(picked)
        .into_iter()
        .flat_map(|(id, mut notes)| {
            // Heard in several pieces, comped with other takes: in each, the
            // notes that start there.
            let mut pieces = takes.iter().filter(|take| take.item == id).peekable();
            let mut tuning = pieces.peek().and_then(|piece| piece.tuning.clone());
            let mut out = Vec::new();
            for piece in pieces {
                let Some(held) = &mut tuning else { break };
                for action in on_the_grid(piece, held, &notes, &nearest, strength) {
                    if let TuningAction::SetTunedTime { note, .. } = &action {
                        notes.retain(|left| left != note);
                    }
                    if let Ok(next) = action.apply(held) {
                        *held = next;
                        out.push(action);
                    }
                }
            }
            out
        })
        .collect()
}

fn on_the_grid(take: &Take, tuning: &Tuning, picked: &[NoteId], nearest: &impl Fn(f64) -> f64, strength: f64) -> Vec<TuningAction> {
    let forwards = !take.backwards();
    let way = if forwards { 1.0 } else { -1.0 };
    // Its own inverse.
    let turned = |(from, to): (f64, f64)| if forwards { (from, to) } else { (-to, -from) };
    let mut notes: Vec<Laid> = tuning
        .notes
        .iter()
        .map(|note| Laid {
            id: note.id,
            sung: turned((note.start, note.end)),
            plays: turned(note.plays()),
        })
        .collect();
    if !forwards {
        notes.reverse();
    }
    // As far as an edge goes from where it was sung.
    let reach = |sung: f64| {
        let (least, most) = (sung - MAX_MOVE, sung + MAX_MOVE);
        if forwards { least.max(0.0)..=most } else { least..=most.min(0.0) }
    };

    // The picked notes whose start is heard: which, where, and its line.
    let heard = way * take.second_at(take.from) - THERE..way * take.second_at(take.to);
    let starts: Vec<(usize, f64, f64)> = (0..notes.len())
        .filter(|n| picked.contains(&notes[*n].id) && heard.contains(&notes[*n].plays.0))
        .map(|n| {
            let at = take.plays_at(way * notes[n].plays.0);
            (n, at, nearest(at))
        })
        .collect();
    // How far each note's start moves.
    let mut moves = vec![0.0f64; notes.len()];
    for together in starts.chunk_by(|a, b| (a.2 - b.2).abs() < THERE) {
        let closest = together
            .iter()
            .map(|(_, at, line)| line - at)
            .min_by(|a, b| a.abs().total_cmp(&b.abs()));
        let by = closest.unwrap_or(0.0) * strength;
        for (n, at, _) in together.iter().filter(|_| by.abs() >= THERE) {
            let to = way * take.second_at(at + by);
            if heard.contains(&to) && reach(notes[*n].sung.0).contains(&to) {
                moves[*n] = to - notes[*n].plays.0;
            }
        }
    }

    // Where a note then starts and ends.
    let placed = |moves: &[f64], n: usize| {
        let (start, end) = notes[n].plays;
        let reach = reach(notes[n].sung.1);
        let own = if moves[n] == 0.0 {
            end
        } else {
            (end + moves[n]).clamp(*reach.start(), *reach.end())
        };
        let end = match notes.get(n + 1).map(|next| next.plays.0) {
            Some(next) if next - end < TOUCHING => end + moves[n + 1],
            Some(next) => own.min(next + moves[n + 1]),
            None => own,
        };
        (start + moves[n], end)
    };
    let fits = |moves: &[f64], n: usize| {
        let (was, now) = (notes[n].plays, placed(moves, n));
        now == was || (reach(notes[n].sung.1).contains(&now.1) && now.1 - now.0 >= ((was.1 - was.0) / 2.0).max(MIN_NOTE))
    };
    // Of two that crowd each other, the one going further stays.
    while let Some(n) = (0..notes.len()).find(|n| !fits(&moves, *n)) {
        let next = moves.get(n + 1).is_some_and(|next| next.abs() > moves[n].abs());
        moves[n + usize::from(next)] = 0.0;
    }

    let (mut held, mut out, mut waiting) = (tuning.clone(), Vec::new(), Vec::new());
    for (n, note) in notes.iter().enumerate() {
        let to = placed(&moves, n);
        if to == note.plays {
            continue;
        }
        let (start, end) = turned(to);
        waiting.push(TuningAction::SetTunedTime {
            id: take.item,
            note: note.id,
            start,
            end,
        });
        // One that goes where the next still is waits until that has gone.
        if notes.get(n + 1).is_some_and(|next| to.1 > next.plays.0 + 1e-6) {
            continue;
        }
        while let Some(action) = waiting.pop() {
            if let Ok(next) = action.apply(&held) {
                held = next;
                out.push(action);
            }
        }
    }
    out
}

/// A cut at `at`, a second of the song, each half's pitch as it was sung.
#[must_use]
pub fn cut(takes: &[Take], blob: &Blob, at: f64) -> Option<TuningAction> {
    let take = takes.get(blob.take)?;
    let (note, (from, to)) = (&blob.note, blob.note.plays());
    let along = (take.second_at(at) - from) / (to - from);
    let at = note.start + note.seconds() * along;
    (note.start + MIN_NOTE..=note.end - MIN_NOTE).contains(&at).then(|| {
        let halves = take
            .sung
            .as_ref()
            .and_then(|sung| Some((sung.centre(note.start, at)?, sung.centre(at, note.end)?)));
        TuningAction::SplitTunedNote {
            id: take.item,
            note: note.id,
            at,
            sung: halves,
        }
    })
}

/// What a double-click puts back: what `tool` edits, as it was sung.
#[must_use]
pub fn put_back(takes: &[Take], picked: &Picked, tool: TuningTool, part: Part, held: &Blob) -> Vec<TuningAction> {
    let was = NoteEdit::NONE;
    let notes = by_item(picked).into_iter();
    match (tool, part) {
        (TuningTool::Main, Part::Body) => notes_of(takes, picked)
            .map(|(Key { item: id, note }, held)| TuningAction::SetTunedPitch {
                id,
                note,
                pitch: held.sung,
            })
            .collect(),
        (TuningTool::Main, _) => {
            let Some(tuning) = takes.get(held.take).and_then(|take| take.tuning.as_ref()) else {
                return Vec::new();
            };
            let edit = held.note.edit;
            timed(
                held.key.item,
                tuning,
                &[held.key.note],
                part,
                if part == Part::Start { -edit.start } else { -edit.end },
            )
        }
        (TuningTool::Vibrato, _) => notes
            .map(|(id, notes)| TuningAction::SetTunedVibrato {
                id,
                notes,
                amount: was.vibrato,
            })
            .collect(),
        (TuningTool::Drift, _) => notes
            .map(|(id, notes)| TuningAction::SetTunedDrift {
                id,
                notes,
                amount: was.drift,
            })
            .collect(),
        (TuningTool::Formant, _) => notes
            .map(|(id, notes)| TuningAction::SetTunedFormant {
                id,
                notes,
                semitones: was.formant,
            })
            .collect(),
        (TuningTool::Transition, _) => notes
            .map(|(id, notes)| TuningAction::SetTunedTransition {
                id,
                notes,
                milliseconds: was.transition_ms,
            })
            .collect(),
        (TuningTool::Gain, _) => notes
            .map(|(id, notes)| TuningAction::SetTunedGain { id, notes, gain: was.gain })
            .collect(),
        (TuningTool::Split, _) => Vec::new(),
    }
}

/// The picked notes up (or down) to the next note of `scale`.
#[must_use]
pub fn stepped(takes: &[Take], picked: &Picked, scale: Scale, up: bool) -> Vec<TuningAction> {
    notes_of(takes, picked)
        .filter_map(|(Key { item: id, note }, held)| {
            let pitch = held.pitch();
            let next = |n: &i32| scale.has(*n);
            let to = if up {
                ((pitch + 0.005).floor() as i32 + 1..=127).find(next)?
            } else {
                (0..=(pitch - 0.005).ceil() as i32 - 1).rev().find(next)?
            };
            ((f64::from(to) - held.sung).abs() <= MAX_SHIFT).then_some(TuningAction::SetTunedPitch {
                id,
                note,
                pitch: f64::from(to),
            })
        })
        .collect()
}

/// A pitch as it's said: `A3`, `A3 +12`.
#[must_use]
pub fn said(pitch: f64) -> String {
    let near = pitch.round();
    let cents = ((pitch - near) * 100.0).round();
    let name = note_name(near as i32);
    if cents == 0.0 { name } else { format!("{name} {cents:+}") }
}

/// What a note's `tool` stands at, for the readout beside the pointer.
#[must_use]
pub fn readout(tool: TuningTool, note: &Note) -> String {
    let edit = note.edit;
    match tool {
        TuningTool::Main => said(note.pitch()),
        TuningTool::Vibrato => format!("{:.0} %", edit.vibrato * 100.0),
        TuningTool::Drift => format!("{:.0} %", edit.drift * 100.0),
        TuningTool::Formant => format!("{:+.1} st", edit.formant),
        TuningTool::Transition => format!("{:.0} ms", edit.transition_ms),
        TuningTool::Gain => format!("{:+.1} dB", edit.gain),
        TuningTool::Split => String::new(),
    }
}

/// What `text` typed over the value `tool` is for comes to, for the picked
/// notes: `A3`, `A3 +12`, `57.5` or `+20 ct` for a pitch, `80` or `80 %`
/// for an amount, `-1.5` semitones or decibels. None when it can't be read.
#[must_use]
pub fn typed(takes: &[Take], picked: &Picked, tool: TuningTool, text: &str) -> Option<Vec<TuningAction>> {
    let text = text.trim();
    let number = |units: &[&str]| {
        let bare = units.iter().find_map(|unit| text.strip_suffix(unit)).unwrap_or(text);
        bare.trim().parse::<f64>().ok().filter(|x| x.is_finite())
    };
    let each = |action: &dyn Fn(ItemId, Vec<NoteId>) -> TuningAction| {
        Some(by_item(picked).into_iter().map(|(id, notes)| action(id, notes)).collect())
    };
    match tool {
        TuningTool::Main => {
            if text.ends_with("ct") {
                let by = number(&["ct"])? / 100.0;
                return each(&|id, notes| TuningAction::MoveTunedNotes { id, notes, semitones: by });
            }
            let pitch = read_pitch(text)?;
            Some(
                picked
                    .iter()
                    .map(|key| TuningAction::SetTunedPitch {
                        id: key.item,
                        note: key.note,
                        pitch,
                    })
                    .collect(),
            )
        }
        TuningTool::Vibrato => number(&["%"]).and_then(|x| {
            each(&|id, notes| TuningAction::SetTunedVibrato {
                id,
                notes,
                amount: x / 100.0,
            })
        }),
        TuningTool::Drift => number(&["%"]).and_then(|x| {
            each(&|id, notes| TuningAction::SetTunedDrift {
                id,
                notes,
                amount: x / 100.0,
            })
        }),
        TuningTool::Formant => number(&["st"]).and_then(|x| each(&|id, notes| TuningAction::SetTunedFormant { id, notes, semitones: x })),
        TuningTool::Transition => number(&["ms"]).and_then(|x| {
            each(&|id, notes| TuningAction::SetTunedTransition {
                id,
                notes,
                milliseconds: x,
            })
        }),
        TuningTool::Gain => number(&["dB", "db"]).and_then(|x| each(&|id, notes| TuningAction::SetTunedGain { id, notes, gain: x })),
        TuningTool::Split => None,
    }
    .filter(|actions: &Vec<TuningAction>| applied(takes, actions).is_ok())
}

/// A pitch as a person writes it: a note's name and cents, or its number.
fn read_pitch(text: &str) -> Option<f64> {
    if let Ok(number) = text.parse::<f64>() {
        return (0.0..=127.0).contains(&number).then_some(number);
    }
    let (name, cents) = text.split_once([' ', '+']).unwrap_or((text, "0"));
    let cents: f64 = cents.trim().trim_start_matches('+').parse().ok()?;
    let note = (0..=127)
        .find(|note| note_name(*note).eq_ignore_ascii_case(name) || flat_name(*note).is_some_and(|flat| flat.eq_ignore_ascii_case(name)))?;
    Some(f64::from(note) + cents / 100.0)
}

/// A black key by its flat's name, or its sharp's: whichever [`note_name`]
/// doesn't say.
fn flat_name(note: i32) -> Option<String> {
    let said = note_name(note);
    let (step, octave) = said.split_at(said.find(|c: char| c.is_ascii_digit() || c == '-')?);
    let other = match step {
        "C#" => "Db",
        "D#" => "Eb",
        "F#" => "Gb",
        "G#" => "Ab",
        "A#" => "Bb",
        "Db" => "C#",
        "Eb" => "D#",
        "Gb" => "F#",
        "Ab" => "G#",
        "Bb" => "A#",
        _ => return None,
    };
    Some(format!("{other}{octave}"))
}
