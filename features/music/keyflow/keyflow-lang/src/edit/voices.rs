//! Notes moved to another voice at the same place (MuseScore's
//! Ctrl+Alt+1–4 on notes selected), and voices 1 and 2 of a bar exchanged.
//!
//! What moves leaves rests in voice 1; a lower voice left with nothing but
//! rests is taken out of the bar.

use std::collections::BTreeSet;

use super::commit::{lanes, melody_range};
use super::input::{Outcome, Pos, Score};
use super::music::{Bar, CHORD, Event, EventKind, Pitch};
use super::notes::{Pick, delete, editable, event_of, untie};

/// What moves as one: a note, or a tuplet with all its notes.
struct Block {
    bar: usize,
    /// Where it starts in the bar.
    tick: u32,
    events: Vec<Event>,
    /// Whether it is from another player's line.
    cue: bool,
}

/// The notes of one event that are selected, by place.
type Chosen = (Pos, Vec<Pitch>);

/// `picks`' notes in `voice` instead, where they are, and still selected.
pub(super) fn move_to(score: &mut Score, picks: &mut Vec<Pick>, voice: u8) -> Result<Outcome, String> {
    if voice > 3 {
        return Err("There are four voices".to_owned());
    }
    picks.retain(|pick| event_of(score, *pick).is_some_and(|event| event.pitch().is_some()));
    if picks.is_empty() {
        return Err("A rest stays in its voice: select the notes to move".to_owned());
    }
    let (there, mut leaving): (Vec<Pick>, Vec<Pick>) = picks.iter().copied().partition(|pick| pick.voice == voice);
    if leaving.is_empty() {
        return Err(format!("They are in voice {} already", voice + 1));
    }
    let mut chosen: Vec<Chosen> = there
        .iter()
        .filter_map(|pick| Some((pick.pos(), taken(&there, *pick, event_of(score, *pick)?).notes())))
        .collect();
    let blocks = lifted(score, &mut leaving)?;
    let mut changed: BTreeSet<usize> = delete(score, &mut leaving)?.changed.into_iter().collect();
    for block in &blocks {
        put(score, voice, block)?;
        changed.insert(block.bar);
        chosen.extend(places(block.tick, &block.events).map(|(tick, event)| (Pos { bar: block.bar, tick }, event.notes())));
    }
    untie(score, &mut changed);
    drop_silent(score, &changed);
    *picks = chosen.iter().flat_map(|chosen| heads(score, voice, chosen)).collect();
    Ok(Outcome::bars(changed.into_iter().collect()))
}

/// Voices 1 and 2 exchanged in every bar `picks` are in.
pub(super) fn exchange(score: &mut Score, picks: &mut Vec<Pick>) -> Result<Outcome, String> {
    let mut changed: BTreeSet<usize> = picks.iter().map(|pick| pick.bar).collect();
    for &bar in &changed {
        editable(score, 0, bar)?;
        editable(score, 1, bar)?;
        let [first, second] = [0, 1].map(|voice| Bar {
            written: true,
            ..score.voice_bars(voice)[bar].clone()
        });
        score.line_mut(0)[bar] = second;
        score.line_mut(1)[bar] = first;
    }
    for pick in picks.iter_mut().filter(|pick| pick.voice < 2) {
        pick.voice = 1 - pick.voice;
    }
    untie(score, &mut changed);
    drop_silent(score, &changed);
    picks.retain(|pick| score.voice_bars(pick.voice)[pick.bar].written);
    Ok(Outcome::bars(changed.into_iter().collect()))
}

/// `events` one after another from `tick`, each with where it starts.
fn places(tick: u32, events: &[Event]) -> impl Iterator<Item = (u32, Event)> {
    events.iter().scan(tick, |at, event| {
        let start = *at;
        *at += event.duration.ticks();
        Some((start, *event))
    })
}

