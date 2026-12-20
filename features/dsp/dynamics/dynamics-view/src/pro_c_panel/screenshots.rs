//! Headless Blitz screenshots of the Pro-C 3 compressor panel driven by real
//! audio processed through `dynamics-dsp`'s unified `CompressorProcessor`.
//!
//! Run normally via `cargo test -p dynamics-view --features faces` to verify
//! clean rendering and zero missing glyphs. Set `FTS_WRITE_COMP_SCREENSHOTS`
//! to an output directory to persist PNG screenshots for PR review.

#![cfg(feature = "faces")]

use std::path::PathBuf;

use super::{LiveMeters, MeterReadings, PANEL_HEIGHT, PANEL_WIDTH, TracePoint, controls_from_face, make_face_props};
use comp::{band_id, id};
use dioxus::prelude::*;
use dynamics_dsp::comp::{CompressorConfig, Model, ProcessSpec};
use face::FaceProps;

/// Drive realistic stereo audio through `CompressorProcessor` and record
/// genuine measured input, output, and gain-reduction history.
fn measure_dsp_trace(face: &FaceProps, external_key: bool) -> MeterReadings {
    let mut controls = controls_from_face(face);
    if external_key {
        // The synced preset below at the key's 120 BPM.
        controls.attack_ms = 62.5;
        controls.release_ms = 250.0;
        controls.hold_ms = 125.0;
    }
    let sr = 48_000.0;
    let block_size = 512usize;
    let spec = ProcessSpec::new(sr, block_size).expect("valid process spec");
    let mut config = CompressorConfig::new(Model::ProC(controls));
    config.stereo_link = face::hardware::plain_of(face, id::LINK, 1.0);
    config.mix = face::hardware::plain_of(face, id::MIX, 1.0);
    let prepared = config.prepare(spec).expect("prepare compressor");
    let mut proc = prepared.processor();

    let total_blocks = 128usize;
    let mut history = Vec::with_capacity(total_blocks);
    let mut left = vec![0.0_f64; block_size];
    let mut right = vec![0.0_f64; block_size];
    let mut key_l = vec![0.0_f64; block_size];
    let mut key_r = vec![0.0_f64; block_size];
    let mut sample_idx = 0usize;

    for blk in 0..total_blocks {
        // Synthesize a dynamic pop/R&B vocal/synth phrase + rhythmic kick key.
        let mut in_peak = 0.0_f64;
        for i in 0..block_size {
            let t = sample_idx as f64 / sr;
            sample_idx += 1;

            // Musical phrase envelope with punchy syllables & breathing gaps.
            let beat = (t * 2.0) % 1.0; // 120 BPM
            let phrase_env = if external_key {
                // Lush sustained pad/synth bed being ducked by kick.
                0.38 + 0.08 * (t * core::f64::consts::TAU * 0.5).sin()
            } else {
                // Expressive lead vocal dynamic contour.
                let syllable = (t * core::f64::consts::TAU * 1.75).sin().abs().powf(0.6);
                let accent = if beat < 0.14 { 1.0 - beat / 0.14 } else { 0.0 };
                0.08 + 0.42 * syllable + 0.34 * accent
            };

            let carrier_l = (t * core::f64::consts::TAU * 220.0).sin()
                + 0.45 * (t * core::f64::consts::TAU * 440.0 + 0.3).sin()
                + 0.2 * (t * core::f64::consts::TAU * 880.0).sin();
            let carrier_r = (t * core::f64::consts::TAU * 221.2).sin()
                + 0.42 * (t * core::f64::consts::TAU * 442.0 + 0.5).sin()
                + 0.18 * (t * core::f64::consts::TAU * 884.0).sin();

            let sl = (carrier_l * 0.52 * phrase_env).clamp(-0.98, 0.98);
            let sr_s = (carrier_r * 0.50 * phrase_env).clamp(-0.98, 0.98);
            left[i] = sl;
            right[i] = sr_s;
            in_peak = in_peak.max(sl.abs()).max(sr_s.abs());

            // Kick key pulse every beat for ducking mode.
            let kick = if beat < 0.10 {
                let env = (-beat * 32.0).exp();
                (t * core::f64::consts::TAU * (110.0 - 50.0 * beat / 0.10)).sin() * env * 0.92
            } else {
                0.0
            };
            key_l[i] = kick;
            key_r[i] = kick;
        }

        if external_key {
            proc.process_stereo_with_sidechain(&mut left, &mut right, &key_l, &key_r)
                .expect("process with sidechain");
        } else {
            proc.process_stereo(&mut left, &mut right).expect("process stereo");
        }

        let snap = proc.meter();
        let in_db = snap.input_db[0].max(snap.input_db[1]).clamp(-60.0, 0.0);
        let out_db = snap.output_db[0].max(snap.output_db[1]).clamp(-60.0, 0.0);
        let gr_db = snap.reduction_db[0].clamp(-24.0, 36.0);
        if blk >= 16 {
            history.push(TracePoint {
                input_db: in_db as f32,
                output_db: out_db as f32,
                gr_db: gr_db as f32,
            });
        }
    }

    let final_snap = proc.meter();
    MeterReadings {
        input_peak_db: [final_snap.input_db[0] as f32, final_snap.input_db[1] as f32],
        output_peak_db: [final_snap.output_db[0] as f32, final_snap.output_db[1] as f32],
        gr_db: final_snap.reduction_db[0] as f32,
        history,
        band_gr_db: [0.; 6],
        spectrum_db: Vec::new(),
    }
}

