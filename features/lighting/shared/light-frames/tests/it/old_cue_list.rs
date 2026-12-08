//! The rewrite's cue-list evaluator (`show_cook::live::Lights`, the old
//! runtime's maths ported) playing Out of the Black's old cue list, against
//! what old Studio's engine put on the wire.

use light_frames::{Kinds, Tolerance, compare};
use show_cook::live::{Lights, Playing};
use time::SampleRate;

use crate::ootb;

#[test]
fn the_old_cue_list_on_the_rewrites_evaluator() {
    let text = ootb::song_text();
    let document: serde_json::Value = serde_json::from_str(&text).unwrap();
    let tempo = ootb::clock(&document);
    let mut list: light_show::CueList = serde_json::from_str(&text).unwrap();
    let unresolved = list.resolve_positions(&ootb::song_map(&document, &tempo));
    assert!(unresolved.is_empty(), "{unresolved:?}");
    let stage = ootb::stage(&document);
    let golden = ootb::golden();
    let kinds = Kinds::of_patch(&stage.table);
    let mut lights = Lights::build(&Playing {
        stage: stage.clone(),
        list: Some(&list),
        tempo: &tempo,
        rate: SampleRate::constant(48_000),
        hz: ootb::HZ,
        master: 1.0,
    });
    // Up to the song's first tempo change (audio 265.42 s) old Studio's
    // clock and the project's agree; after it old Studio held the effects
    // at the first tempo while the song slowed (the new model follows the
    // tempo map).
    let steady = ootb::steady_frames();
    let report = compare(&golden, 0..steady, &kinds, &Tolerance::exact(), |g, out| {
        out.copy_from_slice(lights.evaluate_at(g as u64, ootb::at(g), 0.0).universe(1).unwrap());
    });
    println!("before the first tempo change: {report}");
    let after = compare(&golden, steady..golden.frames.len(), &kinds, &Tolerance::exact(), |g, out| {
        out.copy_from_slice(lights.evaluate_at(g as u64, ootb::at(g), 0.0).universe(1).unwrap());
    });
    println!("after it: {after}");
}

/// `FRAMES=0,400 cargo test -p light-frames -- --ignored diagnose --nocapture`:
/// each differing channel of those golden frames, by fixture and attribute.
#[test]
#[ignore = "a diagnostic: prints, asserts nothing"]
fn diagnose() {
    let text = ootb::song_text();
    let document: serde_json::Value = serde_json::from_str(&text).unwrap();
    let tempo = ootb::clock(&document);
    let mut list: light_show::CueList = serde_json::from_str(&text).unwrap();
    list.resolve_positions(&ootb::song_map(&document, &tempo));
    let stage = ootb::stage(&document);
    let golden = ootb::golden();
    let mut names = std::collections::BTreeMap::new();
    for (chan, p) in stage.table.iter() {
        for (offset, attr) in &p.map.channels {
            for a in p.addresses() {
                names.insert(a.start_channel - 1 + offset, format!("chan {chan} {attr:?}"));
            }
        }
    }
    for slot in [
        "Primary",
        "Secondary",
        "Tertiary",
        "Accent",
        "White",
        "White 2",
        "Amber",
        "Deep Amber",
        "Red",
    ] {
        println!("colour {slot}: {:?}", stage.palettes.color(slot).map(|c| (c.red, c.green, c.blue)));
    }
    for cue in list.cues.iter().take(8) {
        println!("cue {:40} at {:?}", cue.name, cue.position());
    }
    let mut lights = Lights::build(&Playing {
        stage: stage.clone(),
        list: Some(&list),
        tempo: &tempo,
        rate: SampleRate::constant(48_000),
        hz: ootb::HZ,
        master: 1.0,
    });
    let frames: Vec<usize> = std::env::var("FRAMES")
        .unwrap_or_else(|_| "0".into())
        .split(',')
        .map(|f| f.parse().unwrap())
        .collect();
    for g in frames {
        let got = lights.evaluate_at(g as u64, ootb::at(g), 0.0).universe(1).unwrap().to_vec();
        let want = golden.universe(g, 1).unwrap();
        let at = ootb::at(g);
        println!(
            "golden frame {g}: project {:.3} s, beat {:.3}, bar {:?}",
            at.0,
            tempo.beats_at(at).0,
            tempo.bar_at(at)
        );
        if std::env::var("ALL").is_ok() {
            for c in 0..512 {
                if got[c] != 0 || want[c] != 0 {
                    println!(
                        "  all ch{:3} {:40} golden {:3} got {:3}",
                        c + 1,
                        names.get(&u16::try_from(c).unwrap()).cloned().unwrap_or_default(),
                        want[c],
                        got[c]
                    );
                }
            }
        }
        for c in 0..512 {
            if got[c] != want[c] {
                println!(
                    "  ch{:3} {:40} golden {:3} got {:3}",
                    c + 1,
                    names.get(&u16::try_from(c).unwrap()).cloned().unwrap_or_default(),
                    want[c],
                    got[c]
                );
            }
        }
    }
}

