//! A track's MIDI effects printed into its items: each item holds the notes
//! the effects play for it, and the effects are turned off, so the track
//! sounds as it did.
//!
//! The effects run as they do while the song plays (`note_effects_dsp::print`,
//! the same cores over the same tempo), over all the track's notes at once:
//! an arpeggio held across two items is one arpeggio. They are the track's,
//! so all of its MIDI is printed whichever items were named; what doesn't
//! play (muted, or a lane that isn't chosen) is printed on its own.
//!
//! An item keeps places in ticks, 960 to a quarter note: a note is printed
//! to the nearest. Notes cut off by an item's edges aren't heard, so they
//! aren't kept.

use std::collections::BTreeMap;

use effect_chains::{EffectsAction, Owner};
use item::{Item, ItemAction};
use item_editing::{ArrangeError, Edited, On, Outcome, plays, reached};
use midi_item::{Body, MidiItem, Note, NoteId, TICKS_PER_QUARTER};
use note_effects::NoteEffect;
use note_effects_dsp::print::{self, Note as Played, print};
use note_effects_dsp::{Core, Span, Values};
use parameters::{Holder, Normalized};
use project::{ProjectAction, ProjectState};
use signal::{Block, BlockKind, ChainAction};
use tempo_map::TempoMap;
use time::{Beats, Seconds};
use track::TrackId;

/// Frames to a second the effects are run at: finer than an item's ticks at
/// any tempo below 3000.
const HZ: f64 = 48_000.0;
/// How long echoes play out after the last item, seconds.
const TAIL: f64 = 30.0;
/// The most frames counted as one tempo while it changes.
const PART: u32 = 16;
/// Two counts of quarter notes as near as this are one.
const SAME: f64 = 1e-7;

/// One of the track's MIDI effects that play: its layer in the chain, and
/// its block.
type Running<'a> = (&'a str, &'a Block);

/// The MIDI effects of the tracks `on` reaches, printed into their items.
pub(crate) fn print_effects(project: &ProjectState, on: &On) -> Result<Outcome, ArrangeError> {
    let mut tracks: Vec<TrackId> = Vec::new();
    for item in reached(project, on)?.iter().filter(|item| item.kind == midi_item::KIND) {
        if !tracks.contains(&item.track) {
            tracks.push(item.track);
        }
    }
    let mut edited = Edited::new(project);
    for track in tracks {
        let running = running(project, track);
        if let Some((_, block)) = running.iter().find(|(_, block)| is_automated(project, block)) {
            let name = effect_of(block).map_or("an effect", NoteEffect::title);
            return Err(cant(&format!(
                "{name} is automated, and that can't be printed: remove its automation first"
            )));
        }
        if running.is_empty() {
            continue;
        }
        print_track(project, track, &running, &mut edited)?;
        edited.carried.extend(running.into_iter().map(|(layer, block)| {
            ProjectAction::Effects(EffectsAction {
                owner: Owner::Track(track),
                action: ChainAction::BypassBlock {
                    layer: layer.to_owned(),
                    block: block.id.clone(),
                    bypass: true,
                },
            })
        }));
    }
    if edited.carried.is_empty() {
        return Err(cant("no MIDI effect plays on these tracks"));
    }
    Ok(edited.outcome())
}

