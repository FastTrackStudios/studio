//! Playing through a chain live with no sound card and no recordings: a
//! guitar-like riff made here (plucked strings, Karplus–Strong) for the
//! offline engine's inputs, an amp capture and a cabinet's impulse response
//! made here too (all made up), and the fixture they play through: a track
//! listening to its input with an empty chain, ready to be built.

use mixer::{Input, MixerAction, Monitoring};
use project::ProjectAction;
use signal::{AssetRef, Block, BlockKind, Chain};
use timeline::Timeline;
use track::{Track, TrackAction, TrackId};

use crate::{Fixture, built};

/// The track the live fixture's guitar comes in on.
pub const GUITAR: TrackId = TrackId(1);

/// The riff: (beat, string frequency in Hz, beats it rings), at 120 BPM,
/// two bars of a power-chord figure on E, then round again.
const RIFF: &[(f64, f64, f64)] = &[
    (0.0, 82.41, 1.0),
    (1.0, 82.41, 0.5),
    (1.5, 98.00, 0.5),
    (2.0, 110.00, 1.0),
    (3.0, 82.41, 0.5),
    (3.5, 82.41, 0.5),
    (4.0, 146.83, 1.0),
    (5.0, 138.59, 0.5),
    (5.5, 110.00, 0.5),
    (6.0, 98.00, 1.5),
    (7.5, 82.41, 0.5),
];
const BEATS: f64 = 8.0;
const BPM: f64 = 120.0;

/// A guitar-like riff at `rate`, two channels the same, a whole number of
/// loops (two bars at 120 BPM each): plucked strings, each note its root
/// and fifth together, a noise burst through a delay line as long as the
/// string's period, a little damped each time round. Peaks near -10 dBFS.
pub fn guitar(rate: u32) -> Vec<Vec<f32>> {
    let rate = f64::from(rate);
    let beat = rate * 60.0 / BPM;
    let length = (BEATS * beat).round() as usize;
    let mut out = vec![0.0f32; length];
    let mut seed = 0x2545_f491_u32;
    let mut noise = move || {
        // A fixed LCG: the same riff every time.
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
    };
    for &(at, hz, rings) in RIFF {
        for (string, level) in [(hz, 0.16f32), (hz * 1.5, 0.11)] {
            let period = (rate / string).round().max(2.0) as usize;
            let mut line: Vec<f32> = (0..period).map(|_| noise() * level).collect();
            let start = (at * beat) as usize;
            let frames = (rings * beat) as usize;
            for k in 0..frames {
                let here = k % period;
                let next = (k + 1) % period;
                let sample = line[here];
                line[here] = 0.996 * 0.5 * (line[here] + line[next]);
                // Let it go at its end, over the last 5 ms.
                let release = ((frames - k) as f64 / (rate * 0.005)).min(1.0) as f32;
                out[(start + k) % length] += sample * release;
            }
        }
    }
    vec![out.clone(), out]
}

/// A made-up amp capture: a one-cell LSTM `.nam` (JSON) at `rate`, its
/// weights a fixed ramp (as `amp-sim-engine`'s tests load), its biases and
/// starting state nothing, so it's silent when nothing comes in.
pub fn capture(rate: u32) -> Vec<u8> {
    const HIDDEN: usize = 3;
    // A cell: 4·H rows of (1 + H) inputs, 4·H gate biases, the initial
    // hidden and cell state; then the head: H weights and a bias.
    let rows = 4 * HIDDEN * (1 + HIDDEN);
    let count = rows + 4 * HIDDEN + 2 * HIDDEN + HIDDEN + 1;
    let quiet = |k: usize| (rows..rows + 6 * HIDDEN).contains(&k) || k == count - 1;
    let weights: Vec<String> = (0..count)
        .map(|k| if quiet(k) { 0.0 } else { (k as f64 * 0.37 + 1.3).sin() * 1.4 })
        .map(|w| format!("{w:.6}"))
        .collect();
    format!(
        r#"{{"version": "0.5.4", "architecture": "LSTM", "sample_rate": {rate}, "config": {{"num_layers": 1, "input_size": 1, "hidden_size": {HIDDEN}}}, "weights": [{}]}}"#,
        weights.join(", ")
    )
    .into_bytes()
}

