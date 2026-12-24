//! The browser's rig held to this engine's: every block a browser makes
//! (`apps/signal/web-assembly`), rendered here by this engine's own rig
//! (`rig::build`, the registry making each block) with the same input and
//! the same live changes (a value set, a bypass, a patch switched
//! mid-sound). With `SIGNAL_WEB_FIXTURES=<dir>` each case is written there
//! (the rig, its files, the changes, the input and this engine's output)
//! for `apps/signal/web-assembly/scripts/test.sh` to run through the wasm module, in
//! node and in a headless browser, and compare. With
//! `SIGNAL_WEB_CAPTURE=<a .nam>` a real capture is a case too.

use super::studio_parts;
use std::path::Path;

use audio::Audio;
use processor::Format;
use serde_json::json;
use signal::{AssetRef, Block, Chain, Patches};
use signal_engine::patches::PatchesControl;
use signal_rig_link::Command;
use time::{Block as Span, SampleRate};

const RATE: u32 = 48_000;
const QUANTUM: u32 = 128;
const FRAMES: usize = 48_000;

/// A one-cell LSTM `.nam` with fixed weights (nam-engine's test capture).
fn capture_bytes() -> Vec<u8> {
    const HIDDEN: usize = 3;
    let count = 4 * HIDDEN * (1 + HIDDEN) + 4 * HIDDEN + 2 * HIDDEN + HIDDEN + 1;
    let weights: Vec<String> = (0..count).map(|k| format!("{:.6}", ((k as f64 * 0.37).sin()) * 0.6)).collect();
    format!(
        r#"{{"version": "0.5.4", "architecture": "LSTM", "sample_rate": {RATE}, "config": {{"num_layers": 1, "input_size": 1, "hidden_size": {HIDDEN}}}, "weights": [{}]}}"#,
        weights.join(", ")
    )
    .into_bytes()
}

/// A cabinet's impulse response: a decaying, filtered click (a WAV).
fn ir_bytes() -> Vec<u8> {
    let ir: Vec<f32> = (0..1024)
        .map(|n| (-(n as f32) / 120.0).exp() * ((n as f32) * 0.21).cos() * if n == 0 { 1.0 } else { 0.5 })
        .collect();
    signal_dsp::wav::write_mono_f32(&ir, RATE)
}

/// One case: a rig, its files, and changes made while it plays.
struct Case {
    name: &'static str,
    patches: Patches,
    files: Vec<(String, Vec<u8>)>,
    /// (frame, change), in order.
    changes: Vec<(usize, Command)>,
}

fn with(block: Block, values: &[(&str, f64)]) -> Block {
    Block {
        params: values.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect(),
        ..block
    }
}

fn one(name: &'static str, block: Block, files: Vec<(String, Vec<u8>)>, changes: Vec<(usize, Command)>) -> Case {
    Case {
        name,
        patches: Patches {
            patches: vec![("a/a".into(), Chain::serial("a", vec![block]))],
            playing: "a/a".into(),
        },
        files,
        changes,
    }
}

fn set(frame: usize, block: &str, parameter: &str, value: f64) -> (usize, Command) {
    (
        frame,
        Command::Set {
            patch: "a/a".into(),
            block: block.into(),
            parameter: parameter.into(),
            value,
        },
    )
}

