//! The written part: the song's MIDI of what a group's player meant (a
//! kit's drum MIDI), read in project time and held up to the events. The
//! reads and edits that work from it: the written notes, a class against
//! its notes, every event reviewed against the part, the groove, whether
//! a MIDI view plays the events, the planner, fills found, grid zones from
//! the part.
//!
//! **Which track holds it** ([`find_track`]): old Studio's rule
//! (`engine-core/src/drum_reference.rs:187` `find_track` at `6985ad98f`),
//! made material's words instead of a drum's: the first track that is no
//! folder and none of the group's, whose name holds `midi` and the
//! group's material (its preset's name or its own, a plural's `s` left
//! off: `Drum MIDI` for the drums preset or a group called `Drums`), and
//! that holds a MIDI item no generator wrote (a guide, a chart, the lyrics
//! are no one's part). It is a name rule and not a field of the group
//! because an [`editing::EditGroup`] field needs an editing action to set
//! it, and every editing action is matched by the document, its text form
//! and its sync, which are others' crates; the names are what a song's
//! set-up (`song-prep`) already writes.
//!
//! **Which notes** ([`notes`]): unmuted notes of unmuted MIDI items, at
//! a velocity above 0, where the item plays: an item on no lane always,
//! one on a lane where the track's comp takes that lane (the audio's rule,
//! `audio-item/src/comp.rs`; old Studio read a comped part through its
//! active comp, `drum_reference.rs:96`), a note doubled by overlapping
//! items once.
//!
//! **Which class a note is** ([`Map`]): learned from the events (a pitch
//! whose notes land on a class's events more often than chance, old
//! `learn_map`), the hand's map ([`editing::EditGroup::note_map`]) over
//! it (`drum_map_set.rs` `over`), and a class the two leave without a
//! pitch on its preset's note, where no class has that pitch.

use crate::{
    cut::Base,
    pattern::{Learned, Performance},
};
use std::collections::BTreeMap;

use edit_plan_dsp::note_map::{self, WrittenNote};
use editing::{
    ClassLabel, EditAnswer, EditGroup, EditOutcome, EditingAction, Event, Flag, Heard, Origin, RequestError, Song, Span, Where, Zone,
    ZoneId, ZoneKind, ZoneOrigin,
    plan::{BarLine, PlayedEvent},
    service::{
        ClassGroove, Compared, Departure, GrooveRead, GrooveSlot, InStep, NoteAgainst, OffNote, Reviewed, SliceGap, WrittenNoteRow,
        WrittenPage,
    },
};
use midi_item::{MidiItem, TICKS_PER_QUARTER};
use tempo_map::BarPosition;
use time::{Beats, Seconds};
use track::TrackId;

/// How near a class's events a pitch's notes land to be its, s (old
/// `NOTE_WINDOW`, `edit.rs:183`).
pub const NOTE_WINDOW: f64 = 0.06;
/// How near its own note an event is on it, s (`ON_NOTE_REVIEW`, `edit.rs:304`).
pub const ON_NOTE: f64 = 0.005;
/// How many notes a page of the written part holds.
pub const PAGE: usize = 256;
/// How many notes a compare details unless asked (`edit.rs:1049`).
pub const DETAIL: u32 = 50;
/// How many events off their note a review lists unless asked (`edit.rs:384`).
pub const OFF_LISTED: u32 = 40;
/// How many slice gaps a review lists (`edit.rs:419`).
pub const GAPS_LISTED: usize = 20;
/// How many events or notes out of step a check names (`hits_midi.rs` `SHOWN`).
pub const SHOWN: usize = 20;
/// How near a note is to its event to be its, s (`hits_midi.rs:119`
/// `ON_THE_HIT`): half a MIDI tick at any tempo a part is played at.
pub const ON_THE_EVENT: f64 = 0.001;
/// How far from a slot's event a written note votes for its line, beats
/// (`VOTE_WINDOW_BEATS`, `edit.rs:1758`).
pub const VOTE_WINDOW_BEATS: f64 = 0.25;
/// Two notes of one pitch this close are one, s (`drum_reference.rs:160`).
const DOUBLED: f64 = 0.002;
/// A gap between two slices narrower than this is a seam, s.
const SEAM: f64 = 0.0005;

/// The group's material in words: its preset's name and its own, each
/// lowercased and a plural's `s` left off.
fn material(group: &EditGroup) -> Vec<String> {
    [group.preset.name.as_str(), group.name.as_str()]
        .into_iter()
        .map(|word| {
            let word = word.trim().to_lowercase();
            word.strip_suffix('s').map_or(word.clone(), str::to_string)
        })
        .filter(|word| !word.is_empty() && word != "plain")
        .collect()
}

/// Whether `item` is part of a written part: a MIDI item no generator wrote.
fn is_written(item: &item::Item) -> bool {
    item.kind == midi_item::KIND && midi_conventions::Role::of(&item.data).is_none()
}

