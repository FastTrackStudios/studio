//! The web engine sounds like the desktop engine: the fixture session
//! rendered by both, from the start, nulls.
//!
//! Also what the browser test checks against: `examples/fixture.rs` writes
//! the desktop's render beside the session for it.

use std::path::Path;

use crate::{Command, WebEngine, media::CHUNK};
use chart_playback::ChartPiano;
use media::MediaId;
use project::Project as _;
use project::ProjectState;
use studio_engine::{Config, Output};
use transport::{Transport as _, TransportAction};

/// The desktop engine's render of the session in `folder`, and its project.
pub fn desktop(folder: &Path) -> (ProjectState, Vec<f32>) {
    desktop_with(folder, Vec::new(), None)
}

/// [`desktop`], `more` done to the project, its chart played by `piano`.
/// With one, the engine has the built-in instruments of Studio's assembly.
pub(super) fn desktop_with(folder: &Path, more: Vec<project::ProjectAction>, piano: Option<ChartPiano>) -> (ProjectState, Vec<f32>) {
    song_fixture::write_media(folder);
    let mut actions = song_fixture::session();
    let config = Config {
        output: Output::Offline,
        ..Config::default()
    };
    // The built-in instruments and effects where something is played on one.
    let engine = if more.is_empty() {
        studio_engine::start(config).unwrap()
    } else {
        studio_engine::start_with_effects(config, studio_assembly::built_in_effects()).unwrap()
    };
    engine.new_session(folder).unwrap();
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    actions.extend(more);
    engine.project.execute_all(actions).unwrap();
    engine.play_chart(piano);
    engine.transport.execute(TransportAction::Play).unwrap();
    let mut samples = Vec::new();
    engine.render_into(song_fixture::FRAMES, &mut samples).unwrap();
    (engine.project.state(), samples)
}

/// Each media file's channels and interleaved samples.
pub(super) fn files(folder: &Path) -> Vec<(MediaId, u16, Vec<f32>)> {
    song_fixture::MEDIA
        .iter()
        .chain([&song_fixture::REFERENCE_MEDIA])
        .map(|name| {
            let mut reader = hound::WavReader::open(folder.join(name)).unwrap();
            let channels = reader.spec().channels;
            (
                MediaId::from(*name),
                channels,
                reader.samples::<f32>().map(Result::unwrap).collect(),
            )
        })
        .collect()
}

fn chunk(samples: &[f32], channels: u16, chunk: u64) -> Box<[f32]> {
    let size = CHUNK as usize * usize::from(channels);
    samples.chunks(size).nth(chunk as usize).unwrap_or(&[]).into()
}

/// The web engine's render of `project`, its media landed as the page
/// would land it: each file described, then each chunk the engine asks
/// for handed over `delay` blocks later.
fn web(folder: &Path, project: &ProjectState, delay: usize) -> (Vec<f32>, u64) {
    web_with(folder, project, delay, |_| {})
}

/// [`web`], the engine told what `ask` tells it before it plays.
pub(super) fn web_with(folder: &Path, project: &ProjectState, delay: usize, ask: impl FnOnce(&mut WebEngine)) -> (Vec<f32>, u64) {
    let media = files(folder);
    let mut engine = WebEngine::new(song_fixture::RATE).unwrap();
    for (id, channels, samples) in &media {
        engine.media.describe(
            id.clone(),
            *channels,
            samples.len() as u64 / u64::from(*channels),
            song_fixture::RATE,
        );
    }
    let mut asked: Vec<(usize, MediaId, u64)> = Vec::new();
    let mut serve = |engine: &mut WebEngine, block: usize| {
        asked.extend(engine.media.wants().into_iter().map(|(id, n)| (block + delay, id, n)));
        asked.retain(|(due, id, n)| {
            if *due > block {
                return true;
            }
            let (_, channels, samples) = media.iter().find(|(each, ..)| each == id).unwrap();
            engine.media.land(id, *n, chunk(samples, *channels, *n));
            false
        });
    };
    // The first chunks, asked for as each file is described, land before
    // the project loads (the page waits for them).
    for (id, n) in engine.media.wants() {
        let (_, channels, samples) = media.iter().find(|(each, ..)| *each == id).unwrap();
        engine.media.land(&id, n, chunk(samples, *channels, n));
    }
    engine.load(project.clone()).unwrap();
    ask(&mut engine);
    engine.command(Command::Transport(TransportAction::Play)).unwrap();
    let mut samples = Vec::new();
    let mut block = 0;
    while (samples.len() as u64) < song_fixture::FRAMES * 2 {
        serve(&mut engine, block);
        samples.extend(engine.render_interleaved(128, 128));
        block += 1;
    }
    let underruns = engine.report().underruns;
    (samples, underruns)
}

