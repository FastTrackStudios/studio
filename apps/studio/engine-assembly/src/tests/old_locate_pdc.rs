//! Old Studio's `locate_pdc_tests` (8), ported: `6985ad98f`
//! `crates/studio-engine/daw/standalone/src/audio_engine/locate_pdc_tests.rs`.
//! Delay compensation and locates, played block by block (128 frames)
//! through the engine:
//!
//! 1. a plug-in's latency that changes while playing moves the delays that
//!    compensate it without a click, and the tracks meet again;
//! 2. after a locate while playing, latent and plain tracks meet from the
//!    first frame of the new place, and play after a stop hears nothing
//!    stale from before it;
//! 3. a locate while playing is declicked, rendered whole or ahead.
//!
//! What changed in the port, said once:
//! - The old test plug-in (`Late`) was an in-process instance whose latency
//!   the test set between blocks. Here it is the hosted CLAP test plug-in
//!   `test-plugins`' Latency (0 to 256 frames): a new latency restarts it,
//!   as CLAP has it, and the engine follows on its report timer
//!   (`Engine::report`), so a change is set before one block and followed
//!   after it. The old latencies above 256 (300, 500, 1,000) are 200, 256
//!   and 256 here: 256 is longer than the old declick (128 frames), which
//!   is what "longer than the declick" tested, and as long as this
//!   engine's (256 since following by play rate).
//! - The songs are audio items on generated WAVs in a temp folder, as the
//!   old seeded media.
//!
//! The declick (old `declick.rs`) is the transport's and the master's: a
//! locate while playing plays the old place on `transport::DECLICK_FRAMES`
//! (256) and lands as far past its target; the master fades the old place
//! out over those frames and the new one in over as many after, where it's
//! heard. One difference from old Studio, decided here and said where it
//! shows: old Studio spliced at the jump plus the longer of the latency and
//! the fade (the old place in the delays was its fade when there was
//! enough of it); this engine always plays the old place on the fade's
//! length, so its splice is the jump plus the latency plus the fade: the
//! old place is heard, fading, up to 256 frames (5.3 ms) longer. The new
//! place is heard on exactly the same frames. Matching old Studio would
//! take the transport knowing the song's latency and the master hearing
//! the locate before the audio it fades (an input the graph doesn't
//! compensate). Its two render-ahead tests run with Buffer Guard on (one graph, so
//! the delay lines are the graph's own after a locate, not a second
//! renderer's gone stale). The one with a latent plug-in stays ignored,
//! as in old Studio, for the reason on it.

use super::studio_parts;
use std::path::{Path, PathBuf};

use crate::{Config, Engine, EngineAction, Output};
use effect_chains::{EffectsAction, Owner};
use project::{Project, ProjectAction};
use time::SampleRate;
use track::TrackId;
use transport::TransportAction;

const SR: u32 = 48_000;
const BLOCK: usize = 128;
/// The declick's length, frames: the transport's (old `declick.rs` had 128).
const DECLICK_FRAMES: usize = transport::DECLICK_FRAMES as usize;
/// The Latency plug-in's top latency, frames.
const MOST: f64 = 256.0;
/// The block id the Latency plug-in has on a track `n`: `100 + n`.
const LATE_BLOCK: u64 = 100;

/// A song: its engine, its folder (removed on drop), which tracks carry
/// the Latency plug-in.
struct Song {
    engine: Engine,
    folder: PathBuf,
    late: Vec<u64>,
}