/// The track holding the group's written part, by the module's rule.
#[must_use]
pub fn find_track(song: &Song, group: &EditGroup) -> Option<TrackId> {
    let words = material(group);
    song.tracks
        .all()
        .iter()
        .map(|t| (t.id, t.name.to_lowercase()))
        .find_map(|(id, name)| {
            let folder = song.tracks.all().iter().any(|other| other.parent == Some(id));
            let named = name.contains("midi") && words.iter().any(|w| name.contains(w.as_str()));
            (named && !folder && !group.has(id) && song.items.on(id).any(is_written)).then_some(id)
        })
}

/// The track's written notes in project time, by time.
#[must_use]
pub fn notes(song: &Song, track: TrackId) -> Vec<WrittenNote> {
    let segments = song.lanes.get(&track).map(comping::Comping::segments);
    let mut out = Vec::new();
    for item in song.items.on(track).filter(|i| is_written(i) && !i.muted) {
        let Some(content) = MidiItem::of(item) else { continue };
        let placed = timebase::Placed {
            position: item.position,
            length: item.length,
            offset: item.offset,
            rate: item.rate,
            fade_in: item.fade_in.seconds,
            fade_out: item.fade_out.seconds,
            timebase: item.timebase.unwrap_or_default(),
            // MIDI counts in beats: content kept with a time ruler is the
            // project's beats (as the MIDI player reads it).
            ruler: match item.ruler {
                timebase::Ruler::Time => timebase::Ruler::Project,
                ruler => ruler,
            },
            beats: item.beats,
        };
        let plays = |t: f64| match (&segments, item.lane) {
            (Some(segments), Some(lane)) => segments.iter().any(|s| s.lane == lane && s.start <= t && t < s.end),
            _ => true,
        };
        for note in content.notes.values().filter(|n| !n.muted && n.velocity > 0) {
            let Some(at) = placed.time_of_content_beats(&song.tempo, Beats(note.start as f64 / TICKS_PER_QUARTER as f64)) else {
                continue;
            };
            if at.0 >= item.position - 1e-6 && at.0 < item.end() && plays(at.0) {
                out.push(WrittenNote {
                    time: at.0,
                    pitch: note.pitch,
                    velocity: note.velocity,
                });
            }
        }
    }
    out.sort_by(|a, b| a.time.total_cmp(&b.time).then(a.pitch.cmp(&b.pitch)));
    out.dedup_by(|a, b| a.pitch == b.pitch && (a.time - b.time).abs() < DOUBLED);
    out
}

/// The group's written part: its track and notes, or why there's none.
///
/// # Errors
///
/// No track holds it.
pub fn part(song: &Song, group: &EditGroup) -> Result<(TrackId, Vec<WrittenNote>), RequestError> {
    let track = find_track(song, group).ok_or(RequestError::NoWrittenPart)?;
    Ok((track, notes(song, track)))
}

