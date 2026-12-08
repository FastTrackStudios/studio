//! The translated items against the old cue list, both played by the
//! rewrite's evaluators on the same stage and clock: what differs is the
//! translation's (or the item evaluator's), not the port's.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::sync::Arc;

use light_frames::{Golden, Kinds, Tolerance, compare};
use show_cook::live::{Lights, Playing};
use song_map::{Section, SongMap};
use time::SampleRate;

use crate::out_of_the_black::imported;
use crate::plays_as_old::{at, lights};

fn cue_list_frames(stage: Arc<show_cook::Stage>, tempo: &tempo_map::TempoMap, frames: usize, start: f64) -> Golden {
    let mut text = String::new();
    flate2::read::ZlibDecoder::new(
        std::fs::read(lighting_data::root().join("data/songs/jt-recital/out-of-the-black.json.zz"))
            .unwrap()
            .as_slice(),
    )
    .read_to_string(&mut text)
    .unwrap();
    let song: show_import::OldSong = serde_json::from_str(&text).unwrap();
    let bars: Vec<f64> = song.sections.iter().map(|s| s.bars).collect();
    let starts = show_import::bar_starts(&bars);
    let mut beat = 0.0_f64;
    let mut sections = Vec::new();
    for s in &song.sections {
        let index = starts.iter().rposition(|b| *b <= beat + 1e-9).unwrap();
        sections.push(Section {
            name: s.name.clone(),
            start: show::Bars::new(u32::try_from(index).unwrap() + 1, beat - starts[index] + 1.0),
            bars: s.bars,
        });
        beat = s.bars.mul_add(4.0, beat);
    }
    let mut list: light_show::CueList = serde_json::from_str(&text).unwrap();
    list.resolve_positions(&SongMap {
        name: song.name.clone(),
        tempo: show_cook::list::song_tempo(tempo),
        sections,
    });
    let mut lights = Lights::build(&Playing {
        stage,
        list: Some(&list),
        tempo,
        rate: SampleRate::constant(48_000),
        hz: 40,
        master: 1.0,
    });
    let mut raw = Vec::with_capacity(frames * 512);
    for g in 0..frames {
        raw.extend_from_slice(lights.evaluate_at(g as u64, at(start, g), 0.0).universe(1).unwrap());
    }
    Golden::from_raw(&raw, 40, &[1]).unwrap()
}

/// `cargo test -p show-import -- --ignored items_vs_cue_list --nocapture`:
/// the report, then per fixture and attribute the frames that differ.
#[test]
#[ignore = "a diagnostic: prints, asserts nothing"]
fn items_vs_cue_list() {
    let imported = imported();
    let frames: usize = std::env::var("UPTO").ok().and_then(|u| u.parse().ok()).unwrap_or(12_965);
    let stage = Arc::new(imported.stage.clone());
    let (mut items, kinds, start) = lights();
    // GOLDEN=1: against old Studio's recording instead of the cue list.
    let reference = if std::env::var("GOLDEN").is_ok() {
        crate::plays_as_old::golden()
    } else {
        cue_list_frames(stage.clone(), &imported.tempo, frames, start)
    };
    let mut names = BTreeMap::new();
    for (chan, p) in stage.table.iter() {
        for (offset, attr) in &p.map.channels {
            for a in p.addresses() {
                names.insert(usize::from(a.start_channel - 1 + offset), format!("chan {chan:3} {attr:?}"));
            }
        }
    }
    let mut off: BTreeMap<String, (usize, usize, u8)> = BTreeMap::new();
    let report = compare(&reference, 0..frames, &kinds, &Tolerance::exact(), |g, out| {
        out.copy_from_slice(items.evaluate_at(g as u64, at(start, g), 0.0).universe(1).unwrap());
        let want = reference.universe(g, 1).unwrap();
        if std::env::var("FRAMES").is_ok_and(|f| f.split(',').any(|f| f.parse() == Ok(g))) {
            println!("frame {g}:");
            let only: Option<usize> = std::env::var("CH").ok().and_then(|c| c.parse().ok());
            for c in 0..512 {
                if only.is_some_and(|o| o != c + 1) {
                    if only == Some(c + 1) {}
                    continue;
                }
                if out[c] != want[c] || only.is_some() {
                    println!(
                        "  ch{:3} {:40} list {:3} items {:3}",
                        c + 1,
                        names.get(&c).cloned().unwrap_or_default(),
                        want[c],
                        out[c]
                    );
                }
            }
        }
        for c in 0..512 {
            if out[c] != want[c] {
                let e = off.entry(names.get(&c).cloned().unwrap_or_default()).or_insert((0, usize::MAX, 0));
                e.0 += 1;
                e.1 = e.1.min(g);
                e.2 = e.2.max(out[c].abs_diff(want[c]));
            }
        }
    });
    println!("{report}");
    for (name, (n, first, largest)) in off {
        println!("{name:44} {n:6} frames, first {first:6}, largest {largest}");
    }
}