impl Drop for Song {
    fn drop(&mut self) {
        // Ours, made below.
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn write_wav(path: &Path, samples: &[f32]) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SR,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for sample in samples {
        writer.write_sample(*sample).unwrap();
    }
    writer.finalize().unwrap();
}

/// A song of top-level tracks, each with one item from 0 playing its
/// audio; the Latency plug-in on the tracks named in `late`, at `latency`.
fn song(name: &str, tracks: &[(&str, Vec<f32>)], late: &[&str], latency: u32) -> Song {
    test_plugins::binary("clap-host", "clap-scan");
    // CLAP plug-ins run sandboxed: the child program beside the tests.
    test_plugins::binary("sandboxed-plugin", "sandboxed-plugin");
    let folder = std::env::temp_dir().join(format!("studio-engine-locate-pdc-{name}-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("Media")).unwrap();
    let mut entries = Vec::new();
    let mut items = Vec::new();
    for (n, (track, audio)) in tracks.iter().enumerate() {
        let id = n as u64 + 1;
        write_wav(&folder.join(format!("Media/{track}.wav")), audio);
        entries.push(serde_json::json!({"id": id, "name": track}));
        items.push(serde_json::json!({
            "id": id, "track": id, "kind": "audio", "position": 0.0,
            "length": audio.len() as f64 / f64::from(SR),
            "data": {"source": format!("Media/{track}.wav")}
        }));
    }
    std::fs::write(
        folder.join("song.json"),
        serde_json::json!({"tracks": entries, "items": items}).to_string(),
    )
    .unwrap();
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: BLOCK as u32,
        rate: SampleRate::constant(SR),
        // Buffer Guard there to turn on (`play`): blocks of 512 ahead.
        buffer_guard: Some(crate::BufferGuard {
            block: 512,
            window_ms: 200,
        }),
        ..Config::default()
    })
    .unwrap();
    crate::tests::host_and_find(&engine, vec![test_plugins::bundles().changing.clone()]);
    engine.open(&folder.join("song.json")).expect("the song opens");
    engine
        .execute(EngineAction::Transport(TransportAction::SetMetronome { on: false }))
        .unwrap();
    let mut on = Vec::new();
    for (n, (track, _)) in tracks.iter().enumerate() {
        if !late.contains(track) {
            continue;
        }
        let id = n as u64 + 1;
        let processor = plugin_host::PluginId::parse(&format!("clap:{}", test_plugins::LATENCY)).unwrap();
        let mut block = signal::Block::new(
            (LATE_BLOCK + id).to_string(),
            signal::BlockKind::from_processor(&processor, String::new()),
        );
        block.params.insert("0".into(), f64::from(latency) / MOST);
        let action = signal::ChainAction::AddBlock {
            layer: signal::MAIN.into(),
            block,
            at: None,
        };
        engine
            .project
            .execute(ProjectAction::Effects(EffectsAction {
                owner: Owner::Track(TrackId(id)),
                action,
            }))
            .unwrap();
        on.push(id);
    }
    let song = Song { engine, folder, late: on };
    // The plug-in restarts for its latency: a block heard, then the report
    // timer's follow (twice: the host answers one call at a time).
    let _ = song.engine.render_wav(BLOCK as u64).unwrap();
    song.engine.report();
    song.engine.report();
    if !song.late.is_empty() {
        assert_eq!(
            song.engine.latency().unwrap(),
            latency,
            "the song's latency, settled before it plays"
        );
    }
    song
}

impl Song {
    /// Every Latency plug-in to `latency` frames.
    fn set_latency(&self, latency: u32) {
        for id in &self.late {
            let action = signal::ChainAction::SetBlockParameter {
                layer: signal::MAIN.into(),
                block: (LATE_BLOCK + id).to_string(),
                parameter: "0".into(),
                value: f64::from(latency) / MOST,
            };
            self.engine
                .project
                .execute(ProjectAction::Effects(EffectsAction {
                    owner: Owner::Track(TrackId(*id)),
                    action,
                }))
                .unwrap();
        }
    }

