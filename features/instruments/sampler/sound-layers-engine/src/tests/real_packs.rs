//! A whole kit of real packs, measured: `PACKS` is a file with a pack's path
//! on each line. Prints numbers only, never a pack's name.
//!
//! ```sh
//! PACKS=<list> [OUT=<file.wav>] cargo test --release -p sound-layers-engine --lib -- --ignored --nocapture a_kit_of_real_packs
//! ```

use std::{collections::BTreeSet, path::PathBuf, time::Instant};

use sound_layers::{Action, Instrument, LayerSettings, Part, PartId, Source};

use super::support::{FRAMES, Player, RATE, done, hit, peak, strike};
use crate::Setup;

const DRUMS: u8 = 12;
const LAYERS: usize = 4;

/// The memory this process holds, in MB: all of it, and what no file backs.
fn memory() -> [f64; 2] {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    ["VmRSS:", "RssAnon:"].map(|name| {
        let line = status.lines().find_map(|line| line.strip_prefix(name));
        line.and_then(|rest| rest.split_whitespace().next()?.parse::<f64>().ok())
            .unwrap_or(0.0)
            / 1e3
    })
}

/// Every pack with each key it has something under.
fn sounds(paths: &[PathBuf]) -> Vec<(usize, u8)> {
    let keys = |path: &PathBuf| -> Vec<u8> {
        let Ok(block) = sampler_bank::SamplerBlock::from_pack(path, RATE) else {
            eprintln!("a pack that can't be read");
            return Vec::new();
        };
        let keys: BTreeSet<u8> = block.patch().spec.zones.iter().map(|zone| zone.key_min).collect();
        keys.into_iter().collect()
    };
    let by_pack: Vec<Vec<u8>> = paths.iter().map(keys).collect();
    // A key of every pack in turn, so a kit takes from as many as there are.
    let most = by_pack.iter().map(Vec::len).max().unwrap_or(0);
    let turn = |at| {
        by_pack
            .iter()
            .enumerate()
            .filter_map(move |(pack, keys)| Some((pack, *keys.get(at)?)))
    };
    (0..most).flat_map(turn).collect()
}

#[test]
#[ignore = "a measurement: it needs real packs"]
fn a_kit_of_real_packs() {
    let list = std::fs::read_to_string(std::env::var("PACKS").expect("PACKS names the list")).expect("the list");
    let paths: Vec<PathBuf> = list.lines().filter(|line| !line.is_empty()).map(PathBuf::from).collect();
    let started = Instant::now();
    let sounds = sounds(&paths);
    eprintln!(
        "{} packs, {} sounds, looked through in {:?}",
        paths.len(),
        sounds.len(),
        started.elapsed()
    );
    let mut kit = Instrument::default();
    let mut next = sounds.iter().cycle();
    for key in 36..36 + DRUMS {
        let part = Part {
            name: format!("Drum {key}"),
            hits: vec![hit("Head", key)],
            ..Part::default()
        };
        let id = PartId(kit.next_id);
        kit = done(&kit, &Action::AddPart { at: 99, part });
        for _ in 0..LAYERS {
            let (pack, of_pack) = next.next().expect("a sound");
            let source = Source {
                pack: pack.to_string(),
                key: Some(*of_pack),
                ..Source::default()
            };
            let settings = LayerSettings {
                level_db: -18.0,
                ..LayerSettings::default()
            };
            kit = done(
                &kit,
                &Action::AddLayer {
                    part: id,
                    at: 99,
                    source,
                    settings,
                },
            );
        }
    }
    let used: BTreeSet<&str> = kit
        .parts
        .iter()
        .flat_map(|part| &part.layers)
        .map(|layer| layer.source.pack.as_str())
        .collect();
    let find = move |name: &str| paths.get(name.parse::<usize>().ok()?).cloned();
    let mut player = Player::new(Setup {
        rate: RATE,
        max_frames: FRAMES,
        find: Box::new(find),
    });
    // As it plays live: a sample that isn't there yet is not waited for.
    player.processor.set_offline(std::env::var_os("OUT").is_some());
    let before = memory();
    let started = Instant::now();
    let troubles = player.controller.play(&kit).expect("room");
    let loaded = started.elapsed();
    let after = memory();
    eprintln!(
        "{} layers of {} packs in {loaded:?}, {} in trouble; memory {:.0} MB more, {:.0} of it not backed by a file",
        kit.parts.len() * LAYERS,
        used.len(),
        troubles.len(),
        after[0] - before[0],
        after[1] - before[1],
    );
    // Four bars at 120: every drum on every eighth, a different strength each time.
    let budget = f64::from(FRAMES) / f64::from(RATE) * 1e6;
    let eighth = RATE / 4 / FRAMES;
    let (mut took, mut out): (Vec<f64>, [Vec<f32>; 2]) = (Vec::new(), [Vec::new(), Vec::new()]);
    for n in 0..eighth * 32 {
        let hits: Vec<_> = (36..36 + DRUMS)
            .filter(|_| n.is_multiple_of(eighth))
            .map(|key| strike(0, key, 40 + (n / eighth * 29 % 88) as u8))
            .collect();
        let block = Instant::now();
        let sound = player.block(&hits);
        took.push(block.elapsed().as_secs_f64() * 1e6);
        for (side, played) in out.iter_mut().zip(&sound[0]) {
            side.extend_from_slice(played);
        }
    }
    let over = took.iter().filter(|took| **took > budget).count();
    let all = took.iter().sum::<f64>() / took.len() as f64;
    took.sort_by(f64::total_cmp);
    let at = |share: f64| took[(share * (took.len() - 1) as f64) as usize];
    eprintln!(
        "a block of {budget:.0} us: mean {all:.0}, middle {:.0}, 95 % {:.0}, 99 % {:.0}, worst {:.0}; {over} of {} over",
        at(0.5),
        at(0.95),
        at(0.99),
        at(1.0),
        took.len(),
    );
    eprintln!(
        "memory after playing {:.0} MB more; peak {:.2}",
        memory()[0] - before[0],
        peak(&out[0])
    );
    if let Some(path) = std::env::var_os("OUT") {
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: RATE,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut file = hound::WavWriter::create(path, spec).expect("a file");
        for (left, right) in out[0].iter().zip(&out[1]) {
            file.write_sample(*left).expect("room");
            file.write_sample(*right).expect("room");
        }
        file.finalize().expect("written");
    }
}