#[derive(Clone, PartialEq)]
struct RenderProps {
    values: Vec<f64>,
    external_key: bool,
}

fn render_and_maybe_save(name: &str, overrides: &[(&str, f64)], external_key: bool) {
    let values = comp::parameters()
        .iter()
        .map(|p| {
            overrides
                .iter()
                .find(|(id, _)| p.id == parameters::ParameterId::name(*id))
                .map_or(p.default, |(_, v)| p.clamp(*v))
        })
        .collect();

    fn app(props: RenderProps) -> Element {
        let mut face = make_face_props(&[]);
        face.values = props.values;
        let mut meters = measure_dsp_trace(&face, props.external_key);
        assert!(meters.history.iter().any(|p| p.gr_db.abs() > 1.5));
        if face::hardware::plain_of(&face, "bands", 0.) > 0. {
            use dynamics_dsp::comp::multiband::{MultiBandCompressor, MultibandConfig, spectrum};
            let mut bank = MultiBandCompressor::new(48000.);
            let mut cfg = MultibandConfig {
                count: 6,
                ..Default::default()
            };
            for band in &mut cfg.bands {
                band.controls.threshold_db = -32.;
            }
            bank.apply(cfg);
            let audio: Vec<_> = (0..16384)
                .map(|i| {
                    let t = f64::from(i) * std::f64::consts::TAU / 48000.;
                    let x = [65., 190., 420., 790., 1250., 2200., 3600., 7200., 13500.]
                        .iter()
                        .enumerate()
                        .map(|(j, hz)| (t * hz).sin() * 0.22 / (j + 1) as f64)
                        .sum::<f64>();
                    bank.process_frame([x; 2], [0.; 2])[0] as f32
                })
                .collect();
            meters.band_gr_db = bank.reduction.map(|x| x as f32);
            meters.spectrum_db = spectrum(&audio[audio.len() - 2048..], 48000.);
            meters.input_peak_db = bank.meter.input_db.map(|x| x as f32);
            meters.output_peak_db = bank.meter.output_db.map(|x| x as f32);
            meters.gr_db = bank.meter.reduction_db[0] as f32;
        }
        let readings = use_signal(|| Some(meters));
        use_context_provider(|| LiveMeters(readings.into()));
        let panel = crate::registered::FACES.face(face.form).expect("registered panel");
        panel(face)
    }

    let mut window = headless_window::Headless::new(
        VirtualDom::new_with_props(app, RenderProps { values, external_key }),
        (PANEL_WIDTH as u32 + 16, PANEL_HEIGHT as u32 + 16),
        0.0,
    );
    assert!(window.missing_glyphs().is_empty(), "{:?}", window.missing_glyphs());
    let picture = window.pixels();
    assert_eq!(picture.width, PANEL_WIDTH as u32 + 16);
    assert_eq!(picture.height, PANEL_HEIGHT as u32 + 16);
    assert!(picture.rgba.iter().any(|&b| b != 0), "{name}: rendered image should not be blank");

    if let Ok(dir) = std::env::var("FTS_WRITE_COMP_SCREENSHOTS") {
        let out_dir = PathBuf::from(dir);
        std::fs::create_dir_all(&out_dir).expect("create screenshot dir");
        let path = out_dir.join(format!("{name}.png"));
        headless_window::write_png(&path, &picture).expect("write PNG screenshot");
    }
}

