//! The crate's own JSFX (`tests/fixtures`): what they play, and their state
//! kept and restored.

use std::path::PathBuf;

use crate::{Jsfx, JsfxState, MidiEvent};

mod host;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn loaded(name: &str) -> Jsfx {
    let mut jsfx = Jsfx::load(&fixture(name), None, None).expect("the fixture loads");
    jsfx.start(48_000.0, 64);
    jsfx
}

/// `frames` of a JSFX's first output, from `input` on every input.
fn play(jsfx: &mut Jsfx, input: &[f32], frames: usize) -> Vec<f32> {
    let ins: Vec<&[f32]> = (0..jsfx.inputs()).map(|_| input).collect();
    let mut outs = vec![vec![0.0f32; frames]; jsfx.outputs() as usize];
    let mut out_refs: Vec<&mut [f32]> = outs.iter_mut().map(Vec::as_mut_slice).collect();
    jsfx.process(&ins, &mut out_refs, frames, &[], None);
    outs.swap_remove(0)
}

#[test]
fn a_jsfx_says_what_it_is() {
    let jsfx = loaded("gain.jsfx");
    assert_eq!(jsfx.name(), "Test Gain");
    assert_eq!((jsfx.inputs(), jsfx.outputs()), (2, 2));
    let sliders = jsfx.sliders();
    assert_eq!(sliders.len(), 1);
    assert_eq!(
        (
            sliders[0].index,
            sliders[0].name.as_str(),
            sliders[0].default,
            sliders[0].min,
            sliders[0].max,
            sliders[0].step
        ),
        (0, "Gain (dB)", 0.0, -60.0, 12.0, 0.1)
    );
    assert!(!jsfx.serializes());
    assert!(loaded("counter.jsfx").serializes());
}

/// What it plays is its code's arithmetic, in double precision, rounded once
/// into single: -6 dB is 10^(-6/20) of the input, to the last bit. As REAPER
/// does, each input sample has 1e-16 added first (denormal noise: a JSFX sets
/// `ext_nodenorm` to go without), heard only where the input is 0.
#[test]
fn a_jsfx_plays_its_code_in_double_precision() {
    const DENORMAL_NOISE: f64 = 1e-16;
    let mut jsfx = loaded("gain.jsfx");
    let input: Vec<f32> = (0..64).map(|n| ((n as f32) * 0.37).sin() * 0.8).collect();
    for (db, at) in [(0.0, "unity"), (-6.0, "-6 dB")] {
        jsfx.set_slider(0, db);
        let gain = 10f64.powf(db / 20.0);
        let expected: Vec<f32> = input.iter().map(|x| ((f64::from(*x) + DENORMAL_NOISE) * gain) as f32).collect();
        assert_eq!(play(&mut jsfx, &input, 64), expected, "{at}");
    }
}