/// Each class's events where they play now, by time (events whose sound
/// has gone left out).
#[must_use]
pub fn playing<'g>(song: &Song, group: &'g EditGroup) -> BTreeMap<ClassLabel, Vec<(f64, &'g Event)>> {
    let mut out: BTreeMap<ClassLabel, Vec<(f64, &Event)>> = BTreeMap::new();
    let playing = song.playing(group);
    for e in &group.events {
        if let Some(t) = playing.plays(e) {
            out.entry(e.class.clone()).or_default().push((t, e));
        }
    }
    for list in out.values_mut() {
        list.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    out
}

/// Which class each pitch of the written part is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Map(pub BTreeMap<u8, ClassLabel>);

impl Map {
    /// Learned from `notes` against the events as they play, the hand's
    /// over it, the preset's notes where both leave a class without one.
    #[must_use]
    pub fn of(group: &EditGroup, notes: &[WrittenNote], playing: &BTreeMap<ClassLabel, Vec<(f64, &Event)>>) -> Map {
        let classes: Vec<(String, Vec<f64>)> = playing
            .iter()
            .map(|(c, list)| (c.0.clone(), list.iter().map(|(t, _)| *t).collect()))
            .collect();
        let learned = note_map::learn_map(notes, &classes, NOTE_WINDOW)
            .into_iter()
            .map(|m| event_dsp::note_map::Mapped {
                pitch: m.pitch,
                notes: u32::try_from(m.notes).unwrap_or(u32::MAX),
                class: m.class,
                agreement: m.agreement,
            })
            .collect();
        let hand = event_dsp::note_map::from_note_map(&group.note_map);
        let mut map: BTreeMap<u8, ClassLabel> = event_dsp::note_map::over(learned, &hand)
            .into_iter()
            .filter_map(|m| Some((m.pitch, ClassLabel::new(m.class?))))
            .collect();
        for spec in &group.preset.classes {
            if let Some(note) = spec.note
                && !map.values().any(|c| c == &spec.label)
                && !map.contains_key(&note)
            {
                map.insert(note, spec.label.clone());
            }
        }
        Map(map)
    }

    /// The pitches `class` is written on.
    #[must_use]
    pub fn pitches(&self, class: &ClassLabel) -> Vec<u8> {
        self.0.iter().filter(|(_, c)| *c == class).map(|(p, _)| *p).collect()
    }

    /// The times of `notes` the map gives `class` (any class: `None`), by time.
    #[must_use]
    pub fn times(&self, notes: &[WrittenNote], class: Option<&ClassLabel>) -> Vec<f64> {
        notes
            .iter()
            .filter(|n| self.0.get(&n.pitch).is_some_and(|c| class.is_none_or(|want| want == c)))
            .map(|n| n.time)
            .collect()
    }
}

/// When each class is written, by time.
///
/// # Errors
///
/// No track holds the written part.
pub fn by_class(song: &Song, group: &EditGroup) -> Result<BTreeMap<ClassLabel, Vec<f64>>, RequestError> {
    let (_, notes) = part(song, group)?;
    let map = Map::of(group, &notes, &playing(song, group));
    let classes: std::collections::BTreeSet<&ClassLabel> = map.0.values().collect();
    Ok(classes
        .into_iter()
        .map(|class| (class.clone(), map.times(&notes, Some(class))))
        .collect())
}

/// `t` as a bar and a beat from 1 (`2.5`: half way through beat 2).
fn bar_beat(song: &Song, t: f64) -> (i32, f64) {
    let at = song.tempo.bar_at(Seconds(t));
    (at.bar, f64::from(at.beat) + at.fraction)
}

/// `t` counted as the owner writes it: `118.4.25`.
pub fn counted(song: &Song, t: f64) -> String {
    let at = song.tempo.bar_at(Seconds(t + 1e-6));
    edit_plan_dsp::request::bar_beat((at.bar, at.beat, at.fraction))
}

/// A sixteenth at `t`, s.
pub(crate) fn sixteenth(song: &Song, t: f64) -> f64 {
    15.0 / song.tempo.tempo_at(Seconds(t)).max(1.0)
}

/// The time in `list` (by time) nearest `t` (`nearest_of`, `edit.rs:330`).
fn nearest(list: &[f64], t: f64) -> Option<f64> {
    let at = list.partition_point(|l| *l < t);
    [at.checked_sub(1), Some(at)]
        .into_iter()
        .flatten()
        .filter_map(|i| list.get(i).copied())
        .min_by(|x, y| (x - t).abs().total_cmp(&(y - t).abs()))
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The stretches a `Where` names, each with its name (a section's, or
/// `from–to`); the whole song when it names none.
fn named_spans(song: &Song, place: &Where) -> Result<Vec<(String, f64, f64)>, RequestError> {
    if place.is_everywhere() {
        return Ok(vec![("whole song".into(), 0.0, f64::INFINITY)]);
    }
    let mut out: Vec<(String, f64, f64)> = place
        .spans
        .iter()
        .map(|s| (format!("{:.2}–{:.2}", s.from, s.to), s.from, s.to))
        .collect();
    for name in &place.sections {
        let before = out.len();
        let named = song.sections.iter().filter(|s| &s.name == name);
        out.extend(named.map(|s| (s.name.clone(), s.span.from, s.span.to)));
        if out.len() == before {
            return Err(RequestError::NoSuchSection { name: name.clone() });
        }
    }
    Ok(out)
}

/// From the song's start to just past its last event as it plays.
fn whole(song: &Song, group: &EditGroup) -> (f64, f64) {
    let playing = song.playing(group);
    let last = group.events.iter().filter_map(|e| playing.plays(e)).fold(0.0, f64::max);
    (0.0, last + 0.001)
}

/// Whether a zone that holds is over recorded time `at` (any kind, or
/// only `kind`).
pub(crate) fn in_zone(group: &EditGroup, at: f64, kind: Option<ZoneKind>) -> bool {
    group
        .zones
        .iter()
        .any(|z| z.holds() && kind.is_none_or(|k| z.kind == k) && z.start <= at && at < z.end)
}

// ── the reads ───────────────────────────────────────────────────────────

/// The written part, a page at a time (old `DRUMS_REFERENCE`, `edit.rs:929`).
///
/// # Errors
///
/// No written part.
pub fn written_notes(
    song: &Song,
    group: &EditGroup,
    written: &editing::Written,
    span: Option<Span>,
    page: u32,
) -> Result<EditAnswer, RequestError> {
    let (track, notes) = part(song, group)?;
    let pitches = match written {
        editing::Written::Note(note) => vec![*note],
        editing::Written::Class(class) => Map::of(group, &notes, &playing(song, group)).pitches(class),
    };
    let all: Vec<&WrittenNote> = notes
        .iter()
        .filter(|n| pitches.contains(&n.pitch) && span.is_none_or(|s| s.contains(n.time)))
        .collect();
    let rows = all
        .iter()
        .skip(page as usize * PAGE)
        .take(PAGE)
        .map(|n| {
            let (bar, beat) = bar_beat(song, n.time);
            WrittenNoteRow {
                time: n.time,
                bar,
                beat,
                pitch: n.pitch,
                velocity: n.velocity,
            }
        })
        .collect();
    Ok(EditAnswer::WrittenNotes(WrittenPage {
        track,
        total: count(all.len()),
        page,
        notes: rows,
    }))
}

/// One class's events held up to its written notes (old `DRUMS_COMPARE`,
/// `edit.rs:977`).
///
/// # Errors
///
/// No written part.
pub fn compare(
    song: &Song,
    group: &EditGroup,
    class: &ClassLabel,
    span: Option<Span>,
    window_ms: Option<f64>,
    limit: Option<u32>,
) -> Result<EditAnswer, RequestError> {
    let (_, notes) = part(song, group)?;
    let playing = playing(song, group);
    let map = Map::of(group, &notes, &playing);
    let inside = |t: &f64| span.is_none_or(|s| s.contains(*t));
    let written: Vec<f64> = map.times(&notes, Some(class)).into_iter().filter(inside).collect();
    let played: Vec<f64> = playing
        .get(class)
        .map(|list| list.iter().map(|(t, _)| *t).filter(inside).collect())
        .unwrap_or_default();
    let c = note_map::compare(&written, &played, window_ms.map_or(NOTE_WINDOW, |ms| ms / 1000.0));
    let mut offsets: Vec<f64> = c.matched.iter().map(|m| m.2).collect();
    offsets.sort_by(f64::total_cmp);
    let at = |t: f64| bar_beat(song, t);
    let mut detail: Vec<NoteAgainst> = c
        .missing
        .iter()
        .map(|t| (*t, None))
        .chain(c.matched.iter().map(|(t, _, off)| (*t, Some(*off))))
        .map(|(time, offset_ms)| {
            let (bar, beat) = at(time);
            NoteAgainst {
                time,
                bar,
                beat,
                offset_ms,
            }
        })
        .collect();
    detail.sort_by(|x, y| {
        let key = |n: &NoteAgainst| n.offset_ms.map_or(f64::INFINITY, f64::abs);
        key(y).total_cmp(&key(x))
    });
    detail.truncate(limit.unwrap_or(DETAIL) as usize);
    Ok(EditAnswer::Compare(Compared {
        class: class.clone(),
        pitches: map.pitches(class),
        notes: count(written.len()),
        events: count(played.len()),
        matched: count(c.matched.len()),
        missing: count(c.missing.len()),
        extra: count(c.extra.len()),
        median_offset_ms: offsets.get(offsets.len() / 2).copied(),
        worst_offset_ms: offsets.iter().copied().max_by(|x, y| x.abs().total_cmp(&y.abs())),
        detail,
        extra_events: c.extra,
    }))
}

/// Every event where it plays now held up to the written part, stretch by
/// stretch (old `DRUMS_REVIEW`, `edit.rs:345`): on its own class's note
/// (within 5 ms), on another class's (a figure played on other classes),
/// off its own (within a sixteenth and 10 ms: how far, and where), or
/// unwritten; and where an edited track's slices leave a gap.
///
/// # Errors
///
/// No written part; a section the song hasn't.
pub fn review(song: &Song, group: &EditGroup, place: &Where, fills: bool, limit: Option<u32>) -> Result<EditAnswer, RequestError> {
    let (_, notes) = part(song, group)?;
    let playing = playing(song, group);
    let map = Map::of(group, &notes, &playing);
    let all = map.times(&notes, None);
    let mut out = Vec::new();
    for (name, from, to) in named_spans(song, place)? {
        // A downbeat pushed early is the stretch's first event, not the
        // last of the one before: half a sixteenth either end.
        let (lo, hi) = (from - sixteenth(song, from) / 2.0, to - sixteenth(song, to) / 2.0);
        let (mut events, mut on, mut other, mut unwritten) = (0, 0, 0, 0);
        let mut off = Vec::new();
        for (class, list) in &playing {
            let own = map.times(&notes, Some(class));
            for &(t, e) in list.iter().filter(|(t, _)| *t >= lo && *t < hi) {
                events += 1;
                let step = sixteenth(song, t);
                let mine = nearest(&own, t).filter(|n| (n - t).abs() <= step + 0.01);
                let any = nearest(&all, t).filter(|n| (n - t).abs() <= ON_NOTE);
                match (mine, any) {
                    (Some(n), _) if (n - t).abs() <= ON_NOTE => on += 1,
                    (_, Some(_)) => other += 1,
                    (Some(n), None) => off.push(OffNote {
                        event: e.id.clone(),
                        class: class.clone(),
                        plays: t,
                        plays_at: counted(song, t),
                        written: n,
                        written_at: counted(song, n),
                        off_ms: round1((t - n) * 1000.0),
                        in_fill: in_zone(group, e.at, Some(ZoneKind::Fill)),
                    }),
                    (None, None) => unwritten += 1,
                }
            }
        }
        let off_note = count(off.len());
        if !fills {
            off.retain(|o| !o.in_fill);
        }
        off.sort_by(|x, y| y.off_ms.abs().total_cmp(&x.off_ms.abs()));
        off.truncate(limit.unwrap_or(OFF_LISTED) as usize);
        out.push(Reviewed {
            name,
            events,
            on_note: on,
            on_other: other,
            off_note,
            unwritten,
            off,
            gaps: gaps(song, group, (lo, hi)),
        });
    }
    Ok(EditAnswer::Review(out))
}

/// Where an edited track plays nothing between two of its slices, inside
/// `span` (old `hits::gaps`): the first [`GAPS_LISTED`].
fn gaps(song: &Song, group: &EditGroup, (lo, hi): (f64, f64)) -> Vec<SliceGap> {
    let mut out = Vec::new();
    for track in group.tracks.iter().filter(|t| t.lanes.is_some()) {
        let items = song.edit_items(track);
        let mut reach = f64::NEG_INFINITY;
        for item in &items {
            if reach.is_finite() && item.position - reach > SEAM && reach < hi && item.position > lo {
                out.push(SliceGap {
                    track: track.track,
                    from: reach,
                    to: item.position,
                });
            }
            reach = reach.max(item.end());
        }
    }
    out.sort_by(|a, b| a.from.total_cmp(&b.from));
    out.truncate(GAPS_LISTED);
    out
}

/// Each stretch's groove, learned from its events as they play (zones left
/// out), its lines settled by the written part where there is one (old
/// `DRUMS_GROOVE`, `edit.rs:1977` `groove_out` and `:1779` `groove_of`).
///
/// # Errors
///
/// A section the song hasn't; too few bars to learn from.
pub fn groove(song: &Song, group: &EditGroup, place: &Where, triplets: bool) -> Result<EditAnswer, RequestError> {
    let performance = Performance::of(song, group, Base::Now);
    let classes = &performance.classes;
    let whole = whole(song, group);
    let mut out = Vec::new();
    for (name, from, to) in named_spans(song, place)? {
        let (from, to) = (from.max(0.0), to.min(whole.1));
        let Some(Learned { groove: g, hits, .. }) = performance.learn(song, (from, to), (from, to), triplets) else {
            return Err(RequestError::TooFewBars { name });
        };
        let beat_len = 60.0 / song.tempo.tempo_at(Seconds(from)).max(1.0);
        let ms = |b: f64| round1(b * beat_len * 1000.0);
        let label = |class: usize| classes.get(class).cloned().unwrap_or_else(|| ClassLabel::new(""));
        let per_class = (0..classes.len())
            .filter_map(|class| {
                let mut slots: Vec<&quantize_dsp::groove::Slot> = g.slots.iter().filter(|s| s.class == class).collect();
                slots.sort_by(|a, b| a.line.total_cmp(&b.line));
                (!slots.is_empty()).then(|| ClassGroove {
                    class: label(class),
                    slots: slots
                        .into_iter()
                        .map(|s| GrooveSlot {
                            at: quantize_dsp::groove::count(s.line, g.beats, g.cycle_bars),
                            played: s.cycles,
                            of: g.cycles,
                            feel_ms: ms(s.feel),
                            spread_ms: ms(s.spread),
                        })
                        .collect(),
                })
            })
            .collect();
        let departures = g
            .departures(&hits)
            .into_iter()
            .map(|(cycle, extra, missing)| Departure {
                bar: cycle * g.cycle_bars + g.first_bar,
                extra: extra
                    .iter()
                    .map(|h| format!("{} {}:{:.2}", label(h.class).0, h.bar, h.beat + 1.0))
                    .collect(),
                missing: missing
                    .iter()
                    .map(|s| {
                        format!(
                            "{} {}",
                            label(s.class).0,
                            quantize_dsp::groove::count(s.line, g.beats, g.cycle_bars)
                        )
                    })
                    .collect(),
            })
            .collect();
        out.push(GrooveRead {
            name,
            cycle_bars: g.cycle_bars,
            cycles: g.cycles,
            placed: (g.placed * 100.0).round() / 100.0,
            regular: (g.regular * 100.0).round() / 100.0,
            classes: per_class,
            departures,
        });
    }
    Ok(EditAnswer::Groove(out))
}

/// Whether the MIDI on `track` plays the events where they play, each on
/// its class's note at the velocity `events_to_notes` gives it (old
/// `DRUMS_HITS_CHECK`, `hits_midi.rs:556`): each note matched to an
/// unmatched event of its pitch within [`ON_THE_EVENT`].
#[must_use]
pub fn notes_in_step(song: &Song, group: &EditGroup, track: TrackId, span: Option<Span>) -> EditAnswer {
    let inside = |t: f64| span.is_none_or(|s| s.contains(t));
    let playing = song.playing(group);
    let shown: Vec<(f64, u8, u8)> = event_dsp::notes::events_to_notes(&group.events, track, |c| group.note_of(c), |e| playing.heard(e))
        .into_iter()
        .map(|n| (n.at, n.pitch, n.velocity))
        .filter(|n| inside(n.0))
        .collect();
    let written: Vec<(f64, u8, u8)> = notes(song, track)
        .into_iter()
        .map(|n| (n.time, n.pitch, n.velocity))
        .filter(|n| inside(n.0))
        .collect();
    let mut used = vec![false; shown.len()];
    let mut velocities = 0;
    let mut stray = Vec::new();
    for n in &written {
        let found = shown
            .iter()
            .enumerate()
            .filter(|(i, h)| h.1 == n.1 && (h.0 - n.0).abs() <= ON_THE_EVENT && !used[*i])
            .min_by(|a, b| (a.1.0 - n.0).abs().total_cmp(&(b.1.0 - n.0).abs()))
            .map(|(i, _)| i);
        match found {
            Some(i) => {
                used[i] = true;
                if shown[i].2 != n.2 {
                    velocities += 1;
                }
            }
            None => stray.push(n.0),
        }
    }
    let unplayed: Vec<f64> = shown.iter().zip(&used).filter(|(_, u)| !**u).map(|(h, _)| h.0).collect();
    EditAnswer::NotesInStep(InStep {
        track,
        events: count(shown.len()),
        notes: count(written.len()),
        in_step: unplayed.is_empty() && stray.is_empty() && velocities == 0,
        unplayed: unplayed.into_iter().take(SHOWN).collect(),
        stray: stray.into_iter().take(SHOWN).collect(),
        velocities,
    })
}

// ── the edits ───────────────────────────────────────────────────────────

/// An event as the planner reads it (old `drum_plan.rs:277`): `unsure` is
/// a found event the detector was under 0.6 sure of.
fn detected(e: &Event, time: f64) -> edit_plan_dsp::request::Detected {
    edit_plan_dsp::request::Detected {
        id: e.id.0.clone(),
        class: e.class.0.clone(),
        time,
        peak_db: e.peak_db,
        from_key: matches!(e.heard, Heard::Key | Heard::Both),
        from_signal: matches!(e.heard, Heard::Signal | Heard::Both),
        ghost: e.has(Flag::Ghost),
        bleed: e.has(Flag::Bleed),
        pair: e.has(Flag::Pair) || e.ride.as_ref().is_some_and(|r| r.kind == editing::RideKind::Pair),
        unsure: e.origin == Origin::Auto && e.confidence < 0.6,
        false_double: e.has(Flag::FalseDouble),
    }
}

/// Every bar from the one before `span` to two after it (old
/// `drum_plan.rs:404` `bars_over`); an open end is the song's: its last
/// section's end or last event, whichever is later (old Studio took ten
/// minutes when it had no sections).
fn bars_over(song: &Song, group: &EditGroup, span: (f64, f64)) -> Vec<BarLine> {
    let end = if span.1.is_finite() {
        span.1
    } else {
        song.sections.iter().map(|s| s.span.to).fold(whole(song, group).1, f64::max)
    };
    let start = if span.0.is_finite() { span.0.max(0.0) } else { 0.0 };
    let at = |bar: i32| {
        song.tempo
            .seconds_at_bar(BarPosition {
                bar,
                beat: 1,
                fraction: 0.0,
            })
            .0
    };
    let mut bar = (song.tempo.bar_at(Seconds(start)).bar - 1).max(1);
    let mut out = Vec::new();
    loop {
        let (from, next) = (at(bar), at(bar + 1));
        // A bar start converted back to seconds can land a rounding before
        // the meter change. The meter is constant inside the bar.
        let signature = song.tempo.signature_at(Seconds(f64::midpoint(from, next)));
        let beats = signature.numerator.max(1);
        out.push(BarLine {
            bar,
            at: from,
            beats,
            unit: signature.denominator.max(1),
            beat: (next - from) / f64::from(beats),
        });
        bar += 1;
        if from > end + 2.0 * (next - from) || out.len() > 10_000 || next <= from {
            break;
        }
    }
    out
}

/// When each beat of `bars` is, and the one after the last; none when every
/// bar's are even, as [`BarLine::beat`] says. A bar cut short by a change of
/// meter has the rest of its beats where the next bar starts.
fn beats_of(song: &Song, bars: &[BarLine]) -> Vec<f64> {
    let ends = |bar: &BarLine| bar.at + f64::from(bar.beats) * bar.beat;
    let at = |bar: &BarLine, beat: u32| {
        let there = BarPosition {
            bar: bar.bar,
            beat: i32::try_from(beat + 1).unwrap_or(i32::MAX),
            fraction: 0.0,
        };
        song.tempo.seconds_at_bar(there).0.min(ends(bar))
    };
    let even = |bar: &BarLine| (1..bar.beats).all(|beat| (at(bar, beat) - bar.at - f64::from(beat) * bar.beat).abs() < 1e-4);
    if bars.iter().all(even) {
        return Vec::new();
    }
    let last = bars.last().map(ends);
    let beats = bars.iter().flat_map(|bar| (0..bar.beats).map(move |beat| at(bar, beat)));
    beats.chain(last).collect()
}

/// The plan of where every playing event goes (old `DRUMS_PLAN`,
/// `drum_plan.rs:46`): the request built from the song (its events as
/// they play in the stretch, the written part mapped to classes where
/// there is one, the bars, sections and zones), planned with the group's
/// material's knowledge. The plan is the answer's report; `apply` hands
/// it to the cut as an apply's decisions.
///
/// # Errors
///
/// A section the song hasn't; no events playing in the stretch.
pub fn plan(
    song: &Song,
    group: &EditGroup,
    place: &Where,
    settings: &editing::plan::Settings,
    base: Base,
) -> Result<(editing::PlanRequest, editing::plan::Plan), RequestError> {
    let spans = crate::quantize::reached_by(song, place)?;
    let span = if spans.is_empty() {
        (f64::NEG_INFINITY, f64::INFINITY)
    } else {
        (
            spans.iter().map(|s| s.from).fold(f64::INFINITY, f64::min),
            spans.iter().map(|s| s.to).fold(f64::NEG_INFINITY, f64::max),
        )
    };
    let playing = song.playing(group);
    let played: Vec<edit_plan_dsp::request::Detected> = group
        .events
        .iter()
        .filter_map(|e| {
            let at = match base {
                Base::Now => playing.plays(e)?,
                Base::Recorded => e.at,
            };
            Some(detected(e, at))
        })
        .collect();
    let mut hits: Vec<PlayedEvent> = edit_plan_dsp::request::played_in(&played, span);
    // A section played more than once: what is between its times is not asked for.
    hits.retain(|hit| spans.is_empty() || spans.iter().any(|s| (s.from..s.to).contains(&hit.time)));
    if hits.is_empty() {
        return Err(RequestError::NothingToPlan);
    }
    let notes = match find_track(song, group) {
        Some(track) => {
            let hand: std::collections::HashMap<String, u8> = group.note_map.iter().map(|(c, n)| (c.0.clone(), *n)).collect();
            edit_plan_dsp::request::mapped_notes(&notes(song, track), &hits, &hand, span)
        }
        None => Vec::new(),
    };
    let bars = bars_over(song, group, span);
    let zones = group
        .zones
        .iter()
        .filter(|z| z.holds() && z.end > span.0 && z.start < span.1)
        .map(|z| editing::plan::Zone {
            start: z.start,
            end: z.end,
            kind: match z.kind {
                ZoneKind::Fill | ZoneKind::Grid => editing::plan::ZoneKind::Fill,
                ZoneKind::Protect => editing::plan::ZoneKind::Exception,
            },
            grid: z.grid,
        })
        .collect();
    let request = editing::PlanRequest {
        hits,
        notes,
        beats: beats_of(song, &bars),
        bars,
        sections: song
            .sections
            .iter()
            .map(|s| editing::plan::Section {
                name: s.name.clone(),
                from: s.span.from,
                to: s.span.to,
            })
            .collect(),
        zones,
        settings: settings.clone(),
    };
    let preset = if group.preset.name == "drums" {
        edit_plan_dsp::preset::PlanPreset::drums()
    } else {
        edit_plan_dsp::preset::PlanPreset::plain()
    };
    let planned = edit_plan_dsp::plan::plan(&request, &preset);
    Ok((request, planned))
}

/// The next zone id of the group.
fn next_zone(group: &EditGroup) -> impl FnMut() -> ZoneId {
    let mut next = group.zones.iter().map(|z| z.id.0).max().unwrap_or(0);
    move || {
        next += 1;
        ZoneId(next)
    }
}

/// Every beat from `first` to `last` (seconds), through the tempo map:
/// where it starts, how long, which of its bar.
fn beats(song: &Song, (first, last): (f64, f64)) -> Vec<quantize_dsp::fills::Beat> {
    let at = |bar: i32, beat: i32| song.tempo.seconds_at_bar(BarPosition { bar, beat, fraction: 0.0 }).0;
    let start = song.tempo.bar_at(Seconds(first.max(0.0)));
    let (mut bar, mut beat) = (start.bar, start.beat);
    let mut out = Vec::new();
    loop {
        let from = at(bar, beat);
        let per_bar = i32::try_from(
            song.tempo
                .signature_at(Seconds(f64::midpoint(from, at(bar + 1, 1))))
                .numerator
                .max(1),
        )
        .unwrap_or(4);
        let (next_bar, next_beat) = if beat >= per_bar { (bar + 1, 1) } else { (bar, beat + 1) };
        let to = at(next_bar, next_beat);
        if from > last || to <= from || out.len() > 100_000 {
            break;
        }
        out.push(quantize_dsp::fills::Beat {
            start: from,
            length: to - from,
            in_bar: u32::try_from(beat - 1).unwrap_or(0),
        });
        (bar, beat) = (next_bar, next_beat);
    }
    out
}

/// The fills, found from the events where they were recorded and proposed
/// as found fill zones in `span` (old `ZONES_FIND`, `edit.rs:3324` and
/// `:1158` `find_fills`): the found ones there replaced, none laid over a
/// decided zone.
#[must_use]
pub fn find_zones(song: &Song, group: &EditGroup, span: Option<Span>) -> EditOutcome {
    let (from, to) = span.map_or((f64::NEG_INFINITY, f64::INFINITY), |s| (s.from, s.to));
    // A hit pushed a little ahead of a beat is that beat's.
    let ahead = |t: f64| {
        let (tempo, meter) = (song.tempo.tempo_at(Seconds(t)).max(1.0), song.tempo.signature_at(Seconds(t)));
        (t - 60.0 / tempo * meter.beat_length() / quantize_dsp::fills::SLOTS / 2.0).max(0.0)
    };
    let span = span.map(|s| Span {
        from: (ahead(s.from) - 1e-6).max(0.0),
        to: ahead(s.to) + 1e-6,
    });
    // Every one, `span` or none: the groove they leave is the song's.
    let hits: Vec<(quantize_dsp::fills::Bank, f64)> = group
        .events
        .iter()
        .map(|e| (quantize_dsp::fills::Bank::of(&group.preset, e.class.as_str()), e.at))
        .collect();
    let rules = if group.preset.name == "drums" {
        quantize_dsp::fills::FillRules::drums()
    } else {
        quantize_dsp::fills::FillRules::plain()
    };
    let found = match (hits.iter().map(|h| h.1).reduce(f64::min), hits.iter().map(|h| h.1).reduce(f64::max)) {
        (Some(first), Some(last)) => quantize_dsp::fills::fills(&hits, &beats(song, (first, last)), &rules),
        _ => Vec::new(),
    };
    let mut id = next_zone(group);
    let zones: Vec<Zone> = found
        .iter()
        .filter(|f| f.from < to && f.to > from)
        .map(|f| Zone {
            id: id(),
            start: ahead(f.from),
            end: ahead(f.to),
            kind: ZoneKind::Fill,
            origin: ZoneOrigin::Auto,
            note: f.why.join(", "),
            grid: None,
        })
        .collect();
    let mut outcome = EditOutcome::default();
    outcome.report.notes.push(format!("{} fills proposed", zones.len()));
    outcome.editing.push(EditingAction::ReplaceFoundZones {
        id: group.id,
        kind: ZoneKind::Fill,
        span,
        zones,
    });
    outcome
}

/// Grid zones over every stretch the written part writes on a triplet
/// grid (old `TRACK_GRID_FROM_MIDI`, `track_regions.rs:929`), proposed as
/// found grid zones in `span` on the finest grid each needs.
///
/// # Errors
///
/// No written part.
pub fn grid_from_notes(song: &Song, group: &EditGroup, span: Option<Span>) -> Result<EditOutcome, RequestError> {
    let (_, notes) = part(song, group)?;
    let times: Vec<f64> = notes
        .iter()
        .map(|n| n.time)
        .filter(|t| span.is_none_or(|s| s.contains(*t)))
        .collect();
    // A grid's lines counted on the tempo map's beats.
    let on = |t: f64, division: u32| {
        let step = 4.0 / f64::from(division.max(1));
        let beats = song.tempo.beats_at(Seconds(t)).0;
        let line = song.tempo.seconds_at(Beats(crate::lines::line_in_bar(song, step, beats))).0;
        let spacing = step * 60.0 / song.tempo.tempo_at(Seconds(t)).max(1.0);
        quantize_dsp::written::on_a_line(t - line, spacing)
    };
    let beat_at = |t: f64| {
        let at = song.tempo.bar_at(Seconds(t));
        let start = song.tempo.seconds_at_bar(BarPosition { fraction: 0.0, ..at }).0;
        let next = song.tempo.seconds_at_bar(BarPosition {
            beat: at.beat + 1,
            fraction: 0.0,
            ..at
        });
        ((next.0 - start).max(1e-6), start)
    };
    let mut id = next_zone(group);
    let zones: Vec<Zone> = quantize_dsp::written::triplet_stretches(&times, on, beat_at)
        .into_iter()
        .map(|(start, end, division)| Zone {
            id: id(),
            start,
            end,
            kind: ZoneKind::Grid,
            origin: ZoneOrigin::Auto,
            note: "from the written part".into(),
            grid: Some(division),
        })
        .collect();
    let mut outcome = EditOutcome::default();
    outcome.report.notes.push(format!("{} grid zones proposed", zones.len()));
    outcome.editing.push(EditingAction::ReplaceFoundZones {
        id: group.id,
        kind: ZoneKind::Grid,
        span,
        zones,
    });
    Ok(outcome)
}

/// The plan's decisions as an apply takes them.
#[must_use]
pub fn decisions(plan: &editing::plan::Plan) -> slip_dsp::solve::Edit {
    slip_dsp::solve::Edit {
        targets: plan.targets.clone(),
        remove: plan.remove.iter().cloned().collect(),
        delete: plan.delete.iter().cloned().collect(),
        rides: plan.rides.clone(),
    }
}

#[test]
fn planning_counts_the_whole_first_bar_after_a_meter_change() {
    use tempo_map::{TempoMap, TempoPoint, TimeSignature};
    let meter = TimeSignature::new(4, 4);
    let tempo = TempoMap::from_points(
        180.,
        meter,
        [
            TempoPoint::new(76., 142.5),
            TempoPoint {
                signature: Some(TimeSignature::new(7, 4)),
                ..TempoPoint::new(148.421052631579, 142.5)
            },
            TempoPoint {
                signature: Some(meter),
                ..TempoPoint::new(160.210526315789, 142.5)
            },
        ],
    );
    let song = Song { tempo, ..Song::default() };
    let group = EditGroup::new(editing::EditGroupId(1), "Drums", edit_classes_dsp::presets::drums());
    let bars = bars_over(&song, &group, (0., 170.));
    assert_eq!(bars[100].beats, 7);
    assert_eq!(bars[104].beats, 4);
    assert!(beats_of(&song, &bars).is_empty(), "every beat within each bar is even");
}
