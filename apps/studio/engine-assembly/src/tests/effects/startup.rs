//! Opening controls in the real live and export factories. Settle a
//! second instance on silence so the delay lines stay clear. Clear every
//! input and output buffer before the first signal, including MIDI.
//! Also read the part of that block held back by the reported latency.

use super::{BLOCK, Unmade, capture_in, slot, studio_parts};
use crate::tests::{
    instruments::{RATE, Sine},
    kit::{self, Pack},
};
use midi_conventions::click;

#[test]
fn saved_controls_on_the_first_block() {
    use audio::Audio;
    use effect_making::{Making, Rendering};
    use midi::{Midi, MidiEvent};
    use processor::{Format, Rig};
    use studio_parts::built_in_effects::{ENGINES, INSTRUMENTS};

    let folder = tempfile::tempdir().unwrap();
    let capture = capture_in(folder.path()).display().to_string();
    let sine = Sine::new();
    let pack = Pack::new();
    let built = studio_parts::built_in_effects::all();

    let format = Format {
        max_frames: BLOCK,
        channels: 2,
        events: 64,
    };
    let offline = built.offline().unwrap();
    for &name in ENGINES.iter().chain(INSTRUMENTS).chain(crate::registry::BLOCKS) {
        let mut block = slot(10, &format!("fts:{name}"));
        block.state = match name {
            "nam" => Some(capture.clone()),
            "amp-sim" => Some(
                serde_json::to_string(&amp_sim::Rig {
                    amp: capture.clone(),
                    cab: None,
                })
                .unwrap(),
            ),
            "sampler" => Some(sine.spec.display().to_string()),
            "layers" => Some(kit::text(&kit::set(&pack.kit(), sound_layers::LayerChange::LevelDb(-6.)))),
            _ => None,
        };
        // Exercise continuous controls rather than changing algorithms.
        // Keep note tracking, gates and free-running modulation out of
        // the reference: a stopped second changes their history.
        let settings: &[(&str, f64)] = match name {
            "reverb" => &[("mix", 0.27), ("width", 0.4)],
            "delay" => &[("mix", 0.72), ("feedback", 0.2)],
            "eq" => &[("output_gain", -6.)],
            "comp" => &[
                ("threshold", 0.),
                ("ingain", -2.),
                ("outlevel", -6.),
                ("inpan", 0.4),
                ("outpan", -0.2),
                ("mix", 0.6),
            ],
            "de-esser" => &[("threshold", -8.), ("range", 3.)],
            "gate" => &[("output", -6.)],
            "bass-channel" => &[("gate", 0.), ("strip", 0.), ("input", -3.), ("output", -6.)],
            "limiter" | "master-limiter" => &[("in_gain", -6.)],
            "saturation" => &[("mix", 0.4), ("output", -6.)],
            "modulation" => &[("mix", 0.), ("output", -6.)],
            "pitch" | "unison" => &[("output", -6.)],
            "pitch-correction" => &[("mix", 0.), ("output", -6.)],
            "transient" | "bass-enhancer" | "mic-modeling" => &[("output", -6.)],
            "drum-trigger" => &[("threshold", -9.)],
            "nam" | "amp-sim" => &[("input_db", -3.), ("output_db", -6.)],
            "synth" => &[("amp_attack", 0.02)],
            "sampler" => &[("gain", -6.), ("pan", 0.3)],
            // Guide has no controls, and a kit has its own in its state.
            // A one-block chain has numbered input and output gains.
            "guide" | "layers" => &[],
            "gain" | "drive" | "align" => &[("0", 0.37), ("1", 0.55)],
            _ => panic!("add a startup setting for {name}"),
        };
        for &(key, value) in settings {
            if !crate::registry::BLOCKS.contains(&name) {
                let params = built.parameters(name).unwrap();
                let param = params
                    .iter()
                    .find(|p| signal::parameter_key(&p.id) == key)
                    .unwrap_or_else(|| panic!("{name} {key}"));
                assert_ne!(param.normalize(param.default), param.normalize(value), "{name} {key}");
            }
            block.params.insert(key.to_owned(), value);
        }
        for (factory, rendering) in [(&built, Rendering::Live), (&offline, Rendering::Offline)] {
            // A live kit's sounds are loaded after it is made (`tests::kit`).
            if name == "layers" && rendering == Rendering::Live {
                continue;
            }
            let making = Making {
                rate: RATE,
                max_frames: BLOCK,
                channels: 2,
                rendering,
            };
            let run = |idle: u64| {
                let mut made = match crate::effects::make(&block, factory, None, making) {
                    Ok(made) => made,
                    Err(Unmade::Failed { why, .. }) if name == "mic-modeling" && why.contains("no model") => return None,
                    Err(error) => panic!("{name}: {error}"),
                };
                if let Some(delay) = (made.parameters)(&block.params) {
                    made.processor.compensate(delay);
                }
                let p = made.processor.as_mut();
                let mut rig = Rig::new(p, &format);
                let mut at = time::Block::new(0, BLOCK, RATE);
                for _ in 0..idle {
                    rig.clear_inputs(BLOCK);
                    rig.run(p, &at);
                    at = at.next();
                }
                let mut out = Vec::new();
                for k in 0..=p.latency().div_ceil(BLOCK) {
                    rig.clear_inputs(BLOCK);
                    if k == 0 {
                        if INSTRUMENTS.contains(&name) {
                            let key = if name == "guide" { click::BEAT } else { 60 };
                            assert!(rig.input::<Midi>(0).unwrap().push(MidiEvent::note_on(0, 0, key, 100)));
                        } else {
                            let buffer = rig.input::<Audio>(0).unwrap();
                            for ch in 0..2 {
                                for (i, x) in buffer.channel_mut(ch).iter_mut().enumerate() {
                                    *x = 0.55 * (0.17 * i as f32 + 0.3).sin();
                                }
                            }
                        }
                    }
                    rig.run(p, &at);
                    at = at.next();
                    for ch in 0..2 {
                        out.extend_from_slice(rig.output::<Audio>(0).unwrap().channel(ch));
                    }
                }
                Some(out)
            };
            let Some(fresh) = run(0) else { continue };
            let settled = run(100).unwrap();
            assert!(
                fresh.iter().all(|s| s.is_finite()) && fresh.iter().any(|s| *s != 0.),
                "{name} {rendering:?}"
            );
            assert_eq!(fresh.len(), settled.len(), "{name} {rendering:?}");
            assert_eq!(
                fresh.iter().zip(settled).position(|(a, b)| *a != b),
                None,
                "{name} {rendering:?} first different sample"
            );
        }
    }
}