/// `event`, which `on` is on, with only the notes of it that are in `picks`.
fn taken(picks: &[Pick], on: Pick, event: Event) -> Event {
    let here = || picks.iter().filter(move |pick| (pick.voice, pick.pos()) == (on.voice, on.pos()));
    if here().any(|pick| pick.head.is_none()) {
        return event;
    }
    let notes = event.notes();
    let some: Vec<Pitch> = here().filter_map(|pick| notes.get(usize::from(pick.head?)).copied()).collect();
    if some.is_empty() || some.len() == notes.len() {
        return event;
    }
    // The slur and the beam stay with the notes that stay.
    let mut part = Event {
        slur_start: false,
        slur_stop: false,
        beam: (false, false),
        ..event
    };
    part.set_notes(&some);
    part
}

/// The notes `picks` are on as what moves, in order. A tuplet's rests are
/// added to `picks`: it goes as one.
fn lifted(score: &Score, picks: &mut Vec<Pick>) -> Result<Vec<Block>, String> {
    let on: BTreeSet<Pick> = picks.iter().map(|pick| Pick { head: None, ..*pick }).collect();
    let mut blocks = Vec::new();
    let mut done: BTreeSet<Pick> = BTreeSet::new();
    for first in &on {
        if done.contains(first) {
            continue;
        }
        let line = &score.voice_bars(first.voice)[first.bar];
        let (from, to) = line
            .tuplet_at(first.tick)
            .map_or((first.tick, first.tick + 1), |(from, to, _)| (from, to));
        let mut events = Vec::new();
        for (tick, event) in places(0, &line.events).filter(|(tick, _)| (from..to).contains(tick)) {
            let pick = Pick { tick, ..*first };
            if event.kind == EventKind::Rest {
                picks.push(pick);
            } else if !on.contains(&pick) {
                return Err("Part of a tuplet does not change voice: select all of it".to_owned());
            }
            events.push(taken(picks, pick, event));
            done.insert(pick);
        }
        blocks.push(Block {
            bar: first.bar,
            tick: from,
            events,
            cue: line.cue,
        });
    }
    Ok(blocks)
}

/// `block` written into `voice`: over rests, or into the notes there when
/// they are as long.
fn put(score: &mut Score, voice: u8, block: &Block) -> Result<(), String> {
    editable(score, voice, block.bar)?;
    let line = &mut score.line_mut(voice)[block.bar];
    let from = block.tick;
    let to = from + block.events.iter().map(|event| event.duration.ticks()).sum::<u32>();
    if is_silent(line, from, to) {
        line.cue = if line.written { line.cue } else { block.cue };
        line.write(from, block.events.clone());
        return Ok(());
    }
    let there: Vec<Event> = places(0, &line.events)
        .filter(|(tick, _)| (from..to).contains(tick))
        .map(|(_, event)| event)
        .collect();
    let alike = line.starts().contains(&from)
        && there.len() == block.events.len()
        && there
            .iter()
            .zip(&block.events)
            .all(|(a, b)| a.duration == b.duration && a.kind != EventKind::Slash);
    if !alike {
        return Err(format!(
            "Voice {} has other notes there in bar {}: there is no room for these",
            voice + 1,
            block.bar + 1
        ));
    }
    let chords = there
        .iter()
        .zip(&block.events)
        .map(|(a, b)| joined(*a, *b))
        .collect::<Result<Vec<_>, _>>()?;
    line.write(from, chords);
    Ok(())
}

/// Whether `line` has only rests from `from` to `to`, and in all of any
/// tuplet that would be cut into.
fn is_silent(line: &Bar, from: u32, to: u32) -> bool {
    let tuplets = line.tuplets();
    let cut = tuplets.iter().filter(|(a, b, _)| *a < to && from < *b);
    let (from, to) = cut.fold((from, to), |(from, to), (a, b, _)| (from.min(*a), to.max(*b)));
    places(0, &line.events)
        .filter(|(tick, event)| *tick < to && from < tick + event.duration.ticks())
        .all(|(_, event)| event.kind == EventKind::Rest)
}

/// `new`'s notes in the chord `there`, as long as it is.
fn joined(there: Event, new: Event) -> Result<Event, String> {
    if new.pitch().is_none() {
        return Ok(there);
    }
    if there.pitch().is_none() {
        return Ok(new);
    }
    let mut notes = there.notes();
    for note in new.notes() {
        if !notes.iter().any(|had| is_same(*had, note)) {
            notes.push(note);
        }
    }
    if notes.len() > CHORD {
        return Err(format!("A chord of notes holds {CHORD} notes at most here"));
    }
    notes.sort_by_key(|p| (p.midi(), p.step()));
    let mut chord = Event {
        tie: there.tie || new.tie,
        marks: if there.marks == 0 { new.marks } else { there.marks },
        grace: if there.marks == 0 { new.grace } else { there.grace },
        slur_start: there.slur_start || new.slur_start,
        slur_stop: there.slur_stop || new.slur_stop,
        ..there
    };
    chord.set_notes(&notes);
    Ok(chord)
}