/// Per fixture and attribute: in how many golden frames it differs.
#[test]
#[ignore = "a diagnostic: prints, asserts nothing"]
fn diagnose_by_fixture() {
    let text = ootb::song_text();
    let document: serde_json::Value = serde_json::from_str(&text).unwrap();
    let tempo = ootb::clock(&document);
    let mut list: light_show::CueList = serde_json::from_str(&text).unwrap();
    list.resolve_positions(&ootb::song_map(&document, &tempo));
    let stage = ootb::stage(&document);
    let golden = ootb::golden();
    let mut names = std::collections::BTreeMap::new();
    for (chan, p) in stage.table.iter() {
        for (offset, attr) in &p.map.channels {
            for a in p.addresses() {
                names.insert(usize::from(a.start_channel - 1 + offset), format!("chan {chan:3} {attr:?}"));
            }
        }
    }
    let mut lights = Lights::build(&Playing {
        stage: stage.clone(),
        list: Some(&list),
        tempo: &tempo,
        rate: SampleRate::constant(48_000),
        hz: ootb::HZ,
        master: 1.0,
    });
    let mut off: std::collections::BTreeMap<String, (usize, usize, usize)> = std::collections::BTreeMap::new();
    for g in 0..golden.frames.len() {
        let got = lights.evaluate_at(g as u64, ootb::at(g), 0.0).universe(1).unwrap();
        let want = golden.universe(g, 1).unwrap();
        for c in 0..512 {
            if got[c] != want[c] {
                let e = off
                    .entry(names.get(&c).cloned().unwrap_or_else(|| format!("unpatched ch{}", c + 1)))
                    .or_insert((0, usize::MAX, 0));
                e.0 += 1;
                e.1 = e.1.min(g);
                e.2 = e.2.max(usize::from(got[c].abs_diff(want[c])));
            }
        }
    }
    for (name, (n, first, largest)) in off {
        println!("{name:44} {n:6} frames, first {first:6}, largest {largest}");
    }
}

/// Golden frame `g` of universe 1 and the rewrite's, the lights played in
/// order from the first frame up to it.
fn played_to(g: usize) -> ([u8; 512], [u8; 512]) {
    let text = ootb::song_text();
    let document: serde_json::Value = serde_json::from_str(&text).unwrap();
    let tempo = ootb::clock(&document);
    let mut list: light_show::CueList = serde_json::from_str(&text).unwrap();
    list.resolve_positions(&ootb::song_map(&document, &tempo));
    let stage = ootb::stage(&document);
    let golden = ootb::golden();
    let mut lights = Lights::build(&Playing {
        stage,
        list: Some(&list),
        tempo: &tempo,
        rate: SampleRate::constant(48_000),
        hz: ootb::HZ,
        master: 1.0,
    });
    let mut got = [0; 512];
    for f in 0..=g {
        got.copy_from_slice(lights.evaluate_at(f as u64, ootb::at(f), 0.0).universe(1).unwrap());
    }
    let mut want = [0; 512];
    want.copy_from_slice(golden.universe(g, 1).unwrap());
    (want, got)
}

/// The movers pre-position in the dark for the first hit's cue, at the
/// venue's `Audience Front` under the profile's name `Audience` (old viz
/// `venue.rs:861-894`, `alias_focus`): pan, tilt and their fine bytes.
#[test]
fn the_movers_aim_at_the_venues_point_for_a_profile_focus_role() {
    let (want, got) = played_to(0);
    for mover in [201, 212, 223, 234] {
        assert_eq!(got[mover - 1..mover + 3], want[mover - 1..mover + 3], "mover at {mover}");
    }
    // The recital show aims them by tilt, pan straight ahead.
    assert_ne!(got[200..204], [128, 0, 128, 0], "aimed, not at rest");
}

/// A tower blinder solves its colour intent: the first hit's red on the
/// tower's shared RGB. Old Studio solved it across all 27 of the tower's
/// emitters (its six warm whites and RGB zones too: old
/// `colour/src/color.rs:841`) and sent the bar's share, (179, 12, 0); the
/// bar is solved on its own red, green and blue now (#1149: a white hit
/// solved that way left the bar only a trim of RGB, a dim cyan), so the
/// red is old Studio's within one step and green and blue carry a small
/// trim the LEDs need for the palette's red. Every other byte as recorded.
#[test]
fn a_tower_of_27_emitters_solves_its_colour() {
    let (want, got) = played_to(10);
    for tower in [1, 34, 67, 100] {
        let (got, want) = (&got[tower - 1..tower + 10], &want[tower - 1..tower + 10]);
        assert!(
            got[..8].iter().zip(&want[..8]).all(|(g, w)| g.abs_diff(*w) <= 1),
            "tower at {tower}: {got:?} against {want:?}"
        );
        assert!(got[8].abs_diff(want[8]) <= 1, "tower at {tower}'s red: {got:?} against {want:?}");
        assert!(
            got[9] <= 32 && got[10] <= 16,
            "tower at {tower}: a trim of green and blue under the red, {got:?}"
        );
    }
    assert!(got[8] >= 178, "the tower's red");
}