    fn transport(&self, action: TransportAction) {
        self.engine.execute(EngineAction::Transport(action)).unwrap();
    }
}

/// `seconds` of a sine at `hz`, amplitude `amp`.
fn sine(hz: f32, amp: f32, seconds: f32) -> Vec<f32> {
    let n = (seconds * SR as f32) as usize;
    (0..n)
        .map(|i| (i as f32 * hz * std::f32::consts::TAU / SR as f32).sin() * amp)
        .collect()
}

/// What a test does before a block: the song, the block's number.
type Edit<'a> = &'a mut dyn FnMut(&Song, usize);

/// `blocks` blocks of `BLOCK` played from 0, the left channel. `ahead`:
/// with Buffer Guard on.
fn play(song: &Song, ahead: bool, blocks: usize, edit: Edit<'_>) -> Vec<f32> {
    let body: action_call::Value =
        serde_json::from_value(serde_json::json!({"action": "render_ahead.set_render_ahead", "on": ahead})).unwrap();
    song.engine
        .run(actions::Request {
            by: session::Author::LOCAL,
            action: actions::Action::from_value(body).unwrap(),
        })
        .unwrap();
    song.transport(TransportAction::Seek { seconds: 0.0 });
    song.transport(TransportAction::Play);
    let mut out = Vec::with_capacity(blocks * BLOCK);
    for b in 0..blocks {
        edit(song, b);
        let wav = song.engine.render_wav(BLOCK as u64).unwrap();
        let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).unwrap();
        out.extend(reader.samples::<f32>().step_by(2).map(Result::unwrap));
    }
    out
}

/// The largest step from one sample to the next in `signal[from..to]`,
/// and where.
fn worst_step(signal: &[f32], from: usize, to: usize) -> (usize, f32) {
    (from.max(1)..to.min(signal.len()))
        .map(|i| (i, (signal[i] - signal[i - 1]).abs()))
        .fold((0, 0.0), |a, b| if b.1 > a.1 { b } else { a })
}

/// The longest run of (near) silence in `signal[from..to]`, frames.
fn longest_silence(signal: &[f32], from: usize, to: usize) -> usize {
    let (mut run, mut most) = (0, 0);
    for s in &signal[from..to.min(signal.len())] {
        run = if s.abs() < 1e-4 { run + 1 } else { 0 };
        most = most.max(run);
    }
    most
}

/// A 220 Hz sine at 0.5 moves by at most 0.0145 a sample; a fade over
/// `DECLICK_FRAMES` adds at most 0.5 / `DECLICK_FRAMES` to that. A click is
/// many times either.
const SMOOTH: f32 = 0.0145 + 0.5 * 2.0 / DECLICK_FRAMES as f32 + 0.002;

/// Old question 1. Kick carries the Latency plug-in; Snare plays a sine and
/// is delayed to meet it. Kick's latency changes while playing (up, down,
/// to none and back) and Snare's compensating delay follows each time:
/// faded or crossfaded, never a cut, and Snare then sits exactly the new
/// latency late. (Old steps 300, 32, 0, 100 from 64; 300 is 200 here.)
#[test]
fn a_latency_that_changes_while_playing_moves_its_delays_without_a_click() {
    let song = song(
        "changes",
        &[("Kick", vec![0.0; 4]), ("Snare", sine(220.0, 0.5, 4.0))],
        &["Kick"],
        64,
    );
    let steps: [(usize, u32); 4] = [(100, 200), (200, 32), (300, 0), (400, 100)];
    let mut edit = |s: &Song, b: usize| {
        if let Some((_, l)) = steps.iter().find(|(at, _)| *at == b) {
            s.set_latency(*l);
        }
        // The report timer, on the block after a change: the engine follows.
        if steps.iter().any(|(at, _)| *at + 1 == b) {
            s.engine.report();
            s.engine.report();
        }
    };
    let heard = play(&song, false, 500, &mut edit);
    let snare = sine(220.0, 0.5, 4.0);
    let (at, step) = worst_step(&heard, 20 * BLOCK, heard.len());
    assert!(
        step < SMOOTH,
        "a click of {step} at frame {at} (block {}), around {:?}",
        at / BLOCK,
        &heard[at.saturating_sub(3)..at + 3]
    );
    let gap = longest_silence(&heard, 20 * BLOCK, heard.len());
    assert!(gap < 300, "a gap of {gap} frames");
    for (i, &(from, late)) in steps.iter().enumerate() {
        let to = steps.get(i + 1).map_or(500, |s| s.0);
        let late = late as usize;
        // Followed after the report, then the old line, the fade in.
        let settled = from + 3 + (late + DECLICK_FRAMES).div_ceil(BLOCK);
        let worst = (settled * BLOCK..to * BLOCK)
            .map(|f| (heard[f] - snare[f - late]).abs())
            .fold(0.0_f32, f32::max);
        assert!(worst < 1e-5, "{late} late from block {from}: off by {worst}");
    }
}