/// Whether two notes are the same one on the staff.
fn is_same(a: Pitch, b: Pitch) -> bool {
    (a.letter, a.alter, a.octave) == (b.letter, b.alter, b.octave)
}

/// `chosen` as picks in `voice`: the whole of the event when it's all of it.
fn heads(score: &Score, voice: u8, (at, chosen): &Chosen) -> Vec<Pick> {
    let whole = Pick {
        bar: at.bar,
        tick: at.tick,
        voice,
        head: None,
    };
    let notes = event_of(score, whole).map_or_else(Vec::new, |event| event.notes());
    let mut picked = Vec::new();
    for (note, head) in notes.iter().zip(0u8..) {
        if chosen.iter().any(|one| is_same(*one, *note)) {
            picked.push(Pick { head: Some(head), ..whole });
        }
    }
    if !picked.is_empty() && picked.len() == notes.len() {
        return vec![whole];
    }
    picked
}

/// The voices under the first with only rests taken out of `bars`, up to
/// one with notes: a voice is its place among a bar's lines.
fn drop_silent(score: &mut Score, bars: &BTreeSet<usize>) {
    for &bar in bars {
        for voice in (1..4u8).rev() {
            let Some(line) = score.line_mut(voice).get_mut(bar).filter(|line| line.written) else {
                continue;
            };
            let plain = |event: &Event| event.kind == EventKind::Rest && event.marks == 0 && event.duration.tuplet.is_none();
            if line.locked.is_some() || !line.events.iter().all(plain) {
                break;
            }
            line.regroup_rests();
            (line.written, line.cue) = (false, false);
        }
    }
}