fn print_track(project: &ProjectState, track: TrackId, running: &[Running<'_>], to: &mut Edited) -> Result<(), ArrangeError> {
    let items = project.items.on(track).filter(|item| item.kind == midi_item::KIND);
    let (heard, quiet): (Vec<&Item>, Vec<&Item>) = items.partition(|item| !item.muted && plays(project, item));
    let alone = quiet.iter().map(std::slice::from_ref);
    for together in std::iter::once(heard.as_slice()).chain(alone).filter(|items| !items.is_empty()) {
        let sources = together
            .iter()
            .map(|item| Source::of(project, item))
            .collect::<Result<Vec<_>, _>>()?;
        for (source, notes) in sources.iter().zip(play(&project.tempo, &sources, running)) {
            source.write(&notes, to)?;
        }
    }
    Ok(())
}

fn cant(why: &str) -> ArrangeError {
    ArrangeError::NothingToDo { why: why.into() }
}

/// The MIDI effects of `track` that play, in the order its notes go through
/// them.
fn running(project: &ProjectState, track: TrackId) -> Vec<Running<'_>> {
    let Some(chain) = project.effects.chain(Owner::Track(track)) else {
        return Vec::new();
    };
    let blocks = chain
        .lanes
        .iter()
        .flat_map(|layer| layer.blocks.iter().map(move |block| (layer, block)));
    blocks
        .filter(|(layer, block)| effect_of(block).is_some() && block.wet > 0.0 && !chain.is_block_off(layer, block))
        .map(|(layer, block)| (layer.name.as_str(), block))
        .collect()
}

fn effect_of(block: &Block) -> Option<NoteEffect> {
    match &block.kind {
        BlockKind::Signal(name) => NoteEffect::named(name),
        BlockKind::Plugin(_) => None,
    }
}

fn is_automated(project: &ProjectState, block: &Block) -> bool {
    let Ok(slot) = block.id.parse::<u64>() else { return false };
    let rides = |envelope: &automation::Envelope| envelope.target.holder == Holder::Slot(slot) && !envelope.points.is_empty();
    project.automation.envelopes().iter().any(rides)
}

/// The effect of `block`, set as the block has it: a numbered value is from
/// 0 to 1, a named one as it is.
fn core_of(block: &Block) -> Option<Core> {
    let effect = effect_of(block)?;
    let parameters = effect.parameters();
    let mut values = Values::of(effect);
    for (key, value) in &block.params {
        if let Some(at) = effect.position(key) {
            values.set(at, *value);
        } else if let Some((at, parameter)) = key.parse().ok().and_then(|at: usize| Some((at, parameters.get(at)?))) {
            values.set(at, parameter.plain(Normalized::new(*value)));
        }
    }
    Some(Core::new(effect, values, HZ))
}

fn frame_at(seconds: f64) -> u64 {
    (seconds.max(0.0) * HZ).round() as u64
}

/// One item to print: the notes it plays, and its place.
struct Source<'a> {
    item: &'a Item,
    content: MidiItem,
    tempo: &'a TempoMap,
    placed: timebase::Placed,
}