/// Old question 2. A locate while playing, with Kick `latency` late: Kick
/// and Snare (whose clicks are at the same place, `PAST` frames past the
/// locate's target) meet in one click, the song's latency after where the
/// locate's target is heard; nothing between but the old place's last
/// frames, faded.
fn a_locate_meets_from_its_first_frame(name: &str, latency: u32) {
    const TARGET: usize = 60_000;
    const AT: usize = 40;
    // Past the new place's fade in (the old place played on a declick,
    // the new one faded in over another): old Studio's 500 was, with its
    // declick of 128; this engine's is 256.
    const PAST: usize = 600;
    let mut kick = sine(110.0, 0.25, 0.5);
    kick.resize(2 * SR as usize, 0.0);
    kick[TARGET + PAST] = 0.5;
    let mut snare = sine(220.0, 0.25, 0.5);
    snare.resize(2 * SR as usize, 0.0);
    snare[TARGET + PAST] = 0.5;
    let song = song(name, &[("Kick", kick), ("Snare", snare)], &["Kick"], latency);
    let mut edit = |s: &Song, b: usize| {
        if b == AT {
            s.transport(TransportAction::Seek {
                seconds: TARGET as f64 / f64::from(SR),
            });
        }
    };
    let heard = play(&song, false, 60, &mut edit);
    let jump = AT * BLOCK;
    let late = latency as usize;
    let clicks: Vec<(usize, f32)> = (jump..heard.len())
        .filter(|&f| heard[f].abs() > 0.6)
        .map(|f| (f, heard[f]))
        .collect();
    assert_eq!(clicks, vec![(jump + late + PAST, 1.0)], "one click, both tracks in it, {late} late");
    // The old place, faded out, then nothing until the click. The splice:
    // this engine plays the old place on DECLICK_FRAMES after a locate
    // whatever the latency, so it's heard (fading) until the jump plus the
    // latency plus DECLICK_FRAMES; old Studio spliced at the jump plus the
    // longer of the two (`jump + late.max(DECLICK_FRAMES)`), its old place
    // up to DECLICK_FRAMES shorter. The new place is heard on the same frames.
    let quiet = jump + late + DECLICK_FRAMES..jump + late + PAST;
    let worst = quiet.clone().map(|f| heard[f].abs()).fold(0.0_f32, f32::max);
    assert!(worst < 1e-5, "{worst} heard over {quiet:?}: stale audio");
    let (at, step) = worst_step(&heard, jump - BLOCK, jump + late + 400);
    assert!(step < SMOOTH, "a click of {step} at frame {at}");
}

/// Old `a_locate_meets_from_its_first_frame_shorter_than_the_declick` (64).
#[test]
fn a_locate_meets_from_its_first_frame_shorter_than_the_declick() {
    a_locate_meets_from_its_first_frame("meets-short", 64);
}

/// Old `a_locate_meets_from_its_first_frame_longer_than_the_declick`
/// (1,000 there; 256 here, the plug-in's top: past old Studio's declick of
/// 128, as long as this engine's).
#[test]
fn a_locate_meets_from_its_first_frame_longer_than_the_declick() {
    a_locate_meets_from_its_first_frame("meets-long", 256);
}

/// Old question 2, from stop. Played, stopped and played again elsewhere:
/// nothing that was in the delays and the plug-in when it stopped is heard
/// after (500 frames late there; 256 here).
#[test]
fn play_after_stop_hears_nothing_stale() {
    const LATE: u32 = 256;
    let mut snare = sine(220.0, 0.5, 0.5);
    snare.resize(2 * SR as usize, 0.0);
    let song = song("stale", &[("Kick", sine(110.0, 0.5, 0.5)), ("Snare", snare)], &["Kick"], LATE);
    let mut edit = |s: &Song, b: usize| match b {
        30 => s.transport(TransportAction::Stop),
        35 => {
            s.transport(TransportAction::Seek {
                seconds: 60_000.0 / f64::from(SR),
            });
            s.transport(TransportAction::Play);
        }
        _ => {}
    };
    let heard = play(&song, false, 50, &mut edit);
    let worst = heard[35 * BLOCK..].iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
    assert!(
        worst < 1e-5,
        "{worst} heard after play, where the song is silent: what was playing at stop"
    );
}