/// `cell`, a bar's text, without voice `voice`'s line.
pub(super) fn without_lane(cell: &str, voice: u8) -> String {
    let (Some(open), Some(close)) = (cell.find("<<"), cell.rfind(">>")) else {
        return cell.to_owned();
    };
    let Some(inner) = cell.get(open + 2..close) else {
        return cell.to_owned();
    };
    let mut parts = lanes(inner);
    let with_melody = |part: &String| melody_range(part).is_some();
    let Some(at) = (0..parts.len()).filter(|i| with_melody(&parts[*i])).nth(usize::from(voice)) else {
        return cell.to_owned();
    };
    // Melodies one after another in a line are all the voice's.
    while let Some((from, to)) = melody_range(&parts[at]) {
        parts[at].replace_range(from..to, "");
    }
    parts.retain(|part| !part.trim().is_empty());
    let left = match &parts[..] {
        [one] => one.trim().to_owned(),
        _ => format!("<< {} >>", parts.join(" ; ")),
    };
    format!("{}{left}{}", &cell[..open], &cell[close + 2..])
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use crate::edit::commit::write_bars;
    use crate::edit::notes::change;
    use crate::edit::{Change, Pick, Score, TICKS_PER_WHOLE};
    use crate::text::chart::parse_chart;

    /// A chart of one bar, `bar`.
    fn chart(bar: &str) -> String {
        format!("Test\n120bpm 4/4 #C\n\nvs 1\n| {bar} |\n")
    }

    /// The note on `beat` (from 0) of `voice`.
    fn on(beat: u32, voice: u8) -> Pick {
        Pick {
            bar: 0,
            tick: beat * TICKS_PER_WHOLE / 4,
            voice,
            head: None,
        }
    }

    /// `what` done to `picks`: the text after, and what's selected.
    fn done(text: &str, picks: &[Pick], what: Change) -> Result<(String, Vec<Pick>), String> {
        let read = parse_chart(text).unwrap();
        let mut score = Score::from_text(text, &read);
        let mut picks = picks.to_vec();
        let out = change(&mut score, &mut picks, what);
        if let Some(why) = out.refused {
            return Err(why);
        }
        Ok((write_bars(text, &read, &score, &out.changed)?, picks))
    }

    #[test]
    fn notes_go_to_voice_2_and_back_and_the_empty_voice_goes() {
        let text = chart("<< C ; m{ C:44 D:44 E:44 F:44 } >>");
        let (two, picks) = done(&text, &[on(2, 0), on(3, 0)], Change::Voice(1)).unwrap();
        assert!(two.contains("<< C ; m{ C:44 D:44 r2 } ; m{ r2 E:44 F:44 } >>"), "{two}");
        assert_eq!(picks, [on(2, 1), on(3, 1)], "still selected");
        let (one, picks) = done(&two, &picks, Change::Voice(0)).unwrap();
        assert!(one.contains("| << C ; m{ C:44 D:44 E:44 F:44 } >> |"), "{one}");
        assert_eq!(picks, [on(2, 0), on(3, 0)]);
    }

    #[test]
    fn a_note_joins_one_as_long_and_is_refused_by_another() {
        let text = chart("<< C ; m{ C:44 D:42 r4 } ; m{ E:44 F:44 r2 } >>");
        let (joined, picks) = done(&text, &[on(0, 1)], Change::Voice(0)).unwrap();
        let score = Score::from_text(&joined, &parse_chart(&joined).unwrap());
        assert_eq!(score.voice_bars(0)[0].events[0].notes().len(), 2, "{joined}");
        assert_eq!(picks, [Pick { head: Some(1), ..on(0, 0) }]);
        let why = done(&text, &[on(1, 1)], Change::Voice(0)).unwrap_err();
        assert!(why.contains("Voice 1 has other notes"), "{why}");
    }

    #[test]
    fn voices_1_and_2_are_exchanged() {
        let text = chart("<< C ; m{ C:44 r2. } ; m{ E:44 F:44 r2 } >>");
        let (swapped, picks) = done(&text, &[on(0, 0)], Change::ExchangeVoices).unwrap();
        assert!(swapped.contains("m{ E:44 F:44 r2 } ; m{ C:44 r2. }"), "{swapped}");
        assert_eq!(picks, [on(0, 1)]);
    }

    /// An accent on the first voice (`->`) closes nothing: the voice below
    /// is still its own lane.
    #[test]
    fn a_voice_below_accented_notes_is_edited() {
        let text = chart("<< C ; m{ G:51-> } ; m{ E:42 E:42 } >>");
        let (after, _) = done(&text, &[on(0, 1)], Change::Semitone(true)).unwrap();
        assert!(after.contains("<< C ; m{ G:51-> } ; m{ F:42 E:42 } >>"), "{after}");
    }

    #[test]
    fn notes_of_both_voices_picked_go_to_one() {
        let text = "Six\n#D 72bpm 6/8 treble\n\nVS 3\nD | << m{ D:44. F#:48 r4 } ; m{ r4. r8 E:48 D:48 } >> | D\n";
        let at = |tick, voice| Pick {
            bar: 1,
            ..Pick { tick, ..on(0, voice) }
        };
        let picks = [at(80_640, 0), at(80_640, 1), at(100_800, 1)];
        let (after, _) = done(text, &picks, Change::Voice(0)).unwrap();
        assert!(after.contains("m{ D:44. F#:48 E:48 D:48 }") && !after.contains("; m{"), "{after}");
    }

    /// The notes beside a chord stay when the chord is changed.
    #[test]
    fn a_chord_written_beside_notes_keeps_them() {
        use crate::edit::commit::with_chords;
        assert_eq!(with_chords("F m{ C:41 }", "G"), "G m{ C:41 }");
        assert_eq!(
            with_chords("\"Build\" F m{ C:42 } G m{ D:42 }", "Am"),
            "\"Build\" Am m{ C:42 } m{ D:42 }"
        );
        assert_eq!(with_chords("<< F m{ C:41 } ; m{ E:41 } >>", "G"), "<< G m{ C:41 } ; m{ E:41 } >>");
        assert_eq!(with_chords("<< m{ C:41 } ; m{ E:41 } >>", "G"), "<< G ; m{ C:41 } ; m{ E:41 } >>");
    }
}