fn cases(files: &Path) -> Vec<Case> {
    let capture = files.join("capture.nam").to_string_lossy().into_owned();
    let ir = files.join("cab.wav").to_string_lossy().into_owned();
    std::fs::write(&capture, capture_bytes()).unwrap();
    std::fs::write(&ir, ir_bytes()).unwrap();
    let b = Block::signal;
    let mut cases = vec![
        one("gain", with(b("x", "gain"), &[]), vec![], vec![]),
        one("drive", with(b("x", "drive"), &[("drive", 12.0)]), vec![], vec![]),
        one(
            "eq",
            with(b("x", "eq"), &[("output_gain", 4.0)]),
            vec![],
            vec![set(20_000, "x", "output_gain", -3.0)],
        ),
        one("comp", b("x", "comp"), vec![], vec![]),
        one("de-esser", b("x", "de-esser"), vec![], vec![]),
        one("gate", with(b("x", "gate"), &[("threshold", -40.0)]), vec![], vec![]),
        one("limiter", b("x", "limiter"), vec![], vec![]),
        one("saturation", b("x", "saturation"), vec![], vec![]),
        one("modulation", b("x", "modulation"), vec![], vec![]),
        one(
            "pitch",
            with(b("x", "pitch"), &[("semitones", -12.0), ("mix", 0.7)]),
            vec![],
            vec![],
        ),
        one("unison", b("x", "unison"), vec![], vec![]),
        one(
            "pitch-correction",
            with(b("x", "pitch-correction"), &[("speed", 0.0)]),
            vec![],
            vec![],
        ),
        one("transient", b("x", "transient"), vec![], vec![]),
        one("delay", b("x", "delay"), vec![], vec![]),
        one("reverb", b("x", "reverb"), vec![], vec![]),
        one("drum-trigger", b("x", "drum-trigger"), vec![], vec![]),
        one(
            "nam",
            Block {
                state: Some(capture.clone()),
                ..with(b("x", "nam"), &[("output_db", -3.0)])
            },
            vec![(capture.clone(), capture_bytes())],
            vec![],
        ),
        one(
            "amp-sim",
            Block {
                state: Some(json!({ "amp": capture, "cab": ir }).to_string()),
                ..b("x", "amp-sim")
            },
            vec![(capture.clone(), capture_bytes()), (ir.clone(), ir_bytes())],
            vec![],
        ),
        one(
            "cab",
            Block {
                asset: Some(AssetRef {
                    path: ir.clone(),
                    blake3: None,
                }),
                ..b("x", "cab")
            },
            vec![(ir.clone(), ir_bytes())],
            vec![],
        ),
        one(
            "reverb-algorithm",
            Block {
                algorithm: Some("plate".into()),
                ..b("x", "reverb")
            },
            vec![],
            vec![],
        ),
    ];
    // A real capture (WaveNet, NAM's standard), when one is named: the
    // captures are private, so none is in the repo.
    if let Some(real) = std::env::var_os("SIGNAL_WEB_CAPTURE") {
        let bytes = std::fs::read(&real).expect("SIGNAL_WEB_CAPTURE names a readable .nam");
        let path = real.to_string_lossy().into_owned();
        cases.push(one(
            "nam-wavenet",
            Block {
                state: Some(path.clone()),
                ..b("x", "nam")
            },
            vec![(path, bytes)],
            vec![],
        ));
    }
    // A profile's scenes, switched and changed live: the starter's blocks
    // (gate, comp, the capture, EQ, a bypassed boost, a limiter).
    let scene = |pitched: bool| {
        let mut blocks = vec![with(b("gate", "gate"), &[("threshold", -60.0)]), b("comp", "comp")];
        if pitched {
            blocks.push(with(b("synth", "pitch"), &[("semitones", -12.0), ("mix", 0.7)]));
        }
        blocks.push(Block {
            state: Some(capture.clone()),
            ..with(b("amp", "nam"), &[("output_db", 6.0)])
        });
        blocks.push(b("eq", "eq"));
        blocks.push(Block {
            bypass: true,
            ..with(b("boost", "eq"), &[("output_gain", 4.0)])
        });
        blocks.push(b("limit", "limiter"));
        Chain::serial("scene", blocks)
    };
    cases.push(Case {
        name: "profile",
        patches: Patches {
            patches: vec![("clean/clean".into(), scene(false)), ("moog/moog".into(), scene(true))],
            playing: "clean/clean".into(),
        },
        files: vec![(capture.clone(), capture_bytes())],
        changes: vec![
            (
                9_000,
                Command::Bypass {
                    patch: "clean/clean".into(),
                    block: "boost".into(),
                    bypass: false,
                },
            ),
            (18_000, Command::Play("moog/moog".into())),
            (
                30_000,
                Command::Set {
                    patch: "moog/moog".into(),
                    block: "synth".into(),
                    parameter: "mix".into(),
                    value: 0.3,
                },
            ),
            (40_000, Command::Play("clean/clean".into())),
        ],
    });
    cases
}

/// The input: old Signal's null-test signal (a sweep and bursts).
fn input() -> Vec<f32> {
    signal_dsp::null_test::test_signal(FRAMES, RATE as f32)
}