/// Old question 3. A locate while playing into a sine of another phase, no
/// latency: faded out and in, no click, no long gap; then exactly the new
/// place.
fn a_locate_while_playing_is_declicked(name: &str, ahead: bool) {
    const AT: usize = 100;
    const TARGET: usize = 30_017;
    let tone = sine(220.0, 0.5, 2.0);
    let song = song(name, &[("Snare", tone.clone())], &[], 0);
    let mut edit = |s: &Song, b: usize| {
        if b == AT {
            s.transport(TransportAction::Seek {
                seconds: TARGET as f64 / f64::from(SR),
            });
        }
    };
    let heard = play(&song, ahead, 160, &mut edit);
    let jump = AT * BLOCK;
    let (at, step) = worst_step(&heard, 10 * BLOCK, heard.len());
    assert!(step < SMOOTH, "a click of {step} at frame {at} (the locate at {jump})");
    let gap = longest_silence(&heard, jump - BLOCK, jump + 4 * BLOCK);
    assert!(gap <= 4, "a gap of {gap} frames");
    let from = jump + 2 * DECLICK_FRAMES;
    let worst = (from..heard.len())
        .map(|f| (heard[f] - tone[TARGET + f - jump]).abs())
        .fold(0.0_f32, f32::max);
    assert!(worst < 1e-5, "off the new place by {worst}");
    let loudest = heard.iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
    assert!(loudest <= 0.5 + 1e-4, "{loudest}: two places at once");
}

#[test]
fn a_locate_while_playing_is_declicked_rendered_whole() {
    a_locate_while_playing_is_declicked("declicked-whole", false);
}

#[test]
fn a_locate_while_playing_is_declicked_rendered_ahead() {
    a_locate_while_playing_is_declicked("declicked-ahead", true);
}

/// Old question 3, through delay compensation: a locate with a plug-in
/// late (1,000 there; 256 here) is faded where it is heard, the latency
/// after the jump, not where it was rendered.
fn a_locate_is_declicked_where_it_is_heard(name: &str, ahead: bool) {
    const AT: usize = 100;
    const TARGET: usize = 30_017;
    const LATE: usize = 256;
    let tone = sine(220.0, 0.5, 2.0);
    let mut edit = |s: &Song, b: usize| {
        if b == AT {
            let health = s.engine.audio_health().unwrap();
            assert_eq!(health.ahead_restarts > 0, ahead, "check the path before jumping");
            assert_eq!(health.ahead_underruns, 0);
            s.transport(TransportAction::Seek {
                seconds: TARGET as f64 / f64::from(SR),
            });
        }
    };
    let song = song(name, &[("Snare", tone.clone()), ("Kick", vec![0.0; 4])], &["Kick"], LATE as u32);
    let heard = play(&song, ahead, 160, &mut edit);
    let jump = AT * BLOCK;
    let (at, step) = worst_step(&heard, 20 * BLOCK, heard.len());
    assert!(
        step < SMOOTH,
        "a click of {step} at frame {at} (the locate at {jump}, heard at {})",
        jump + LATE
    );
    // (Old Studio: up to `jump + LATE - DECLICK_FRAMES`, where its fade
    // began; here the fade begins at `jump + LATE`.)
    let worst = (jump..jump + LATE)
        .map(|f| (heard[f] - tone[f - LATE]).abs())
        .fold(0.0_f32, f32::max);
    assert!(worst < 1e-5, "off the old place by {worst}");
    // Faded in after the splice (the jump plus the latency plus the fade;
    // old Studio's at the jump plus the latency, whole again from
    // `jump + LATE + DECLICK_FRAMES`), then the new place, frame for frame.
    let from = jump + LATE + 2 * DECLICK_FRAMES;
    let worst = (from..heard.len())
        .map(|f| (heard[f] - tone[TARGET + f - jump - LATE]).abs())
        .fold(0.0_f32, f32::max);
    assert!(worst < 1e-5, "off the new place by {worst}");
}

