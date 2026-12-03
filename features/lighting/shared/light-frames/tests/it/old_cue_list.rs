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
    let report = compare(&golden, 0..golden.frames.len(), &kinds, &Tolerance::exact(), |g, out| {
        out.copy_from_slice(lights.evaluate(ootb::engine_frame(g), 0.0).universe(1).unwrap());
    });
    println!("{report}");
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
    for slot in ["Primary", "Secondary", "Tertiary", "Accent", "White", "White 2", "Amber", "Deep Amber", "Red"] {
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
    let frames: Vec<usize> = std::env::var("FRAMES").unwrap_or_else(|_| "0".into()).split(',').map(|f| f.parse().unwrap()).collect();
    for g in frames {
        let got = lights.evaluate(ootb::engine_frame(g), 0.0).universe(1).unwrap().to_vec();
        let want = golden.universe(g, 1).unwrap();
        let at = time::Seconds(f64::from(ootb::LEAD + u32::try_from(g).unwrap()) / f64::from(ootb::HZ));
        println!("golden frame {g}: project {:.3} s, beat {:.3}, bar {:?}", at.0, tempo.beats_at(at).0, tempo.bar_at(at));
        if std::env::var("ALL").is_ok() {
            for c in 0..512 {
                if got[c] != 0 || want[c] != 0 {
                    println!("  all ch{:3} {:40} golden {:3} got {:3}", c + 1, names.get(&u16::try_from(c).unwrap()).cloned().unwrap_or_default(), want[c], got[c]);
                }
            }
        }
        for c in 0..512 {
            if got[c] != want[c] {
                println!("  ch{:3} {:40} golden {:3} got {:3}", c + 1, names.get(&u16::try_from(c).unwrap()).cloned().unwrap_or_default(), want[c], got[c]);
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
        let got = lights.evaluate(ootb::engine_frame(g), 0.0).universe(1).unwrap();
        let want = golden.universe(g, 1).unwrap();
        for c in 0..512 {
            if got[c] != want[c] {
                let e = off.entry(names.get(&c).cloned().unwrap_or_else(|| format!("unpatched ch{}", c + 1))).or_insert((0, usize::MAX, 0));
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