/// A made-up cabinet: a short impulse response, darker the longer it
/// rings (a decaying, smoothed burst), as a mono 32-bit float WAV at `rate`.
pub fn cabinet(rate: u32) -> Vec<u8> {
    let taps = (f64::from(rate) * 0.012) as usize;
    let mut smooth = 0.0f32;
    let ir: Vec<f32> = (0..taps)
        .map(|k| {
            let raw = if k % 7 < 3 { 1.0 } else { -0.6 } * 0.93f32.powi(k as i32);
            smooth += (raw - smooth) * 0.35;
            if k == 0 { 0.8 } else { smooth }
        })
        .collect();
    mono_wav(&ir, rate)
}

/// `samples` as a mono 32-bit float WAV.
fn mono_wav(samples: &[f32], rate: u32) -> Vec<u8> {
    let data = (samples.len() * 4) as u32;
    let mut wav = Vec::with_capacity(44 + data as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&3u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * 4).to_le_bytes());
    wav.extend_from_slice(&4u16.to_le_bytes());
    wav.extend_from_slice(&32u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data.to_le_bytes());
    for sample in samples {
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    wav
}

/// The amp (a capture at `capture`) then the cabinet (an impulse response
/// at `cabinet`), as blocks with ids `amp` and `cab`.
pub fn amp_and_cab(amp: &str, cab: &str, capture: &str, cabinet: &str) -> Vec<Block> {
    let rig = format!(r#"{{"amp":{}}}"#, serde_json::to_string(capture).expect("a path is text"));
    let amp = Block {
        name: "Amp".into(),
        state: Some(rig),
        ..Block::new(amp, BlockKind::Signal("amp-sim".into()))
    };
    let cab = Block {
        name: "Cab".into(),
        asset: Some(AssetRef::path(cabinet)),
        ..Block::new(cab, BlockKind::Signal("cab".into()))
    };
    vec![amp, cab]
}

/// A chain preset's worth: the amp and its cabinet, `Clean rig`.
pub fn clean_rig(capture: &str, cabinet: &str) -> Chain {
    Chain::serial("Clean rig", amp_and_cab("1", "2", capture, cabinet))
}

/// One track, Guitar, armed on the sound card's first input and hearing it
/// always (so it plays with the transport stopped; a track's input is in
/// the graph only armed, as REAPER's), with no effects yet.
pub fn live() -> Fixture {
    built(
        "live",
        &[
            TrackAction::AddTrack {
                track: Track::new(GUITAR, "Guitar"),
            }
            .into(),
            ProjectAction::Mixer(MixerAction::SetInput {
                id: GUITAR,
                input: Some(Input::Audio { channel: 0 }),
                port: None,
            }),
            ProjectAction::Mixer(MixerAction::SetRecordArm { id: GUITAR, armed: true }),
            ProjectAction::Mixer(MixerAction::SetMonitoring {
                id: GUITAR,
                monitoring: Monitoring::On,
            }),
        ],
        Timeline::default(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_guitar_is_a_whole_loop_of_plucks_both_sides_alike() {
        let played = guitar(48_000);
        assert_eq!(played.len(), 2);
        assert_eq!(played[0].len(), 4 * 48_000, "two bars at 120 BPM");
        assert_eq!(played[0], played[1]);
        let peak = played[0].iter().fold(0.0f32, |most, sample| most.max(sample.abs()));
        assert!((0.1..0.6).contains(&peak), "{peak}");
        assert_eq!(guitar(48_000), played, "the same riff every time");
    }

    #[test]
    fn the_cabinet_is_a_float_wav_and_the_capture_a_nam() {
        let wav = cabinet(48_000);
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(wav.len(), 44 + 576 * 4);
        let nam: serde_json::Value = serde_json::from_slice(&capture(48_000)).expect("JSON");
        assert_eq!(nam["architecture"], "LSTM");
    }

    #[test]
    fn the_live_track_hears_its_input_always_with_no_effects() {
        let fixture = live();
        let strip = fixture.project.mixer.strip(GUITAR);
        assert_eq!(
            (strip.input, strip.monitoring, strip.armed),
            (Some(Input::Audio { channel: 0 }), Monitoring::On, true)
        );
        assert!(fixture.project.effects.chain(effect_chains::Owner::Track(GUITAR)).is_none());
    }
}