#[test]
fn a_locate_is_declicked_where_it_is_heard_rendered_whole() {
    a_locate_is_declicked_where_it_is_heard("heard-whole", false);
}

#[test]
fn a_locate_is_declicked_where_it_is_heard_rendered_ahead() {
    a_locate_is_declicked_where_it_is_heard("heard-ahead", true);
}

/// What leaves for another machine says where in the song each frame is:
/// the snare's samples are their own places, so a frame that says it's
/// sample 96,000 must hold 96,000. With 200 frames of latency beside it,
/// through a locate and a stop, whole and ahead; and it's what the device
/// was handed, bit for bit.
#[test]
fn the_sound_that_leaves_says_which_sample_of_the_song_each_frame_is() {
    const SCALE: f32 = 1.0 / (1 << 20) as f32;
    let places: Vec<f32> = (0..5 * SR).map(|n| n as f32 * SCALE).collect();
    let silence = vec![0.0; places.len()];
    for ahead in [false, true] {
        let song = song(
            &format!("outgoing-{ahead}"),
            &[("Kick", silence.clone()), ("Snare", places.clone())],
            &["Kick"],
            200,
        );
        let mut reader = song.engine.outgoing.read();
        let mut pieces = Vec::new();
        let device = play(&song, ahead, 600, &mut |song, b| {
            match b {
                200 => song.transport(TransportAction::Seek { seconds: 2.0 }),
                500 => song.transport(TransportAction::Stop),
                _ => {}
            }
            pieces.extend(std::iter::from_fn(|| reader.take(BLOCK)));
        });
        pieces.extend(std::iter::from_fn(|| reader.take(BLOCK)));
        assert!(pieces.iter().all(|piece| piece.missed == 0));
        let left: Vec<f32> = pieces.iter().flat_map(|piece| piece.samples.iter().step_by(2).copied()).collect();
        assert_eq!(left.len(), device.len(), "ahead {ahead}");
        assert!(
            left.iter().zip(&device).all(|(a, b)| a.to_bits() == b.to_bits()),
            "ahead {ahead}: what leaves is what the device was handed"
        );
        let marks: Vec<live_tap::Mark> = pieces.iter().flat_map(|piece| piece.marks.iter().copied()).collect();
        let begun = pieces[0].clock;
        // Fading at a start, a jump and a stop, a sample isn't its place.
        let fades: Vec<u64> = marks
            .windows(2)
            .filter(|pair| pair[0].at(pair[1].clock) != pair[1])
            .map(|pair| pair[1].clock)
            .chain([marks[0].clock])
            .collect();
        let (mut checked, mut after_the_jump) = (0, 0);
        for (k, sample) in left.iter().enumerate() {
            let clock = begun + k as u64;
            let Some(mark) = marks.iter().rfind(|mark| mark.clock <= clock) else {
                continue;
            };
            let near = |at: &u64| clock.abs_diff(*at) <= 2 * transport::DECLICK_FRAMES;
            if !mark.playing() || fades.iter().any(near) {
                continue;
            }
            assert_eq!(f64::from(sample / SCALE), mark.at(clock).position, "ahead {ahead}, frame {clock}");
            checked += 1;
            after_the_jump += usize::from(mark.position >= 96_000.0);
        }
        assert!(
            checked > 450 * BLOCK && after_the_jump > 280 * BLOCK,
            "ahead {ahead}: {checked}, {after_the_jump}"
        );
    }
}

#[test]
fn a_guarded_locate_preserves_the_export_byte_for_byte() {
    let song = song(
        "locate-export",
        &[("Kick", sine(220., 0.4, 1.)), ("Snare", sine(440., 0.2, 1.))],
        &["Kick"],
        200,
    );
    let (before, frames) = song.engine.render_song_wav().unwrap();
    assert!(frames >= u64::from(SR));
    let _ = play(&song, true, 80, &mut |song, b| {
        if b == 30 {
            song.transport(TransportAction::Seek { seconds: 0.5 });
        }
    });
    let (after, rendered) = song.engine.render_song_wav().unwrap();
    assert_eq!(frames, rendered);
    assert!(before == after, "the exported WAV changed");
}
