//! Articulations from the timeline, as the patch selects them
//! (`docs/specs/clap-timeline-notes.md`, "Articulations").
//!
//! The timeline carries the MIDI that selects an articulation, exactly as
//! it would arrive, and (version 2) each note's typed articulation. The
//! sampler's document mode reads one thing per channel: the patch's
//! articulation controller. That's CC58 (the Cinematic Studio convention,
//! `keyswitch.cc58_map`), or, for a patch whose `selector` is `uacc`, the
//! UACC code on its selector CC (CC32 unless the patch says), each
//! articulation's code its own `uacc` or the published table's. So before a
//! document is annotated:
//!
//! - **Keyswitch notes** (the patch's `keyswitch.notes`, low notes that
//!   select instead of sounding) become the controller value that selects
//!   the same thing, at the same place, and leave the notes: a keyswitch
//!   never joins a legato line.
//! - **A typed articulation** (`staccato`) becomes the controller value the
//!   patch selects that articulation by, at the note's start, and the value
//!   in force before comes back at its end: the note plays it, the line
//!   around it plays what it did.
//!
//! A patch with neither keeps its keyswitch notes (the engine applies them
//! as they're played) and ignores typed articulations it can't select.

use sampler_bank::{DocCc, TrackDocument};
use sampler_dsp::spec::{ArticulationKind, ArticulationSpec, KeyswitchSpec, LatchedCcSelector, LibrarySpec};

/// The CC58 convention's articulation controller.
const ARTICULATION_CC: u8 = 58;

/// How a patch selects its articulations: the controller, and its values.
enum Selector<'a> {
    /// CC58, by the ranges of the keyswitch's map.
    Cc58(&'a KeyswitchSpec),
    /// A UACC code on the selector's controller.
    Uacc(LatchedCcSelector),
}

impl Selector<'_> {
    fn of(spec: &LibrarySpec) -> Option<Selector<'_>> {
        // The selector, when the patch names one, is what the engine reads
        // (`sampler_bank::document`): CC58 is then just a controller.
        if let Some(selector) = spec.latched_cc_selector() {
            return Some(Selector::Uacc(selector));
        }
        spec.keyswitch.as_ref().filter(|ks| !ks.cc58_map.is_empty()).map(Selector::Cc58)
    }

    fn cc(&self) -> u8 {
        match self {
            Selector::Cc58(_) => ARTICULATION_CC,
            Selector::Uacc(selector) => selector.cc,
        }
    }

    /// The value that selects what a keyswitch note's `value` names: its
    /// value exactly, else the articulation it names (by id, label or
    /// alias).
    fn for_value(&self, spec: &LibrarySpec, value: &str) -> Option<u8> {
        let articulation = || value.split('+').map(str::trim).find(|t| !t.is_empty() && !t.starts_with('@'));
        match self {
            Selector::Cc58(keyswitch) => cc58_for_value(keyswitch, value).or_else(|| cc58_for_name(spec, keyswitch, articulation()?)),
            Selector::Uacc(_) => self.for_name(spec, articulation()?),
        }
    }

    /// The value that selects the articulation named `name` (a typed one).
    fn for_name(&self, spec: &LibrarySpec, name: &str) -> Option<u8> {
        match self {
            Selector::Cc58(keyswitch) => cc58_for_name(spec, keyswitch, name),
            Selector::Uacc(selector) => code_of(selector, named(spec, name)?),
        }
    }

    /// What's in force before any value is sent: CC58's 0, or the code of
    /// the long articulation a UACC patch starts on (an unknown code
    /// selects nothing, so 0 wouldn't take a typed one back).
    fn at_rest(&self, spec: &LibrarySpec) -> u8 {
        match self {
            Selector::Cc58(_) => 0,
            Selector::Uacc(selector) => spec
                .articulations
                .iter()
                .filter(|a| a.kind == ArticulationKind::Sustain)
                .find_map(|a| code_of(selector, a))
                .unwrap_or(0),
        }
    }
}

/// The controller that selects the patch's articulations, and what's in
/// force on it before any value is sent.
#[must_use]
pub fn selector_at_rest(spec: &LibrarySpec) -> (u8, u8) {
    Selector::of(spec).map_or((ARTICULATION_CC, 0), |selector| (selector.cc(), selector.at_rest(spec)))
}

/// The patch's articulation whose id, label or alias is `name` (any case),
/// or starts with it.
fn named<'a>(spec: &'a LibrarySpec, name: &str) -> Option<&'a ArticulationSpec> {
    let named =
        |candidate: &str| candidate.eq_ignore_ascii_case(name) || candidate.to_ascii_lowercase().starts_with(&name.to_ascii_lowercase());
    spec.articulations
        .iter()
        .find(|a| named(&a.id) || named(&a.label) || a.aliases.iter().any(|alias| named(alias)))
}

/// The UACC code that selects `articulation`.
fn code_of(selector: &LatchedCcSelector, articulation: &ArticulationSpec) -> Option<u8> {
    selector.map.iter().find(|(_, id)| *id == articulation.id).map(|(code, _)| *code)
}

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
    let articulation = named(spec, name)?;
    [&articulation.id, &articulation.label]
        .into_iter()
        .find_map(|which| cc58_for_value(keyswitch, which))
}

/// The value of controller `controller` in force on `channel` at `qn` in
/// `ccs` (the last at or before it).
fn in_force(ccs: &[DocCc], controller: u8, channel: u8, qn: f64) -> Option<u8> {
    ccs.iter()
        .rev()
        .find(|cc| cc.chan == channel && cc.cc == controller && cc.qn <= qn)
        .map(|cc| cc.val)
}

/// `document` with its keyswitch notes and typed articulations turned into
/// the controller values `spec` selects them by.
#[must_use]
pub fn resolve(document: &TrackDocument, typed: &[Typed], spec: &LibrarySpec) -> TrackDocument {
    let Some(selector) = Selector::of(spec) else {
        return document.clone();
    };
    let controller = selector.cc();
    let keys: Vec<(u8, &sampler_dsp::spec::KeyswitchNote)> = spec
        .keyswitch
        .iter()
        .flat_map(|keyswitch| &keyswitch.notes)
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
        match switch.and_then(|value| selector.for_value(spec, value)) {
            Some(val) => ccs.push(DocCc {
                qn: note.start_qn,
                chan: note.chan,
                cc: controller,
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
        let Some(val) = selector.for_name(spec, &typed.name) else {
            continue;
        };
        let previous = in_force(&before, controller, note.chan, note.start_qn).unwrap_or_else(|| selector.at_rest(spec));
        ccs.push(DocCc {
            qn: note.start_qn,
            chan: note.chan,
            cc: controller,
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
                cc: controller,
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