impl<'a> Source<'a> {
    fn of(project: &'a ProjectState, item: &'a Item) -> Result<Source<'a>, ArrangeError> {
        if item.locked {
            return Err(cant("one of the track's MIDI items is locked"));
        }
        if item.reversed || item.ruler != timebase::Ruler::Project {
            return Err(cant("one of the track's MIDI items plays backwards, or not in the song's beats"));
        }
        if project.compings.get(project::lanes::Owner::Item(item.id)).is_some() {
            return Err(cant("one of the track's MIDI items has takes: keep one of them first"));
        }
        let content = MidiItem::of(item).ok_or_else(|| cant("one of the track's MIDI items can't be read"))?;
        Ok(Source {
            item,
            content,
            tempo: &project.tempo,
            placed: item.placed(timebase::Timebase::Time),
        })
    }

    /// The frame its content's tick `at` plays on.
    fn frame_of(&self, at: i64) -> u64 {
        let beats = Beats(at as f64 / TICKS_PER_QUARTER as f64);
        let seconds = self.placed.time_of_content_beats(self.tempo, beats);
        frame_at(seconds.map_or(0.0, |at| at.0))
    }

    /// The tick of its content that plays at `frame`.
    fn tick_at(&self, frame: u64) -> i64 {
        let beats = self.placed.content_beats_at(self.tempo, Seconds(frame as f64 / HZ));
        (beats.map_or(0.0, |beats| beats.0) * TICKS_PER_QUARTER as f64).round() as i64
    }

    fn start(&self) -> u64 {
        frame_at(self.item.position)
    }

    fn end(&self) -> u64 {
        frame_at(self.item.end())
    }

    /// How long its content is before it starts again, in ticks: None for
    /// an item that plays it once.
    fn lap(&self) -> Option<i64> {
        let content = &self.content;
        let lap = if content.length > 0 { content.length } else { content.end() };
        (self.item.loop_source && lap > 0).then_some(lap)
    }

    /// Where each time round its content starts, in ticks.
    fn rounds(&self) -> Vec<i64> {
        let Some(lap) = self.lap() else { return vec![0] };
        let last = self.tick_at(self.end());
        (0..).map(|n| n * lap).take_while(|from| *from == 0 || *from < last).collect()
    }

    /// The notes it plays, on the song's frames: those that start in it, to
    /// its end.
    fn notes(&self) -> Vec<Played> {
        let (start, end) = (self.start(), self.end());
        let lap = self.lap().unwrap_or(i64::MAX);
        let mut notes = Vec::new();
        for from in self.rounds() {
            for note in self.content.notes.values().filter(|note| !note.muted && note.start < lap) {
                let at = self.frame_of(from + note.start);
                if (start..end).contains(&at) {
                    notes.push(Played {
                        start: at,
                        end: self.frame_of(from + note.end().min(lap)).clamp(at + 1, end.max(at + 1)),
                        channel: note.channel,
                        key: note.pitch,
                        velocity: note.velocity,
                        turn: None,
                    });
                }
            }
        }
        notes
    }

    /// `notes` in the item in place of its own: one that comes out as it
    /// went in is the note it was, with how it's written. Everything else in
    /// it stays, a looped one's as often as it was heard; the item ends
    /// after its last note.
    fn write(&self, notes: &[Played], to: &mut Edited) -> Result<(), ArrangeError> {
        let mut content = self.unrolled();
        let mut before = std::mem::take(&mut content.notes);
        let muted: BTreeMap<NoteId, Note> = before
            .iter()
            .filter(|(_, note)| note.muted)
            .map(|(id, note)| (*id, *note))
            .collect();
        before.retain(|_, note| !note.muted);
        let mut fresh = before.keys().chain(muted.keys()).map(|id| id.0).max().unwrap_or(0);
        content.notes = muted;
        for played in notes {
            let start = self.tick_at(played.start).max(0);
            let length = (self.tick_at(played.end) - start).max(1);
            let is_it = |note: &Note| {
                (note.pitch, note.channel, note.velocity) == (played.key, played.channel, played.velocity)
                    && note.start.abs_diff(start) <= 1
                    && note.length.abs_diff(length) <= 2
            };
            let same = before.iter().find(|(_, note)| is_it(note)).map(|(id, _)| *id);
            let (id, note) = match same.and_then(|id| before.remove_entry(&id)) {
                Some(same) => same,
                None => {
                    fresh += 1;
                    let note = Note {
                        channel: played.channel,
                        ..Note::new(start, length, played.key, played.velocity)
                    };
                    (NoteId(fresh), note)
                }
            };
            content.notes.insert(id, note);
        }
        let MidiItem {
            notes: there,
            events,
            notation,
            ..
        } = &mut content;
        notation.retain(|id, _| there.contains_key(id));
        events.retain(|_, event| !matches!(event.body, Body::Expression { note, .. } if !there.contains_key(&note)));
        let id = self.item.id;
        let last = notes.iter().map(|note| note.end).max().unwrap_or(0);
        if self.item.loop_source {
            to.make(ItemAction::SetLoopSource { id, looped: false })?;
            content.length = self.tick_at(self.end().max(last));
        } else if content.length > 0 {
            content.length = content.length.max(content.end());
        }
        // Its notes are its own now, whatever it shared them with.
        let mut data = content.write_into(&self.item.data);
        data.remove(midi_item::POOL);
        to.make(ItemAction::SetItemData { id, data })?;
        if last > self.end() {
            to.make(ItemAction::TrimItem {
                id,
                start: self.item.position,
                end: last as f64 / HZ,
            })?;
        }
        Ok(())
    }

    /// Its content as often as it's heard, one after the other.
    fn unrolled(&self) -> MidiItem {
        let mut content = self.content.clone();
        let Some(lap) = self.lap() else { return content };
        let next = |ids: Option<u64>| ids.unwrap_or(0) + 1;
        let mut note = next(content.notes.keys().map(|id| id.0).max());
        let mut event = next(content.events.keys().map(|id| id.0).max());
        // What is past the lap was never heard.
        content.notes.retain(|_, note| note.start < lap);
        content.events.retain(|_, event| event.at < lap);
        for from in self.rounds().into_iter().skip(1) {
            let mut ids: BTreeMap<NoteId, NoteId> = BTreeMap::new();
            for (id, old) in self.content.notes.iter().filter(|(_, note)| note.start < lap) {
                ids.insert(*id, NoteId(note));
                content.notes.insert(
                    NoteId(note),
                    Note {
                        start: old.start + from,
                        ..*old
                    },
                );
                if let Some(written) = self.content.notation.get(id) {
                    content.notation.insert(NoteId(note), written.clone());
                }
                note += 1;
            }
            for old in self.content.events.values().filter(|event| event.at < lap) {
                let mut copy = old.clone();
                copy.at += from;
                if let Body::Expression { note, .. } = &mut copy.body
                    && let Some(id) = ids.get(note)
                {
                    *note = *id;
                }
                content.events.insert(midi_item::EventId(event), copy);
                event += 1;
            }
        }
        content
    }
}