#[test]
fn render_vocal_and_ducking_pro_c_views_with_real_dsp_meters() {
    // 1. Pop/R&B Lead Vocal compression (Vocal style, 4x OS, 4ms lookahead, Auto Release, Tube drive, SC HPF).
    render_and_maybe_save(
        "pro_c_vocal",
        &[
            (id::STYLE, 3.0), // Vocal
            (id::MODE, 0.0),  // Downward Comp
            (id::THRESHOLD, -18.0),
            (id::RATIO, 4.0),
            (id::KNEE, 10.0),
            (id::RANGE, 24.0),
            (id::ATTACK, 4.5),
            (id::RELEASE, 85.0),
            (id::AUTO_RELEASE, 1.0),
            (id::LOOKAHEAD, 4.0),
            (id::OVERSAMPLING, 2.0), // 4x
            (id::AUTO_MAKEUP, 1.0),
            (id::MAKEUP, 1.5),
            (id::CHARACTER, 1.0), // Tube
            (id::DRIVE, 0.25),
            (id::RMS_MIX, 0.35),
            (id::LINK, 0.85),
            (id::SIDECHAIN_HIGH_PASS, 110.0),
            (&band_id(id::SC_FREQ, 0), 3200.0),
            (&band_id(id::SC_GAIN, 0), 4.5),
            (&band_id(id::SC_Q, 0), 1.4),
        ],
        false,
    );

    // 2. Kick-triggered Ducking with External Sidechain & musical-note synced timing (never ms!).
    render_and_maybe_save(
        "pro_c_ducking_synced",
        &[
            (id::STYLE, 7.0), // Pumping
            (id::MODE, 0.0),
            (id::DUCKING, 1.0),
            (id::SC_SOURCE, 1.0), // External
            (id::THRESHOLD, -24.0),
            (id::RATIO, 10.0),
            (id::KNEE, 6.0),
            (id::RANGE, 18.0),
            (id::ATTACK_SYNC, 1.0),
            (id::ATTACK_NOTE, 15.0), // 1/32
            (id::RELEASE_SYNC, 1.0),
            (id::RELEASE_NOTE, 9.0), // 1/8
            (id::HOLD_SYNC, 1.0),
            (id::HOLD_NOTE, 12.0), // 1/16
            (id::LOOKAHEAD, 2.5),
            (id::OVERSAMPLING, 1.0), // 2x
            (id::MS_MODE, 1.0),
            (id::LINK_MODE, 1.0), // Mid Only
            (id::SIDECHAIN_HIGH_PASS, 45.0),
            (id::SIDECHAIN_LOW_PASS, 400.0),
            (&band_id(id::SC_FREQ, 0), 90.0),
            (&band_id(id::SC_GAIN, 0), 6.0),
            (&band_id(id::SC_Q, 0), 1.2),
            (id::CHARACTER, 0.0), // Tape
            (id::DRIVE, 0.15),
        ],
        true,
    );
}

#[test]
fn render_multiband() {
    render_and_maybe_save(
        "comp-multiband",
        &[
            ("bands", 5.),
            ("mb_threshold_1", -32.),
            ("mb_threshold_2", -32.),
            ("mb_threshold_3", -32.),
            ("mb_threshold_4", -32.),
            ("mb_threshold_5", -32.),
            ("mb_threshold_6", -32.),
        ],
        false,
    );
}
