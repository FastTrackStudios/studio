
//! The old `DRUMS_PLAN` tests (`engine-edit/src/drum_plan.rs:571` at
//! `6985ad98f`), their expectations unchanged.

use std::collections::{BTreeMap, HashMap};

use editing::PlanRequest;
use editing::plan::{BarLine, Doubt, Heard, Lean, Plan, Planned, PlayedEvent, Reason, Section, Settings};

use super::*;
use crate::note_map::WrittenNote;

fn hit(id: &str, class: &str, time: f64) -> Detected {
    Detected {
        id: id.to_owned(),
        class: class.to_owned(),
        time,
        peak_db: -20.0,
        from_key: true,
        from_signal: false,
        ghost: false,
        bleed: false,
        pair: false,
        unsure: false,
        false_double: true,
    }
}

#[test]
fn a_hit_carries_its_take_and_flags() {
    let played = vec![
        hit("e5.kick.0001@-1500~420134", "Kick", 2.0),
        hit("x", "Kick", 9.0),
    ];
    let hits = played_in(&played, (1.98, 5.0));
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].take, "420134");
    assert_eq!(hits[0].heard, Heard::Key);
    assert_eq!(hits[0].flags, vec!["false-double".to_owned()]);
}

#[test]
fn a_span_is_its_sections_or_from_to() {
    let s = |n: &str, a: f64, b: f64| Section {
        name: n.into(),
        from: a,
        to: b,
    };
    let sections = vec![s("VS 1", 13.5, 61.5), s("CH 1", 73.5, 85.5)];
    assert_eq!(
        span_of(&sections, &["ch 1".into(), "VS 1".into()], None, None).unwrap(),
        (13.5, 85.5)
    );
    assert_eq!(
        span_of(&sections, &[], Some(1.0), None).unwrap(),
        (1.0, f64::INFINITY)
    );
    assert!(span_of(&sections, &["Bridge".into()], None, None).is_err());
}

#[test]
fn the_map_is_one_pitch_per_piece() {
    let n = |time: f64, pitch: u8| WrittenNote {
        time,
        pitch,
        velocity: 100,
    };
    // Kick on 24 (eight notes), a cymbal on 49 over four of them,
    // snare on 26.
    let mut notes = Vec::new();
    let mut hits = Vec::new();
    let played = |id: String, class: &str, time: f64| PlayedEvent {
        id,
        class: class.into(),
        take: String::new(),
        time,
        peak_db: -20.0,
        heard: Heard::Both,
        flags: Vec::new(),
    };
    for i in 0..8 {
        let t = 2.0 + f64::from(i) * 0.75;
        notes.push(n(t, 24));
        if i % 2 == 0 {
            notes.push(n(t, 49));
        }
        notes.push(n(t + 0.375, 26));
        hits.push(played(format!("k{i}"), "Kick", t + 0.01));
        hits.push(played(format!("s{i}"), "Snare", t + 0.385));
    }
    let mapped = mapped_notes(&notes, &hits, &HashMap::new(), (0.0, 100.0));
    assert_eq!(
        mapped.iter().filter(|m| m.class == "Kick").count(),
        8,
        "the cymbal is not a kick"
    );
    assert_eq!(mapped.iter().filter(|m| m.class == "Snare").count(), 8);
    let given = HashMap::from([("Snare".to_owned(), 24_u8)]);
    let mapped = mapped_notes(&notes, &hits, &given, (0.0, 100.0));
    assert!(mapped.iter().all(|m| m.class == "Snare") && mapped.len() == 8);
}

#[test]
fn bar_beat_is_the_owners_address() {
    assert_eq!(bar_beat((118, 4, 0.25)), "118.4.25");
    assert_eq!(bar_beat((150, 1, 0.0)), "150.1.00");
    assert_eq!(bar_beat((61, 1, 0.999)), "61.2.00");
}

#[test]
fn the_answer_is_compact_and_in_applys_shape() {
    let plan = Plan {
        hits: vec![
            Planned {
                id: "k".into(),
                target: 1.5,
                reason: Reason::Midi,
                confidence: 1.0,
            },
            Planned {
                id: "s".into(),
                target: 1.51,
                reason: Reason::Rides("k".into()),
                confidence: 0.9,
            },
        ],
        targets: BTreeMap::from([("k".to_owned(), 1.500_000_4)]),
        remove: vec![],
        delete: vec![],
        rides: BTreeMap::from([("s".to_owned(), "k".to_owned())]),
        doubts: vec![Doubt {
            id: "k".into(),
            class: "Kick".into(),
            time: 1.49,
            candidates: [1.5, 1.593_75],
            why: "two lines nearly as near".into(),
        }],
        leans: vec![Lean {
            bar: 1,
            half: 0,
            lean: -0.012,
            anchors: 2,
        }],
    };
    let request = PlanRequest {
        hits: vec![],
        notes: vec![],
        bars: vec![BarLine {
            bar: 1,
            at: 1.5,
            beats: 4,
            unit: 4,
            beat: 0.375,
        }],
        sections: vec![],
        zones: vec![],
        settings: Settings::default(),
    };
    let at = |t: f64| format!("{t:.2}");
    let out = compact(&plan, &request, &at, true, true);
    assert_eq!(out["reasons"]["rides"], 1);
    assert_eq!(out["doubts"][0]["to"][1], "1.59");
    assert_eq!(out["apply"]["targets"]["k"], 1.5);
    assert_eq!(out["apply"]["rides"]["s"], "k");
    assert_eq!(out["rows"]["reason"][1], "rides k");
    assert_eq!(out["leans"][0][1], -12.0);
    let lean = compact(&plan, &request, &at, false, false);
    assert!(lean.get("apply").is_none() && lean.get("rows").is_none());
}
