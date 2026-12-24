//! Articulations from the timeline, as the patch selects them: keyswitch
//! notes become the CC58 that selects the same, and leave the notes; a
//! typed articulation (version 2) selects its articulation for its note
//! alone; the annotation then plays that note as what it selects.

use sampler_bank::{DocCc, DocNote, TrackDocument, annotate};
use sampler_dsp::spec::LibrarySpec;

use crate::articulation::{Typed, resolve};

fn spec() -> LibrarySpec {
    LibrarySpec::from_styx(
        r#"name Switching
articulations (
    { id Sus,  label Sustain,  kind @Sustain, rr 1 }
    { id Leg,  label Legato,   kind @Legato,  rr 1, directional true }
    { id Stac, label Staccato, kind @Short,   rr 1, aliases (stacc) }
)
legato_engine { expressive { zones ( {vel_range (0 127), label fast, delay_ms 100} ) } }
keyswitch {
    cc58_map {
        0-5   "Sustain"
        21-25 Staccato
    }
    notes (
        { note C0, label Shorts, vel_map { "0-127" Stac } }
    )
}
"#,
    )
    .expect("the spec reads")
}

fn note(start_qn: f64, end_qn: f64, pitch: u8) -> DocNote {
    DocNote {
        start_qn,
        end_qn,
        chan: 0,
        pitch,
        vel: 100,
    }
}

/// A legato line with a keyswitch (C0 = 12) under its third note.
fn line() -> TrackDocument {
    TrackDocument {
        notes: vec![
            note(0.0, 1.05, 60),
            note(1.0, 2.05, 62),
            note(2.0, 2.1, 12),
            note(2.0, 3.05, 64),
            note(3.0, 4.0, 65),
        ],
        ccs: vec![DocCc {
            qn: 0.0,
            chan: 0,
            cc: 58,
            val: 0,
        }],
        ..TrackDocument::default()
    }
}

fn cc58(doc: &TrackDocument) -> Vec<(f64, u8)> {
    doc.ccs.iter().filter(|cc| cc.cc == 58).map(|cc| (cc.qn, cc.val)).collect()
}

#[test]
fn a_keyswitch_note_becomes_the_cc58_that_selects_the_same_and_leaves_the_line() {
    let resolved = resolve(&line(), &[], &spec());
    let pitches: Vec<u8> = resolved.notes.iter().map(|n| n.pitch).collect();
    assert_eq!(pitches, [60, 62, 64, 65], "the keyswitch is no note");
    assert_eq!(cc58(&resolved), [(0.0, 0), (2.0, 21)], "Stac's CC58 where it was struck");
}

#[test]
fn a_typed_articulation_selects_its_articulation_for_its_note_alone() {
    let mut doc = line();
    doc.notes.remove(2); // no keyswitch: the MIDI selects sustain throughout
    // The second note is typed staccato (an alias of Stac's label).
    let resolved = resolve(
        &doc,
        &[Typed {
            note: 1,
            name: "staccato".into(),
        }],
        &spec(),
    );
    assert_eq!(
        cc58(&resolved),
        [(0.0, 0), (1.0, 21), (2.0, 0)],
        "on at its start, back before the line's next note"
    );
    let schedule = annotate(&resolved, &spec(), 48_000);
    assert_eq!(schedule.short_count, 1, "the typed note plays as a short");
    let plain = annotate(&doc, &spec(), 48_000);
    assert_eq!(plain.short_count, 0);
    assert!(schedule.legato_count < plain.legato_count, "a short breaks the legato line");
    // A name the patch can't select is left alone.
    assert_eq!(
        resolve(
            &doc,
            &[Typed {
                note: 1,
                name: "col legno".into()
            }],
            &spec()
        )
        .ccs,
        doc.ccs
    );
}

/// The same patch selecting by UACC on CC32: codes its own (`uacc`), no
/// CC58 map.
fn uacc_spec() -> LibrarySpec {
    LibrarySpec::from_styx(
        r#"name Switching
selector uacc
articulations (
    { id Sus,  label Sustain,  kind @Sustain, rr 1, uacc 1 }
    { id Leg,  label Legato,   kind @Legato,  rr 1, directional true }
    { id Stac, label Staccato, kind @Short,   rr 1, aliases (stacc), uacc 40 }
)
legato_engine { expressive { zones ( {vel_range (0 127), label fast, delay_ms 100} ) } }
keyswitch {
    notes (
        { note C0, label Shorts, vel_map { "0-127" Stac } }
    )
}
"#,
    )
    .expect("the spec reads")
}

fn cc32(doc: &TrackDocument) -> Vec<(f64, u8)> {
    doc.ccs.iter().filter(|cc| cc.cc == 32).map(|cc| (cc.qn, cc.val)).collect()
}

#[test]
fn a_uacc_patch_gets_the_uacc_code_on_cc32() {
    let mut doc = line();
    doc.ccs.clear();
    // The keyswitch note selects Stac's code where it was struck.
    let resolved = resolve(&doc, &[], &uacc_spec());
    assert_eq!(resolved.notes.iter().map(|n| n.pitch).collect::<Vec<u8>>(), [60, 62, 64, 65]);
    assert_eq!(cc32(&resolved), [(2.0, 40)]);
    assert!(cc58(&resolved).is_empty(), "no CC58 for a UACC patch");
    // A typed staccato: its code at its start, the sustain's back before
    // the next note (nothing was sent before it: the patch's long one).
    doc.notes.remove(2);
    let typed = resolve(
        &doc,
        &[Typed {
            note: 1,
            name: "staccato".into(),
        }],
        &uacc_spec(),
    );
    assert_eq!(cc32(&typed), [(1.0, 40), (2.0, 1)]);
    assert_eq!(
        annotate(&typed, &uacc_spec(), 48_000).short_count,
        1,
        "the typed note plays as a short"
    );
    assert_eq!(annotate(&doc, &uacc_spec(), 48_000).short_count, 0);
}