fn furthest(a: &[f32], b: &[f32]) -> (f32, usize) {
    a.iter().zip(b).enumerate().fold(
        (0.0, 0),
        |(most, at), (k, (x, y))| if (x - y).abs() > most { ((x - y).abs(), k) } else { (most, at) },
    )
}

#[test]
fn the_web_engine_nulls_against_the_desktop_engine() {
    let folder = tempfile::tempdir().unwrap();
    let (project, reference) = desktop(folder.path());
    let loudest = reference.iter().fold(0.0f32, |most, s| most.max(s.abs()));
    assert!(loudest > 0.1, "the desktop plays the session: {loudest}");
    let (samples, underruns) = web(folder.path(), &project, 4);
    assert_eq!(samples.len(), reference.len());
    let (difference, at) = furthest(&samples, &reference);
    eprintln!("furthest apart: {difference} at frame {}", at / 2);
    assert!(difference < 1e-6, "nulls: {difference} at frame {} (channel {})", at / 2, at % 2);
    assert_eq!(underruns, 0, "every chunk landed in time");
}

/// Each thing a song can have, on its own: what the desktop makes of it, the
/// web makes of it, and it is heard (or silent, where a part is).
#[test]
fn every_part_of_a_song_is_the_desktop_s() {
    let (_, base) = desktop(tempfile::tempdir().unwrap().path());
    let mut wrong = Vec::new();
    for part in song_fixture::Part::ALL {
        let folder = tempfile::tempdir().unwrap();
        let (project, reference) = desktop_with(folder.path(), part.actions(), None);
        let (samples, underruns) = web(folder.path(), &project, 4);
        let (difference, at) = furthest(&samples, &reference);
        let (changes, _) = furthest(&reference, &base);
        eprintln!("{part:?}: {difference} from the desktop's, which it changes by {changes}");
        let quiet = part == song_fixture::Part::Reference || part == song_fixture::Part::Tempo;
        if difference >= 1e-6 || underruns > 0 || (changes > 1e-3) == quiet {
            wrong.push(format!(
                "{part:?}: {difference} at frame {}, {underruns} underruns, changed {changes}",
                at / 2
            ));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Heard by its reference (Ignition, the site, a phone's Session): the
/// recording itself, sample for sample, on the web as on the desktop.
#[test]
fn a_song_heard_by_its_reference_is_the_recording_alone() {
    use song_fixture::{Part, REFERENCE_MEDIA};
    let folder = tempfile::tempdir().unwrap();
    let (_, _, recording) = {
        song_fixture::write_media(folder.path());
        files(folder.path()).into_iter().find(|(id, ..)| id.0 == REFERENCE_MEDIA).unwrap()
    };
    let recording = &recording[..song_fixture::FRAMES as usize * 2];
    let heard = |parts: &[Part]| {
        let song = song_fixture::project(parts);
        reference_playback::reference_playback(&song, |kind| matches!(kind, "audio" | "midi"), false)
    };
    let (alone, _) = web(folder.path(), &heard(&[Part::Reference, Part::Tone, Part::Folder]), 4);
    // Past the hundredths of a second any song comes in by from its start.
    let in_at = song_fixture::RATE as usize / 50 * 2;
    let apart = furthest(&alone[in_at..], &recording[in_at..]);
    assert!(apart.0 < 1e-6, "{apart:?} from the recording");

    // With all a song can have, what the desktop plays of it.
    let engine = studio_engine::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .unwrap();
    engine.hear(setlist::Hearing::Reference).unwrap();
    engine.play_project(&song_fixture::project(&Part::ALL), folder.path()).unwrap();
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    let mut desktop = Vec::new();
    engine.render_into(song_fixture::FRAMES, &mut desktop).unwrap();
    let (all, _) = web(folder.path(), &heard(&Part::ALL), 4);
    assert!(
        furthest(&all, &desktop).0 < 1e-6,
        "{:?} from the desktop's",
        furthest(&all, &desktop)
    );
}

#[test]
fn a_chunk_late_plays_as_silence_and_is_counted() {
    let folder = tempfile::tempdir().unwrap();
    let (project, _) = desktop(folder.path());
    // Chunks land three seconds after they're asked for: past the
    // windows' read-ahead.
    let (samples, underruns) = web(folder.path(), &project, 3 * 48_000 / 128);
    assert!(underruns > 0, "late chunks are underruns");
    assert!(samples.iter().any(|s| s.abs() > 0.01), "what landed in time plays");
}

#[test]
fn a_recording_described_once_its_song_plays_is_heard_and_forgotten_is_let_go() {
    let folder = tempfile::tempdir().unwrap();
    let (project, _) = desktop(folder.path());
    let mut engine = WebEngine::new(song_fixture::RATE).unwrap();
    engine.load(project).unwrap();
    engine.command(Command::Transport(TransportAction::Play)).unwrap();
    let loud = |samples: &[f32]| samples.iter().fold(0.0f32, |most, s| most.max(s.abs()));
    assert_eq!(
        loud(&engine.render_interleaved(4800, 128)),
        0.0,
        "nobody has said what its recordings are"
    );
    let media = files(folder.path());
    for (id, channels, samples) in &media {
        let frames = samples.len() as u64 / u64::from(*channels);
        engine.describe(id.clone(), *channels, frames, song_fixture::RATE).unwrap();
        for n in 0..frames.div_ceil(CHUNK) {
            engine.media.land(id, n, chunk(samples, *channels, n));
        }
    }
    // Past the next hit of the drums.
    assert!(loud(&engine.render_interleaved(24_000, 128)) > 0.1, "heard, still playing");
    engine.load(ProjectState::default()).unwrap();
    for (id, ..) in &media {
        engine.media.forget(id);
    }
    engine.render_interleaved(4800, 128);
    assert!(engine.media.wants().is_empty(), "nothing more is asked for");
}

#[test]
fn a_mixer_edit_sounds_on_the_next_block() {
    let folder = tempfile::tempdir().unwrap();
    let (project, _) = desktop(folder.path());
    let mut engine = WebEngine::new(song_fixture::RATE).unwrap();
    for (id, channels, samples) in files(folder.path()) {
        engine
            .media
            .describe(id.clone(), channels, samples.len() as u64 / u64::from(channels), song_fixture::RATE);
        for n in 0..(samples.len() as u64 / u64::from(channels)).div_ceil(CHUNK) {
            engine.media.land(&id, n, chunk(&samples, channels, n));
        }
    }
    engine.load(project).unwrap();
    engine.command(Command::Transport(TransportAction::Play)).unwrap();
    let loud = |samples: &[f32]| samples.iter().fold(0.0f32, |most, s| most.max(s.abs()));
    assert!(loud(&engine.render_interleaved(4800, 128)) > 0.1);
    engine
        .command_json(r#"{"project": {"action": "mute_all", "muted": true}}"#)
        .unwrap();
    let after = engine.render_interleaved(4800, 128);
    // The faders ramp to silence; after that, nothing.
    assert!(loud(&after[2400..]) < 1e-6, "muted: {}", loud(&after[2400..]));
    let report = engine.report();
    assert!(report.transport.playing && report.seconds > 0.19, "{report:?}");
}
