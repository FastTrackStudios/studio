//! Render a MIDI file through one library instrument, for a null test against
//! a Kontakt render of the same file (`sampler-pack-builder`'s
//! `orchestra/generators/null_test.py` scores the pair).
//!
//! ```text
//! cargo run -p sampler-bank --example render_midi -- \
//!     <library spec .styx> <library root> <instrument> <in.mid> <out.wav> \
//!     [--mic Mix] [--ksp-seed N]
//! ```
//!
//! The instrument is `<root>/_patches/<instrument>/library.styx` with its
//! `section.styx`, over the library spec (`PlayerPatch::load_merged`), played
//! on one mic at 48 kHz in 128-frame host blocks. Each event lands on its
//! exact frame (`round(seconds · 48000)`), from the file's tempo map. The
//! file's first tempo is the host's (tempo-synced lengths); `--ksp-seed`
//! draws the script's `random()` as the KSP Seed CLAP pins Kontakt's.
//! Ported from the archived Signal repository's `render_css_live` example.

use std::path::Path;

const SR: u32 = 48_000;
const BLOCK: usize = 128;
const ID: &str = "null";

/// `(seconds, status, data 1, data 2)` of every channel message in `smf`,
/// in time order, with the file's first tempo (BPM).
fn events(smf: &[u8]) -> (Vec<(f64, u8, u8, u8)>, f64) {
    let smf = midly::Smf::parse(smf).expect("a standard MIDI file");
    let ppq = match smf.header.timing {
        midly::Timing::Metrical(t) => f64::from(t.as_int()),
        midly::Timing::Timecode(..) => panic!("timecode MIDI files are not handled"),
    };
    // every track's events at absolute ticks, tempos apart
    let mut all: Vec<(u64, midly::TrackEventKind<'_>)> = Vec::new();
    for track in &smf.tracks {
        let mut tick = 0u64;
        for e in track {
            tick += u64::from(e.delta.as_int());
            all.push((tick, e.kind));
        }
    }
    all.sort_by_key(|(tick, _)| *tick);
    let (mut sec, mut last_tick, mut us_per_q) = (0.0f64, 0u64, 500_000.0f64);
    let mut first_bpm = None;
    let mut out = Vec::new();
    for (tick, kind) in all {
        sec += (tick - last_tick) as f64 / ppq * us_per_q / 1e6;
        last_tick = tick;
        match kind {
            midly::TrackEventKind::Meta(midly::MetaMessage::Tempo(t)) => {
                us_per_q = f64::from(t.as_int());
                first_bpm.get_or_insert(60e6 / us_per_q);
            }
            midly::TrackEventKind::Midi { message, .. } => {
                let ev = match message {
                    midly::MidiMessage::NoteOn { key, vel } => (0x90, key.as_int(), vel.as_int()),
                    midly::MidiMessage::NoteOff { key, vel } => (0x80, key.as_int(), vel.as_int()),
                    midly::MidiMessage::Controller { controller, value } => (0xB0, controller.as_int(), value.as_int()),
                    midly::MidiMessage::PitchBend { bend } => {
                        let raw = bend.0.as_int();
                        (0xE0, (raw & 0x7F) as u8, (raw >> 7) as u8)
                    }
                    _ => continue,
                };
                out.push((sec, ev.0, ev.1, ev.2));
            }
            _ => {}
        }
    }
    (out, first_bpm.unwrap_or(120.0))
}

fn write_wav(path: &str, audio: &[f32]) {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: SR,
        bits_per_sample: 24,
        sample_format: hound::SampleFormat::Int,
    };
    // 24-bit PCM, as Kontakt's stems are (and `null_test.py` reads)
    let mut w = hound::WavWriter::create(path, spec).expect("the output opens");
    for s in audio {
        let v = (f64::from(*s) * 8_388_607.0).round().clamp(-8_388_608.0, 8_388_607.0) as i32;
        w.write_sample(v).expect("a sample is written");
    }
    w.finalize().expect("the output closes");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned());
    let [_, config, root, instrument, input, output, ..] = args.as_slice() else {
        eprintln!("usage: render_midi <spec.styx> <library root> <instrument> <in.mid> <out.wav> [--mic M] [--ksp-seed N]");
        std::process::exit(2);
    };
    let mic = flag("--mic").unwrap_or_else(|| "Mix".to_owned());
    let root = Path::new(root);
    let zones = root.join("_patches").join(instrument).join("library.styx");
    let patch = sampler_dsp::PlayerPatch::load_merged(Path::new(config), &zones, root).expect("the instrument loads");
    let mut bank = sampler_bank::SamplerBank::new(SR);
    bank.load_patch(ID, patch, "library", instrument.as_str(), mic.as_str());
    bank.set_solo_mic(ID, Some(mic.clone()));
    bank.set_midi_channel(ID, 0);
    let (events, bpm) = events(&std::fs::read(input).expect("the MIDI file reads"));
    bank.set_host_tempo(ID, bpm);
    if let Some(seed) = flag("--ksp-seed").and_then(|s| s.parse().ok()) {
        bank.set_script_seed(ID, seed);
    }
    let frame_of = |sec: f64| (sec * f64::from(SR)).round().max(0.0) as usize;
    let mut audio: Vec<f32> = Vec::new();
    let mut buf = vec![0.0f32; BLOCK * 2];
    let mut render_to = |bank: &mut sampler_bank::SamplerBank, audio: &mut Vec<f32>, frame: usize| {
        while audio.len() / 2 < frame {
            let n = (frame - audio.len() / 2).min(BLOCK);
            buf[..n * 2].fill(0.0);
            bank.render(&mut buf[..n * 2]);
            audio.extend_from_slice(&buf[..n * 2]);
        }
    };
    for &(sec, status, d1, d2) in &events {
        render_to(&mut bank, &mut audio, frame_of(sec));
        match status {
            0xB0 => bank.cc(ID, d1, d2),
            0x90 if d2 > 0 => {
                let _ = bank.warm_note(ID, d1); // the samples load before the note, as a live rig's do
                bank.note_on(ID, d1, d2);
            }
            0x90 | 0x80 => bank.note_off(ID, d1),
            _ => {}
        }
    }
    let end = audio.len() / 2 + frame_of(8.0); // the tails
    render_to(&mut bank, &mut audio, end);
    write_wav(output, &audio);
    println!(
        "wrote {output} ({:.1} s, {} events)",
        audio.len() as f64 / 2.0 / f64::from(SR),
        events.len()
    );
}