/// Run `processor` (the patches) over `input` in quanta, `changes` made on
/// `control` at their frames: its two channels.
fn render(
    processor: &mut signal_engine::patches::PatchesProcessor,
    control: &PatchesControl,
    input: &[f32],
    changes: &[(usize, Command)],
) -> [Vec<f32>; 2] {
    let rate = SampleRate::new(RATE).unwrap();
    let format = Format {
        max_frames: QUANTUM,
        channels: 2,
        events: 256,
    };
    let mut buffers = processor::Rig::new(&*processor, &format);
    let mut out = [Vec::with_capacity(input.len()), Vec::with_capacity(input.len())];
    let mut next = 0;
    for (k, piece) in input.chunks(QUANTUM as usize).enumerate() {
        let start = k * QUANTUM as usize;
        while let Some((_, change)) = changes.get(next).filter(|(at, _)| *at <= start) {
            assert!(apply(control, change), "the change is taken");
            next += 1;
        }
        for channel in buffers.input::<Audio>(0).unwrap().channels_mut() {
            channel[..piece.len()].copy_from_slice(piece);
        }
        buffers.run(processor, &Span::new(start as u64, piece.len() as u32, rate));
        let o = buffers.output::<Audio>(0).unwrap();
        out[0].extend_from_slice(&o.channel(0)[..piece.len()]);
        out[1].extend_from_slice(&o.channel(1)[..piece.len()]);
    }
    out
}

/// A change made on the rig as the worklet makes it (`signal-web`'s
/// `command::control`).
fn apply(control: &PatchesControl, change: &Command) -> bool {
    match change {
        Command::Play(id) => control.play(id),
        Command::Set {
            patch,
            block,
            parameter,
            value,
        } => control.set(patch, block, parameter, *value),
        Command::Bypass { patch, block, bypass } => control.bypass(patch, block, *bypass),
        Command::Mute(muted) => {
            control.mute_input(*muted);
            true
        }
        other => panic!("not a change a case makes: {other:?}"),
    }
}

fn native(case: &Case, input: &[f32]) -> [Vec<f32>; 2] {
    let making = effect_making::Making {
        rate: SampleRate::new(RATE).unwrap(),
        max_frames: QUANTUM,
        channels: 2,
        rendering: effect_making::Rendering::Offline,
    };
    let (control, mut processor) =
        studio_parts::signal::build(&case.patches, making, crate::rig::make_block(studio_parts::built_in_effects::all()))
            .unwrap_or_else(|why| panic!("{}: {why}", case.name));
    render(&mut processor, &control, input, &case.changes)
}

fn peak(signal: &[f32]) -> f32 {
    signal.iter().fold(0.0f32, |m, s| m.max(s.abs()))
}

fn f32_bytes(signal: &[f32]) -> Vec<u8> {
    signal.iter().flat_map(|s| s.to_le_bytes()).collect()
}

/// Every case for `js/test/null.mjs`.
fn write_fixture(dir: &Path, case: &Case, input: &[f32], out: &[Vec<f32>; 2]) {
    let here = dir.join(case.name);
    std::fs::create_dir_all(&here).unwrap();
    let mut files = serde_json::Map::new();
    for (n, (path, bytes)) in case.files.iter().enumerate() {
        let file = format!("file{n}");
        std::fs::write(here.join(&file), bytes).unwrap();
        files.insert(path.clone(), json!(file));
    }
    let changes: Vec<_> = case
        .changes
        .iter()
        .map(|(at, change)| json!({ "frame": at, "command": change }))
        .collect();
    let about = json!({ "name": case.name, "rate": RATE, "rig": case.patches, "files": files, "changes": changes });
    std::fs::write(here.join("case.json"), serde_json::to_vec_pretty(&about).unwrap()).unwrap();
    std::fs::write(here.join("input.f32"), f32_bytes(input)).unwrap();
    std::fs::write(here.join("left.f32"), f32_bytes(&out[0])).unwrap();
    std::fs::write(here.join("right.f32"), f32_bytes(&out[1])).unwrap();
}

#[test]
fn every_block_a_browser_makes_plays_here_for_the_browser_to_null_against() {
    let files = std::env::temp_dir().join(format!("signal-web-fixtures-{}", std::process::id()));
    std::fs::create_dir_all(&files).unwrap();
    let fixtures = std::env::var_os("SIGNAL_WEB_FIXTURES").map(std::path::PathBuf::from);
    let input = input();
    let mut silent = Vec::new();
    for case in cases(&files) {
        let out = native(&case, &input);
        let loud = peak(&out[0]).max(peak(&out[1]));
        println!("{:>18}: peak {loud:.3}", case.name);
        // A block that put out nothing would null against anything.
        if loud < 1e-4 {
            silent.push(case.name);
        }
        if let Some(dir) = &fixtures {
            write_fixture(dir, &case, &input, &out);
        }
    }
    let _ = std::fs::remove_dir_all(&files);
    assert!(silent.is_empty(), "these put out nothing: {silent:?}");
}
