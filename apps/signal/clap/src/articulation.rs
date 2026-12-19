//! Articulations from the timeline, as the patch selects them
//! (`docs/specs/clap-timeline-notes.md`, "Articulations").
//!
//! The timeline carries the MIDI that selects an articulation, exactly as
//! it would arrive, and (version 2) each note's typed articulation. The
//! sampler's document mode reads one thing per channel: the articulation
//! controller (CC58, the Cinematic Studio convention). So before a document
//! is annotated:
//!
//! - **Keyswitch notes** (the patch's `keyswitch.notes`, low notes that
//!   select instead of sounding) become the CC58 value that selects the
//!   same thing, at the same place, and leave the notes: a keyswitch never
//!   joins a legato line.
//! - **A typed articulation** (`staccato`) becomes the CC58 value the patch
//!   maps to that articulation, at the note's start, and the value in force
//!   before comes back at its end: the note plays it, the line around it
//!   plays what it did.
//!
//! A patch with no CC58 map keeps its keyswitch notes (the engine applies
//! them as they're played) and ignores typed articulations it can't select.

use sampler_bank::{DocCc, TrackDocument};
use sampler_dsp::spec::{KeyswitchSpec, LibrarySpec};

/// The articulation controller document mode reads.
const ARTICULATION_CC: u8 = 58;

/// A note of the document with its typed articulation (its index in
/// [`TrackDocument::notes`], the name).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Typed {
    pub note: usize,
    pub name: String,
}

/// The first value of a CC58 range string (`"21-25"` → 21).
fn range_start(range: &str) -> Option<u8> {
    range.split('-').next()?.trim().parse().ok()
}

/// The CC58 value whose function is `value` exactly (a keyswitch note's
/// value, `"Spiccato"` or `"Leg+@legato-expressive"`), else the one whose
/// articulation is `value`'s.
fn cc58_for_value(keyswitch: &KeyswitchSpec, value: &str) -> Option<u8> {
    let target = |function: &str| {
        function
            .split('+')
            .map(str::trim)
            .find(|t| !t.is_empty() && !t.starts_with('@'))
            .map(str::to_owned)
    };
    let mut ranges: Vec<(u8, &String)> = keyswitch
        .cc58_map
        .iter()
        .filter_map(|(range, function)| Some((range_start(range)?, function)))
        .collect();
    ranges.sort_by_key(|(start, _)| *start);
    ranges
        .iter()
        .find(|(_, function)| function.trim() == value.trim())
        .or_else(|| {
            let wanted = target(value)?;
            ranges
                .iter()
                .find(|(_, function)| target(function).is_some_and(|t| t.eq_ignore_ascii_case(&wanted)))
        })
        .map(|(start, _)| *start)
}

/// The CC58 value that selects the articulation named `name` (a typed
/// articulation: `staccato`, `legato`…): the patch's articulation whose id,
/// label or alias is it (any case), and the range whose articulation is
/// that one.
fn cc58_for_name(spec: &LibrarySpec, keyswitch: &KeyswitchSpec, name: &str) -> Option<u8> {
    let named =
        |candidate: &str| candidate.eq_ignore_ascii_case(name) || candidate.to_ascii_lowercase().starts_with(&name.to_ascii_lowercase());
    let articulation = spec
        .articulations
        .iter()
        .find(|a| named(&a.id) || named(&a.label) || a.aliases.iter().any(|alias| named(alias)))?;
    [&articulation.id, &articulation.label]
        .into_iter()
        .find_map(|which| cc58_for_value(keyswitch, which))
}

/// The CC58 value in force on `channel` at `qn` in `ccs` (the last at or
/// before it).
fn in_force(ccs: &[DocCc], channel: u8, qn: f64) -> Option<u8> {
    ccs.iter()
        .filter(|cc| cc.chan == channel && cc.cc == ARTICULATION_CC && cc.qn <= qn)
        .last()
        .map(|cc| cc.val)
}

/// `document` with its keyswitch notes and typed articulations turned into
/// the CC58 values `spec` selects them by.
#[must_use]
pub fn resolve(document: &TrackDocument, typed: &[Typed], spec: &LibrarySpec) -> TrackDocument {
    let Some(keyswitch) = spec.keyswitch.as_ref().filter(|ks| !ks.cc58_map.is_empty()) else {
        return document.clone();
    };
    let keys: Vec<(u8, &sampler_dsp::spec::KeyswitchNote)> = keyswitch
        .notes
        .iter()
        .filter_map(|note| Some((sampler_dsp::midi::note_name_to_midi(&note.note).ok()?, note)))
        .collect();
    let mut ccs = document.ccs.clone();
    let mut notes = Vec::with_capacity(document.notes.len());
    let mut kept_index = vec![None; document.notes.len()];
    for (index, note) in document.notes.iter().enumerate() {
        let switch = keys
            .iter()
            .find(|(key, _)| *key == note.pitch)
            .and_then(|(_, ks)| ks.value_for(note.vel));
        // Its value exactly, else the articulation it names (by id, label or
        // alias) as the CC58 map names it.
        let selects = |value: &str| {
            cc58_for_value(keyswitch, value).or_else(|| {
                let articulation = value.split('+').map(str::trim).find(|t| !t.is_empty() && !t.starts_with('@'))?;
                cc58_for_name(spec, keyswitch, articulation)
            })
        };
        match switch.and_then(selects) {
            Some(val) => ccs.push(DocCc {
                qn: note.start_qn,
                chan: note.chan,
                cc: ARTICULATION_CC,
                val,
            }),
            None => {
                kept_index[index] = Some(notes.len());
                notes.push(*note);
            }
        }
    }
    ccs.sort_by(|a, b| a.qn.total_cmp(&b.qn));
    // Typed articulations over what the MIDI selects: on at the note's
    // start, what was in force back at its end.
    let before = ccs.clone();
    for typed in typed {
        let Some(note) = kept_index.get(typed.note).copied().flatten().and_then(|i| notes.get(i)) else {
            continue;
        };
        let Some(val) = cc58_for_name(spec, keyswitch, &typed.name) else {
            continue;
        };
        let previous = in_force(&before, note.chan, note.start_qn).unwrap_or(0);
        ccs.push(DocCc {
            qn: note.start_qn,
            chan: note.chan,
            cc: ARTICULATION_CC,
            val,
        });
        if previous != val {
            // Back before the line's next note (which may start before this
            // one ends: legato), or at its end.
            let next = notes
                .iter()
                .filter(|n| n.chan == note.chan && n.start_qn > note.start_qn)
                .map(|n| n.start_qn)
                .fold(f64::INFINITY, f64::min);
            ccs.push(DocCc {
                qn: note.end_qn.min(next),
                chan: note.chan,
                cc: ARTICULATION_CC,
                val: previous,
            });
        }
    }
    // Stable: on a shared place, the one pushed later (a note's own) wins.
    ccs.sort_by(|a, b| a.qn.total_cmp(&b.qn));
    TrackDocument {
        notes,
        ccs,
        ..document.clone()
    }
}