#[test]
fn a_jsfx_that_sets_ext_nodenorm_hears_its_input_as_it_is() {
    let folder = std::env::temp_dir().join(format!("jsfx-host-nodenorm-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("through.jsfx");
    std::fs::write(
        &path,
        "desc:Through\nin_pin:left input\nout_pin:left output\n@init\next_nodenorm = 1;\n@sample\nspl0 = spl0;\n",
    )
    .unwrap();
    let mut jsfx = Jsfx::load(&path, None, None).unwrap();
    jsfx.start(48_000.0, 64);
    assert_eq!(play(&mut jsfx, &[0.0; 8], 8), [0.0; 8]);
}

/// REAPER runs a JSFX over its track's channels, whatever its pins: a
/// channel past its output pins passes through as it came in, so a mono
/// JSFX on a stereo track changes the left and leaves the right, and one
/// with `out_pin:none` (it only listens) changes nothing.
#[test]
fn a_jsfx_on_a_stereo_track_passes_through_the_channels_it_has_no_pin_for() {
    let folder = std::env::temp_dir().join(format!("jsfx-host-pins-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let write = |name: &str, code: &str| {
        let path = folder.join(name);
        std::fs::write(&path, code).unwrap();
        let mut jsfx = Jsfx::load(&path, None, None).unwrap();
        jsfx.start(48_000.0, 64);
        jsfx
    };
    let mono = write(
        "mono.jsfx",
        "desc:Mono\nin_pin:left input\nout_pin:left output\n@init\next_nodenorm = 1;\n@sample\nspl0 *= 2;\n",
    );
    let listener = write(
        "listener.jsfx",
        "desc:Listener\nin_pin:left input\nin_pin:right input\nout_pin:none\n@sample\nspl0 = 0; spl1 = 0;\n",
    );
    let (left, right) = ([0.25f32; 8], [-0.5f32; 8]);
    for (mut jsfx, expected_left) in [(mono, 0.5f32), (listener, 0.25)] {
        let mut outs = [[0.0f32; 8]; 2];
        let [out_left, out_right] = &mut outs;
        jsfx.process(
            &[&left, &right],
            &mut [out_left.as_mut_slice(), out_right.as_mut_slice()],
            8,
            &[],
            None,
        );
        assert_eq!(outs, [[expected_left; 8], right], "{}", jsfx.name());
    }
}

/// Its state is its sliders and what its @serialize writes: restored into a
/// fresh instance, it carries on as the first did.
#[test]
fn a_jsfx_state_keeps_its_sliders_and_what_it_serializes() {
    let mut first = loaded("counter.jsfx");
    first.set_slider(0, 0.25);
    let silence = vec![0.0f32; 64];
    play(&mut first, &silence, 64);
    play(&mut first, &silence, 36);
    let state = first.save();
    assert_eq!(state.sliders, [(0, 0.25)]);
    assert_eq!(state.data.len(), 4, "one value written as a 32-bit float");
    // Through bytes, as a plug-in's state is kept.
    let kept = JsfxState::from_bytes(&state.to_bytes());
    assert_eq!(kept, state);
    let mut second = loaded("counter.jsfx");
    assert!(second.restore(&kept));
    assert_eq!(second.slider(0), 0.25);
    let next = play(&mut second, &silence, 4);
    let carried_on = play(&mut first, &silence, 4);
    assert_eq!(next, carried_on, "the restored count goes on from 100");
    assert_eq!(next[0], (0.25 * 101.0 / 1000.0) as f32);
}

/// A project's slider line ("-" for a slider it doesn't have) is a state.
#[test]
fn a_project_slider_line_is_a_state() {
    let line = "-17 -18 30 0 10 43 1 1 - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - - -";
    let state = JsfxState::from_slider_line(line);
    assert_eq!(
        state.sliders,
        [
            (0, -17.0),
            (1, -18.0),
            (2, 30.0),
            (3, 0.0),
            (4, 10.0),
            (5, 43.0),
            (6, 1.0),
            (7, 1.0)
        ]
    );
    assert_eq!(state.slider_line(), line);
    assert!(state.data.is_empty());
}

#[test]
fn a_jsfx_hears_midi_and_sends_it_and_says_its_latency() {
    let mut jsfx = loaded("midi.jsfx");
    assert_eq!(jsfx.latency(), 32);
    let silence = vec![0.0f32; 64];
    let ins: Vec<&[f32]> = vec![&silence];
    let mut out = vec![0.0f32; 64];
    let mut outs: Vec<&mut [f32]> = vec![&mut out];
    let notes = [
        MidiEvent {
            offset: 5,
            bytes: vec![0x90, 60, 100],
        },
        MidiEvent {
            offset: 40,
            bytes: vec![0x80, 60, 0],
        },
    ];
    let sent = jsfx.process(&ins, &mut outs, 64, &notes, None);
    assert_eq!(
        sent,
        [
            MidiEvent {
                offset: 5,
                bytes: vec![0x90, 72, 100]
            },
            MidiEvent {
                offset: 40,
                bytes: vec![0x80, 72, 0]
            }
        ]
    );
}

#[test]
fn a_file_that_isnt_there_or_doesnt_compile_says_so() {
    assert!(matches!(
        Jsfx::load(&fixture("missing.jsfx"), None, None),
        Err(crate::JsfxError::Load { .. })
    ));
    let folder = std::env::temp_dir().join(format!("jsfx-host-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let broken = folder.join("broken.jsfx");
    std::fs::write(&broken, "desc:Broken\n@sample\nspl0 = (;\n").unwrap();
    assert!(matches!(Jsfx::load(&broken, None, None), Err(crate::JsfxError::Compile { .. })));
}

/// REAPER's own drum trigger (`midi/drumtrigger`, from its Effects folder;
/// skipped where REAPER isn't installed), with the Coco mix's sliders: a hit
/// above its open threshold is a note-on with its channel and note, dated
/// back by its trigger align from where the hit began, its velocity the
/// peak it measured; its audio, at 0% original signal, silence.
#[test]
fn reapers_drum_trigger_turns_a_hit_into_its_note() {
    let Some(home) = std::env::var_os("HOME") else { return };
    let path = PathBuf::from(home).join("Library/Application Support/REAPER/Effects/midi/drumtrigger");
    if !path.exists() {
        return;
    }
    let mut jsfx = Jsfx::load(&path, path.parent().and_then(|p| p.parent()), None).expect("REAPER's drum trigger loads");
    let state = JsfxState::from_slider_line("-17 -18 30 0 10 43 1 1");
    assert!(jsfx.restore(&state));
    jsfx.start(48_000.0, 256);
    // Its retrigger interval (30 ms, 1,440 frames) runs from its start: the
    // hit comes at frame 1,600, block 6's frame 64.
    let mut sent_in = Vec::new();
    for block in 0..8 {
        let mut input = vec![0.0f32; 256];
        if block == 6 {
            input[64] = 0.5;
        }
        let ins: Vec<&[f32]> = vec![&input, &input];
        let (mut left, mut right) = (vec![1.0f32; 256], vec![1.0f32; 256]);
        let mut outs: Vec<&mut [f32]> = vec![&mut left, &mut right];
        for event in jsfx.process(&ins, &mut outs, 256, &[], None) {
            sent_in.push((block, event));
        }
        assert!(left.iter().chain(&right).all(|sample| *sample == 0.0), "0% of the original signal");
    }
    // Its trigger began at the block's 65th frame; measured over 1 ms (48
    // frames), it's dated back by 1 ms of trigger align: frame 17.
    assert_eq!(
        sent_in,
        [(
            6,
            MidiEvent {
                offset: 65 - 48,
                bytes: vec![0x90 + 9, 43, 63]
            }
        )]
    );
}