/// What `running` plays for `sources` played together: each its own, the
/// notes that start in it (the last begun, where two do) or after it.
fn play(tempo: &TempoMap, sources: &[Source<'_>], running: &[Running<'_>]) -> Vec<Vec<Played>> {
    let mut chain: Vec<Core> = running.iter().filter_map(|(_, block)| core_of(block)).collect();
    let mut notes: Vec<Played> = sources.iter().flat_map(Source::notes).collect();
    notes.sort_by_key(|note| note.start);
    let from = sources.iter().map(Source::start).min().unwrap_or(0);
    let to = sources.iter().map(Source::end).max().unwrap_or(0);
    let range = (from, to, (TAIL * HZ) as u64);
    let out: Vec<print::Note> = print(&mut chain, &notes, range, |at, frames, spans| counted(tempo, at, frames, spans));
    let mut each: Vec<Vec<Played>> = sources.iter().map(|_| Vec::new()).collect();
    for note in out {
        let begun = sources.iter().enumerate().filter(|(_, source)| source.start() <= note.start);
        let its = begun.max_by_key(|(_, source)| source.start()).map_or(0, |(n, _)| n);
        each[its].push(note);
    }
    each
}

/// `frames` of the song from `at`, counted in quarter notes: at once where
/// the tempo is steady, else in short parts.
fn counted(tempo: &TempoMap, at: u64, frames: u32, spans: &mut Vec<Span>) {
    let quarter = |frame: f64| tempo.beats_at(Seconds(frame / HZ)).0;
    let span = |offset: u32, frames: u32| {
        let first = (at + u64::from(offset)) as f64;
        let start = quarter(first);
        Span {
            offset,
            frames,
            quarter: start,
            per_frame: (quarter(first + f64::from(frames)) - start) / f64::from(frames),
            playing: true,
        }
    };
    if frames == 0 {
        return;
    }
    let whole = span(0, frames);
    let half = f64::from(frames) / 2.0;
    if (whole.quarter + whole.per_frame * half - quarter(at as f64 + half)).abs() < SAME {
        spans.push(whole);
        return;
    }
    let mut offset = 0;
    while offset < frames {
        let part = PART.min(frames - offset);
        spans.push(span(offset, part));
        offset += part;
    }
}

#[cfg(test)]
mod tests;
