//! Rendering: a whole-song master render is pinned to the bytes the
//! engine produced before the render service (so the reference set stays
//! as it is), and the render service's files hold what the engine plays.

use super::instruments::{add_block, effect_block};
use super::studio_parts;
use std::path::Path;

use render::Listening as _;

use crate::{Config, Engine, EngineAction, Output};
use audio_item::AudioItem;
use item::{ItemAction, ItemId};
use mixer::{MixerAction, StripId};
use project::{Project as _, ProjectAction};
use track::{Track, TrackAction, TrackId};

const RATE: u32 = 48_000;

fn offline() -> Engine {
    studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output always opens")
}

pub(super) fn write(path: &Path, samples: &[f32]) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).expect("create the wav");
    for s in samples {
        writer.write_sample(*s).expect("write");
    }
    writer.finalize().expect("finish the wav");
}

fn run(engine: &Engine, action: ProjectAction) {
    engine.execute(EngineAction::Project(action)).expect("a project action");
}

/// A small song in `dir`: a decaying 220 Hz tone on track 1 from 0.25 s,
/// a 330 Hz one on track 2 from 0.5 s at half volume panned left, and a
/// marker at 2 s (past the items: the song ends there).
fn small_song(dir: &Path) -> Engine {
    let engine = offline();
    build(&engine, dir);
    engine
}

/// [`small_song`]'s tracks, items, mix and marker, made in `engine`.
fn build(engine: &Engine, dir: &Path) {
    let tone = |hz: f64, seconds: f64| -> Vec<f32> {
        (0..(seconds * f64::from(RATE)) as usize)
            .map(|n| {
                let t = n as f64 / f64::from(RATE);
                ((std::f64::consts::TAU * hz * t).sin() * (-2.0 * t).exp() * 0.5) as f32
            })
            .collect()
    };
    for (id, name, hz, at) in [(1, "One", 220.0, 0.25), (2, "Two", 330.0, 0.5)] {
        let path = dir.join(format!("{name}.wav"));
        write(&path, &tone(hz, 1.2));
        run(
            engine,
            ProjectAction::Track(TrackAction::AddTrack {
                track: Track::new(TrackId(id), name),
            }),
        );
        let item = AudioItem::new(path.display().to_string()).item(ItemId(id), TrackId(id), at, 1.2);
        run(engine, ProjectAction::Item(ItemAction::AddItem { item }));
    }
    run(
        engine,
        ProjectAction::Mixer(MixerAction::SetVolume {
            id: StripId::Track(TrackId(2)),
            gain: 0.5,
        }),
    );
    run(
        engine,
        ProjectAction::Mixer(MixerAction::SetPan {
            id: StripId::Track(TrackId(2)),
            pan: -0.5,
        }),
    );
    run(
        engine,
        ProjectAction::Marker(marker::MarkerAction::AddMarker {
            marker: marker::Marker::new(marker::MarkId(1), 2.0, "Out"),
        }),
    );
}

/// FNV-1a, 64-bit: a file's fingerprint.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// What `render_song_wav` gave for [`small_song`] before the render
/// service took it over (`rw/render-listen`'s first commit): its frames,
/// and its bytes' fingerprint.
const PINNED: (u64, u64) = (96_000, 0x8b49_c7d5_6241_3e4d);

#[test]
fn a_whole_song_master_render_is_the_bytes_it_always_was() {
    let dir = tempfile::tempdir().expect("a folder");
    let engine = small_song(dir.path());
    let (wav, frames) = engine.render_song_wav().expect("a render");
    // The current writer reserves space for RF64. Pin that file too,
    // then put its samples through the original writer for the old pin.
    assert_eq!((frames, fnv(&wav)), (96_000, 0x30dc_a5cd_2ec1_d3af));
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).unwrap();
    let mut legacy = std::io::Cursor::new(Vec::new());
    let mut writer = hound::WavWriter::new(&mut legacy, reader.spec()).unwrap();
    for sample in reader.samples::<f32>() {
        writer.write_sample(sample.unwrap()).unwrap();
    }
    writer.finalize().unwrap();
    assert_eq!((frames, fnv(legacy.get_ref())), PINNED);
}

/// Only a stem or a track alone frees a locked fader, and in its own copy:
/// the whole song goes out as it stands, and the locks stay on in the song.
#[test]
fn a_whole_song_with_its_faders_locked_is_the_same_bytes() {
    let dir = tempfile::tempdir().expect("a folder");
    let engine = small_song(dir.path());
    let (open, _) = engine.render_song_wav().expect("a render");
    let strips = [StripId::Track(TrackId(1)), StripId::Track(TrackId(2)), StripId::MASTER];
    for id in strips {
        run(
            &engine,
            ProjectAction::Mixer(MixerAction::SetVolumeLocked {
                id,
                locked: true,
                level: None,
            }),
        );
    }
    let (locked, _) = engine.render_song_wav().expect("a render");
    assert!(open == locked, "the same bytes");
    let song = engine.project.state();
    assert!([1, 2].iter().all(|id| song.mixer.strip(TrackId(*id)).volume_locked), "still locked");
}

/// A WAV file's samples.
pub(super) fn samples(path: &Path) -> Vec<f32> {
    hound::WavReader::open(path).unwrap().samples::<f32>().map(Result::unwrap).collect()
}

pub(super) fn render_mix(engine: &Engine, request: render::RenderRequest) -> Vec<render::RenderedFile> {
    engine
        .listening
        .render_mix(render::RenderMix {
            request,
            change: Vec::new(),
            bypass_signal: false,
            exact: true,
            full: false,
        })
        .expect("a render")
}

/// [`small_song`] in a session in `dir`, so renders go beside it.
pub(super) fn session(dir: &Path) -> Engine {
    std::fs::create_dir_all(dir).unwrap();
    let engine = offline();
    engine.new_session(&dir.join("Song")).expect("a session");
    build(&engine, dir);
    engine
}

#[test]
fn stems_sum_to_the_master_and_a_region_is_its_span_of_the_whole_song() {
    let dir = tempfile::tempdir().unwrap();
    let engine = session(dir.path());
    let folder = dir.path().join("Song");
    let master = render_mix(&engine, render::RenderRequest::default());
    assert_eq!((master[0].path.as_str(), master[0].frames), ("Renders/Song.wav", 96_000));
    let stems = render_mix(
        &engine,
        render::RenderRequest {
            source: render::Source::Stems {
                tracks: [TrackId(1), TrackId(2)].into(),
            },
            naming: render::Naming {
                folder: "Stems".into(),
                pattern: "$track".into(),
            },
            ..render::RenderRequest::default()
        },
    );
    let whole = samples(&folder.join(&master[0].path));
    let (one, two) = (samples(&folder.join(&stems[0].path)), samples(&folder.join(&stems[1].path)));
    let worst = whole
        .iter()
        .zip(one.iter().zip(&two))
        .map(|(m, (a, b))| (m - (a + b)).abs())
        .fold(0.0_f32, f32::max);
    eprintln!("stems against the master: worst {worst:e}");
    assert_eq!(worst, 0.0, "nothing nonlinear on the master: the stems sum to it exactly");
    let span = render_mix(
        &engine,
        render::RenderRequest {
            range: render::Range::Span { from: 0.5, to: 1.5 },
            naming: render::Naming {
                folder: "Span".into(),
                pattern: "$project".into(),
            },
            ..render::RenderRequest::default()
        },
    );
    assert_eq!(
        samples(&folder.join(&span[0].path))[..],
        whole[2 * 24_000..2 * 72_000],
        "0.5 s to 1.5 s, sample for sample"
    );
}

/// What a track's effects are at by a passage is what they are at there when
/// the song plays from its start: a compressor held down by a steady tone is
/// held down from the passage's first sample, not caught attacking.
#[test]
fn a_passage_of_a_compressed_track_is_the_one_the_whole_song_has() {
    let dir = tempfile::tempdir().unwrap();
    let engine = session(dir.path());
    let folder = dir.path().join("Song");
    let path = dir.path().join("Long.wav");
    let tone = |n: usize| ((std::f64::consts::TAU * 220.0 * n as f64 / f64::from(RATE)).sin() * 0.8) as f32;
    write(&path, &(0..8 * RATE as usize).map(tone).collect::<Vec<_>>());
    let item = AudioItem::new(path.display().to_string()).item(ItemId(50), TrackId(1), 2.0, 8.0);
    run(&engine, ProjectAction::Item(ItemAction::AddItem { item }));
    let track = effect_chains::Owner::Track(TrackId(1));
    run(&engine, add_block(track, effect_block(10, "fts:comp", "Compressor")));
    let whole = render_mix(&engine, render::RenderRequest::default());
    let request = render::RenderRequest {
        range: render::Range::Span { from: 8.0, to: 9.0 },
        naming: render::Naming {
            folder: "Span".into(),
            pattern: "$project".into(),
        },
        ..render::RenderRequest::default()
    };
    let span = samples(&folder.join(&render_mix(&engine, request)[0].path));
    let whole = samples(&folder.join(&whole[0].path));
    let there = &whole[2 * 8 * 48_000..2 * 9 * 48_000];
    let worst = there.iter().zip(&span).map(|(a, b)| (a - b).abs()).fold(0.0_f32, f32::max);
    let peak = there.iter().fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
    eprintln!("the passage against the song: worst {worst:e}, peak {peak}");
    assert_eq!(span.len(), there.len());
    assert!(peak > 0.1 && peak < 0.75, "heard, and held down: {peak}");
    assert!(worst < 1e-3, "60 dB under the song: {worst:e}");
}

/// A track alone is what it was before anything was done to its folder; a
/// stem has the folder in it.
#[test]
fn a_track_rendered_alone_has_nothing_of_its_folder_and_a_stem_has() {
    let dir = tempfile::tempdir().unwrap();
    let engine = session(dir.path());
    let folder = dir.path().join("Song");
    let made = |pattern: &str, source| {
        let naming = render::Naming {
            folder: "Out".into(),
            pattern: format!("{pattern} $track"),
        };
        let request = render::RenderRequest {
            source,
            naming,
            ..render::RenderRequest::default()
        };
        let files = render_mix(&engine, request);
        files.iter().map(|file| samples(&folder.join(&file.path))).collect::<Vec<_>>()
    };
    let tracks = || [TrackId(1), TrackId(2)].into();
    let before = made("before", render::Source::Stems { tracks: tracks() });
    assert!(
        before.iter().all(|track| track.iter().any(|sample| sample.abs() > 0.05)),
        "both are heard"
    );

    let bus = Track::new(TrackId(3), "Bus");
    run(&engine, ProjectAction::Track(TrackAction::AddTrack { track: bus }));
    // The bus first, then what's in it.
    for (to, id, parent) in [(0, 3, None), (1, 1, Some(TrackId(3))), (2, 2, Some(TrackId(3)))] {
        let id = TrackId(id);
        run(&engine, ProjectAction::Track(TrackAction::MoveTrack { id, to, parent }));
    }
    let gain = |id, gain| run(&engine, ProjectAction::Mixer(MixerAction::SetVolume { id, gain }));
    gain(StripId::Track(TrackId(3)), 0.25);
    gain(StripId::Master(mixer::MasterWord::Master), 0.5);
    // Faders locked against a hand are no bar to a render.
    for id in [StripId::Track(TrackId(1)), StripId::Track(TrackId(3))] {
        run(
            &engine,
            ProjectAction::Mixer(MixerAction::SetVolumeLocked {
                id,
                locked: true,
                level: None,
            }),
        );
    }

    assert_eq!(made("alone", render::Source::Alone { tracks: tracks() }), before);
    let stems = made("stem", render::Source::Stems { tracks: tracks() });
    let folded: Vec<Vec<f32>> = before
        .iter()
        .map(|track| track.iter().map(|sample| sample * 0.125).collect())
        .collect();
    assert_eq!(stems, folded, "a stem is as loud as in the mix");
}

#[test]
fn a_stretch_is_copied_without_the_items_far_from_it_and_sounds_as_in_the_whole_song() {
    let dir = tempfile::tempdir().unwrap();
    let engine = session(dir.path());
    let folder = dir.path().join("Song");
    let path = dir.path().join("One.wav").display().to_string();
    // A cut-up track: a piece every half second from 4 s to 24 s, and one held
    // from before the stretch to past it.
    for n in 0..40_u32 {
        let mut item = AudioItem::new(path.clone()).item(ItemId(u64::from(100 + n)), TrackId(1), 4.0 + 0.5 * f64::from(n), 0.5);
        item.offset = 0.1;
        run(&engine, ProjectAction::Item(ItemAction::AddItem { item }));
    }
    let held = AudioItem::new(path).item(ItemId(200), TrackId(2), 13.6, 1.2);
    run(&engine, ProjectAction::Item(ItemAction::AddItem { item: held }));
    let near = crate::mixdown::sounding(engine.project.state(), 14.0, 15.0);
    let kept: Vec<u64> = near.items.all().iter().map(|item| item.id.0).filter(|id| *id < 200).collect();
    assert_eq!(kept, (115..=126).collect::<Vec<_>>(), "2 s either side, touching ones with them");
    assert!(near.items.get(ItemId(200)).is_some());
    // An instrument plays the stretch as it does in the whole song: with the
    // program change and the notes before it, and those after it, which say
    // that a sampler has a part of its own.
    let mut with_midi = engine.project.state();
    for (id, at) in [(300, 1.0), (301, 30.0)] {
        with_midi = with_midi
            .apply(&ProjectAction::Item(ItemAction::AddItem {
                item: item::Item::new(ItemId(id), TrackId(2), midi_item::KIND, at, 1.0),
            }))
            .unwrap();
    }
    let near = crate::mixdown::sounding(with_midi, 14.0, 15.0);
    assert!(near.items.get(ItemId(300)).is_some() && near.items.get(ItemId(301)).is_some());
    let whole = render_mix(&engine, render::RenderRequest::default());
    let span = render_mix(
        &engine,
        render::RenderRequest {
            range: render::Range::Span { from: 14.0, to: 15.0 },
            naming: render::Naming {
                folder: "Span".into(),
                pattern: "$project".into(),
            },
            ..render::RenderRequest::default()
        },
    );
    let whole = samples(&folder.join(&whole[0].path));
    let there = &whole[2 * 14 * 48_000..2 * 15 * 48_000];
    assert!(there.iter().any(|s| s.abs() > 0.1));
    assert_eq!(samples(&folder.join(&span[0].path))[..], *there, "sample for sample");
}

#[test]
fn a_render_while_playing_changes_nothing_that_is_heard() {
    let dir = tempfile::tempdir().unwrap();
    let (playing, alone) = (session(&dir.path().join("a")), session(&dir.path().join("b")));
    for engine in [&playing, &alone] {
        engine.execute(EngineAction::Transport(transport::TransportAction::Play)).unwrap();
    }
    let before = (playing.render_wav(24_000).unwrap(), alone.render_wav(24_000).unwrap());
    assert_eq!(before.0, before.1);
    render_mix(&playing, render::RenderRequest::default());
    let after = (playing.render_wav(48_000).unwrap(), alone.render_wav(48_000).unwrap());
    assert!(
        after.0 == after.1,
        "the engine that rendered plays on exactly as the one that didn't"
    );
}

/// How fast a render runs, against real time: a speed, which is the
/// machine's (its load, the build profile), so it's run on purpose.
#[test]
#[ignore = "a speed, not a behaviour: run in release on an idle machine, `cargo test --release -p studio-engine --lib render::how_fast -- --ignored --nocapture`, and record it in PERF.md"]
fn how_fast_a_render_is() {
    let dir = tempfile::tempdir().unwrap();
    let small = session(dir.path());
    let t = std::time::Instant::now();
    let files = render_mix(&small, render::RenderRequest::default());
    let small_x = files[0].frames as f64 / f64::from(RATE) / t.elapsed().as_secs_f64();
    // Sixteen tracks of ten seconds each.
    let big = offline();
    big.new_session(&dir.path().join("Big")).unwrap();
    for id in 1..=16_u64 {
        let tone: Vec<f32> = (0..10 * RATE as usize)
            .map(|n| ((n as f64 * 0.01 * id as f64).sin() * 0.05) as f32)
            .collect();
        let path = dir.path().join(format!("t{id}.wav"));
        write(&path, &tone);
        run(
            &big,
            ProjectAction::Track(TrackAction::AddTrack {
                track: Track::new(TrackId(id), format!("T{id}")),
            }),
        );
        let item = AudioItem::new(path.display().to_string()).item(ItemId(id), TrackId(id), 0.0, 10.0);
        run(&big, ProjectAction::Item(ItemAction::AddItem { item }));
    }
    let t = std::time::Instant::now();
    let files = render_mix(&big, render::RenderRequest::default());
    let big_x = files[0].frames as f64 / f64::from(RATE) / t.elapsed().as_secs_f64();
    eprintln!("render speed: small {small_x:.0}x real time, 16 tracks x 10 s {big_x:.0}x");
    assert!(small_x > 1.0 && big_x > 1.0);
}

/// Arguments for every listening name: a name added without a line here
/// fails until it's answered (and given one) or listed as waiting in
/// `render_engine::WAITING`.
fn sample(name: &str) -> Option<serde_json::Value> {
    use serde_json::json;
    let span = json!({"from": 0.0, "to": 1.0});
    Some(match name {
        "listen.listen" => json!({"points": [{"track": 1}, {"track": 2, "at": "pre_fx"}], "span": span}),
        "listen.listen_hits" => json!({"sum": 1, "mics": [1, 2], "hits": [0.3, 0.6]}),
        "listen.align_mics" => json!({"sum": 1, "mics": [1, 2], "hits": [0.3, 0.6]}),
        "listen.trace_sound" => json!({"tracks": [1]}),
        "listen.compare" => json!({"span":span}),
        "listen.compare_sounds" => json!({"b": {"file": {"path": "Renders/Other.wav"}}}),
        "listen.measure_mix" => json!({"tracks": [1], "span": span}),
        "listen.render_points" => json!({"points": [{"track": 2}], "span": span}),
        "listen.render_mix" => json!({"request": {}}),
        "listen.read_track_samples" => json!({"track": 1, "span": {"from": 0.0, "to": 0.5}}),
        "listen.read_track_peaks" => json!({"track": 1, "span": span}),
        "listen.set_listen_cache_limit" => json!({"limit_mb": 10}),
        "listen.open_live_tap" | "listen.close_live_tap" => json!({"point": {"track": 1}}),
        "listen.album" => json!({"command": {"op": "read"}}),
        "listen.start_bounce" => json!({"tail_ms": 0}),
        "listen.read_bounce" => json!({}),
        "listen.start_render" => json!({"request": {}}),
        "listen.read_render" | "listen.list_renders" | "listen.export_render_page" => json!({}),
        "listen.cancel_render" => json!({"id": 1}),
        "listen.audition" => json!({"command": {"op": "stop"}}),
        "listen.open_render" => json!({"path": "Renders/Kept.render.json"}),
        "listen.read_live_taps"
        | "listen.read_listen_cache"
        | "listen.forget_listen_cache"
        | "listen.measure_sections"
        | "listen.analyze_song" => json!({}),
        // The engine's, not the render engine's: it needs a setlist store (tests/setlist_analysis.rs).
        "listen.analyze_setlist" => return Some(json!(null)),
        _ => return None,
    })
}

#[test]
fn every_listening_name_is_answered_or_waits_with_its_reason() {
    use actions::{Action, ActionError, Refusal, Request};
    let names: Vec<String> = actions::CATALOG
        .iter()
        .filter(|e| e.name.contract == "listen")
        .map(|e| e.name.to_string())
        .collect();
    assert_eq!(names.len(), 30);
    let dir = tempfile::tempdir().unwrap();
    let engine = session(dir.path());
    // A report kept beside the song's files, for `listen.open_render` to
    // open: one started here, written as a finished render keeps it.
    let started = engine
        .listening
        .start_render(render::RenderMix {
            request: render::RenderRequest::default(),
            change: Vec::new(),
            bypass_signal: false,
            exact: false,
            full: false,
        })
        .unwrap();
    std::fs::create_dir_all(dir.path().join("Song/Renders")).unwrap();
    std::fs::write(
        dir.path().join("Song/Renders/Kept.render.json"),
        serde_json::to_string(&started).unwrap(),
    )
    .unwrap();
    // A file for `listen.compare_sounds` to hold the song against.
    let other: Vec<f32> = (0..2 * RATE).map(|n| (n as f32 * 0.05).sin() * 0.2).collect();
    write(&dir.path().join("Song/Renders/Other.wav"), &other);
    let mut problems = Vec::new();
    for name in &names {
        let Some(mut value) = sample(name) else {
            problems.push(format!(
                "{name}: no sample here: answer it and give it one, or list it in render_engine::WAITING"
            ));
            continue;
        };
        if value.is_null() {
            continue;
        }
        value["action"] = serde_json::json!(name);
        let body: action_call::Value = serde_json::from_value(value).unwrap();
        let ran = engine.run(Request {
            by: session::Author::LOCAL,
            action: Action::from_value(body).unwrap_or_else(|why| panic!("{name}: {why}")),
        });
        if name == "listen.start_bounce" {
            engine.bounces.wait();
        }
        match (render_engine::waiting(name), ran) {
            (Some(_), Err(Refusal::Action(ActionError::NotServed { .. }))) => {}
            (Some(_), other) => problems.push(format!("{name}: listed as waiting, yet answered {other:?}")),
            (None, Ok(Some(_))) => {}
            (None, other) => problems.push(format!("{name}: answered {other:?}")),
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    assert!(dir.path().join("Song/Renders/Song.wav").exists() && dir.path().join("Song/Listen").exists());
}

/// The engine's listening, on a song of `tracks` and nothing else.
struct Listens(Engine);

fn listens(tracks: Vec<TrackId>) -> Listens {
    let engine = offline();
    for id in tracks {
        run(
            &engine,
            ProjectAction::Track(TrackAction::AddTrack {
                track: Track::new(id, format!("Track {}", id.0)),
            }),
        );
    }
    Listens(engine)
}

impl render::Listening for Listens {
    fn listen(&self, request: render::Listen) -> Result<render::Heard, render::ListenError> {
        self.0.listening.listen(request)
    }
    fn listen_hits(&self, request: render::ListenHits) -> Result<render::HitsHeard, render::ListenError> {
        self.0.listening.listen_hits(request)
    }
    fn compare_sounds(&self, request: render::CompareSounds) -> Result<render::SoundsCompared, render::ListenError> {
        self.0.listening.compare_sounds(request)
    }
    fn align_mics(&self, request: render::AlignMics) -> Result<render::Alignment, render::ListenError> {
        self.0.listening.align_mics(request)
    }
    fn measure_mix(&self, request: render::MeasureMix) -> Result<render::Measured, render::ListenError> {
        self.0.listening.measure_mix(request)
    }
    fn trace_sound(&self, request: render::TraceSound) -> Result<render::SoundTraced, render::ListenError> {
        self.0.listening.trace_sound(request)
    }
    fn measure_sections(&self) -> Result<render::SectionsMeasured, render::ListenError> {
        self.0.listening.measure_sections()
    }
    fn analyze_song(&self, request: render::AnalyzeSong) -> Result<render::SongAnalysis, render::ListenError> {
        self.0.listening.analyze_song(request)
    }
    fn render_points(&self, request: render::RenderPoints) -> Result<Vec<render::PointFile>, render::ListenError> {
        self.0.listening.render_points(request)
    }
    fn render_mix(&self, request: render::RenderMix) -> Result<Vec<render::RenderedFile>, render::ListenError> {
        self.0.listening.render_mix(request)
    }
    fn start_render(&self, request: render::RenderMix) -> Result<render::RenderReport, render::ListenError> {
        self.0.listening.start_render(request)
    }
    fn read_render(
        &self,
        id: Option<render::RenderId>,
        series: bool,
        file: Option<usize>,
    ) -> Result<render::RenderReport, render::ListenError> {
        self.0.listening.read_render(id, series, file)
    }
    fn cancel_render(&self, id: render::RenderId) -> bool {
        self.0.listening.cancel_render(id)
    }
    fn list_renders(&self) -> Vec<render::RenderReport> {
        self.0.listening.list_renders()
    }
    fn open_render(&self, path: String) -> Result<render::RenderReport, render::ListenError> {
        self.0.listening.open_render(path)
    }
    fn export_render_page(&self, id: Option<render::RenderId>, path: Option<String>) -> Result<String, render::ListenError> {
        self.0.listening.export_render_page(id, path)
    }
    fn open_live_tap(&self, point: render::Point, keep_s: Option<f64>) -> Result<render::TapState, render::ListenError> {
        self.0.listening.open_live_tap(point, keep_s)
    }
    fn close_live_tap(&self, point: render::Point) -> bool {
        self.0.listening.close_live_tap(point)
    }
    fn read_live_taps(&self, request: render::ReadTaps) -> Vec<render::TapReading> {
        self.0.listening.read_live_taps(request)
    }
    fn listen_cache(&self) -> render::ListenCache {
        self.0.listening.listen_cache()
    }
    fn set_listen_cache_limit(&self, limit_mb: Option<u64>) -> render::ListenCache {
        self.0.listening.set_listen_cache_limit(limit_mb)
    }
    fn forget_listen_cache(&self) -> render::ListenCache {
        self.0.listening.forget_listen_cache()
    }
    fn track_samples(&self, request: render::TrackSamples) -> Result<render::Samples, render::ListenError> {
        self.0.listening.track_samples(request)
    }
    fn track_peaks(&self, request: render::TrackPeaks) -> Result<render::Peaks, render::ListenError> {
        self.0.listening.track_peaks(request)
    }
}

// The listening service's promises, kept by the engine's own copies.
render_conformance::suite!(listens);

/// A REAPER project of four items on four tracks, a second apart, all
/// reading `Media/ramp.wav`: rate 2 without kept pitch (`PLAYRATE 2 0 0`);
/// +5 semitones with kept pitch (`PLAYRATE 1 1 5`); looped past its
/// media's end (`LOOP 1`); and stretch markers (`SM`) playing its first
/// quarter second over half a second; and a reversed SECTION take.
fn warped_rpp() -> String {
    let item = |position: f64, lines: &str| {
        format!(
            "    <ITEM\n      POSITION {position}\n      LENGTH 1\n{lines}\n      NAME it\n      <SOURCE WAVE\n        FILE \"Media/ramp.wav\"\n      >\n    >\n"
        )
    };
    let track = |n: u32, item: String| format!("  <TRACK\n    NAME \"T{n}\"\n{item}  >\n");
    let body = [
        track(1, item(0.0, "      PLAYRATE 2 0 0 -1 0 0.0025")),
        track(2, item(2.0, "      PLAYRATE 1 1 5 -1 0 0.0025")),
        track(3, item(4.0, "      LOOP 1")),
        track(4, item(6.0, "      SM 0 0\n      SM 0.5 0.25")),
        // A reversed take: its SECTION (the whole half second, MODE 2),
        // written from REAPER's chunk format, unverified against a file
        // REAPER saved (rpp-to-project's section.rs).
        track(
            5,
            "    <ITEM\n      POSITION 8\n      LENGTH 0.5\n      NAME it\n      <SOURCE SECTION\n        LENGTH 0.5\n        MODE 2\n        STARTPOS 0\n        <SOURCE WAVE\n          FILE \"Media/ramp.wav\"\n        >\n      >\n    >\n".to_string(),
        ),
    ]
    .concat();
    format!("<REAPER_PROJECT 0.1 \"7.0\" 0\n{body}>\n")
}

#[test]
fn a_reaper_file_s_rate_pitch_loop_and_stretch_markers_open_and_play() {
    // The media: a ramp, frame n = n / 48,000 × 0.5, half a second long.
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("Media")).unwrap();
    let ramp: Vec<f32> = (0..24_000).map(|n| n as f32 / 48_000.0).collect();
    write(&dir.path().join("Media/ramp.wav"), &ramp);
    let file = dir.path().join("warped.RPP");
    std::fs::write(&file, warped_rpp()).unwrap();
    let engine = offline();
    let opened = engine.open(&file).unwrap();
    let state = engine.project.state();
    let items = state.items.all();
    assert_eq!(items.len(), 5, "{:?}", opened.not_carried());
    assert_eq!((items[0].rate, items[0].preserve_pitch), (2.0, false));
    assert_eq!((items[1].pitch, items[1].preserve_pitch), (5.0, true));
    assert!(items[2].loop_source);
    assert_eq!(items[3].stretch_markers.len(), 2);
    let (wav, _) = engine.render_song_wav().unwrap();
    let left: Vec<f32> = hound::WavReader::new(std::io::Cursor::new(wav))
        .unwrap()
        .into_samples::<f32>()
        .step_by(2)
        .map(Result::unwrap)
        .collect();
    let second = |n: usize| &left[n * RATE as usize..(n + 1) * RATE as usize];
    // Rate 2, tape: item frame k plays media frame 2k, to the media's end
    // (half a second of item), then silence.
    let tape = second(0);
    let off = (0..12_000).map(|k| (tape[k] - ramp[2 * k]).abs()).fold(0.0f32, f32::max);
    println!("rate 2 tape: worst {off:e} from media frame 2k");
    assert!(off < 1e-6 && tape[12_000..].iter().all(|s| s.abs() < 1e-6));
    // +5 with pitch kept: it sounds over the media's half second.
    assert!(second(2)[2_000..22_000].iter().any(|s| s.abs() > 0.05), "the shifted item sounds");
    // Looped: its media again from 0.5 s, frame for frame.
    let looped = second(4);
    assert!(
        (0..24_000).all(|k| (looped[k] - ramp[k]).abs() < 1e-6 && (looped[24_000 + k] - ramp[k]).abs() < 1e-6),
        "looped twice"
    );
    // Markers: media 0 to 0.25 s over item 0 to 0.5 s (half speed; with
    // no PLAYRATE the pitch is kept, REAPER's default, so the vocoder).
    assert!(second(6)[4_000..20_000].iter().any(|s| s.abs() > 0.01), "the stretched item sounds");
    // Reversed: item frame k plays media frame 23,999 − k, exactly.
    assert!(items[4].reversed);
    let reversed = &left[8 * RATE as usize..8 * RATE as usize + 24_000];
    let off = (0..24_000).map(|k| (reversed[k] - ramp[23_999 - k]).abs()).fold(0.0f32, f32::max);
    assert!(off == 0.0, "reversed: worst {off:e}");
}

/// 24 stereo 24-bit tracks of 3 minutes: a 10 s listen to one point, the
/// whole song at one point, and the song's analysis read from its files.
#[test]
#[ignore = "a speed, not a behaviour: `cargo test -p studio-engine --lib render::how_fast_a_listen -- --ignored --nocapture`, recorded in PERF.md"]
fn how_fast_a_listen_and_an_analysis_are() {
    let dir = tempfile::tempdir().unwrap();
    let engine = offline();
    engine.new_session(&dir.path().join("Song")).unwrap();
    let secs = 180_usize;
    for id in 1..=24_u64 {
        let path = dir.path().join(format!("t{id}.wav"));
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: RATE,
            bits_per_sample: 24,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        for n in 0..secs * RATE as usize {
            let v = ((n as f64 * 0.01 * id as f64).sin() * 100_000.0) as i32;
            writer.write_sample(v).unwrap();
            writer.write_sample(v).unwrap();
        }
        writer.finalize().unwrap();
        run(
            &engine,
            ProjectAction::Track(TrackAction::AddTrack {
                track: Track::new(TrackId(id), format!("T{id}")),
            }),
        );
        let item = AudioItem::new(path.display().to_string()).item(ItemId(id), TrackId(id), 0.0, secs as f64);
        run(&engine, ProjectAction::Item(ItemAction::AddItem { item }));
    }
    for (from, to) in [(60.0, 70.0), (0.0, secs as f64)] {
        let t = std::time::Instant::now();
        engine
            .listening
            .listen(serde_json::from_value(serde_json::json!({"points": [{"track": 3}], "span": {"from": from, "to": to}})).unwrap())
            .unwrap();
        let took = t.elapsed().as_secs_f64();
        eprintln!(
            "listen {from} to {to} s: {:.1}x real time ({:.0} ms)",
            (to - from) / took,
            took * 1000.0
        );
    }
    let t = std::time::Instant::now();
    let analysed = engine.listening.analyze_song(render::AnalyzeSong::default()).unwrap();
    eprintln!("analyze_song: {} ms, {} tracks", t.elapsed().as_millis(), analysed.tracks.len());
    assert_eq!(analysed.tracks.len(), 24);
}

/// A render whose asker has gone stops at the next chunk (a whole number
/// of blocks, about a second): the engine's time moves no further, so the
/// next song opened, sought and played starts where it was sought. An
/// abandoned three-second render ran on before, and the next render began
/// seconds late.
#[test]
fn a_render_told_to_stop_moves_the_engine_on_no_further() {
    let engine = offline();
    let from = engine.device_status().frames;
    let mut asked = 0;
    let stopped = engine.render_wav_while(3 * u64::from(RATE), || {
        asked += 1;
        asked == 1
    });
    assert!(matches!(stopped, Err(crate::RenderError::Stopped)), "{stopped:?}");
    let chunk = u64::from(RATE).div_ceil(512) * 512;
    assert_eq!(engine.device_status().frames - from, chunk);
    // Asked throughout, it renders it all, as `render_wav` does.
    let all = engine.render_wav_while(3 * u64::from(RATE), || true).expect("rendered");
    assert_eq!(all.len(), engine.render_wav(3 * u64::from(RATE)).expect("rendered").len());
}

/// A REAPER project opened from its file (no session folder: its media
/// beside it) renders what it plays through the render service's copy
/// too, the master and a stem, over a span as over the whole song.
#[test]
fn a_reaper_file_opened_renders_its_media_through_the_render_service() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("Media")).unwrap();
    // Forty seconds: longer than the store loads whole, so it streams, as a stem does.
    let tone: Vec<f32> = (0..40 * 48_000).map(|n| 0.5 * (n as f32 * 0.05).sin()).collect();
    write(&dir.path().join("Media/ramp.wav"), &tone);
    let item =
        "    <ITEM\n      POSITION 1\n      LENGTH 1\n      NAME it\n      <SOURCE WAVE\n        FILE \"Media/ramp.wav\"\n      >\n    >\n";
    let file = dir.path().join("Song.RPP");
    std::fs::write(
        &file,
        format!("<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    NAME \"T1\"\n    REC 0 0 1 0 0 0 0 0\n{item}  >\n>\n"),
    )
    .unwrap();
    let engine = offline();
    engine.open(&file).unwrap();
    let track = engine.project.state().tracks.all()[0].id;
    // The loudest sample of each side: a mono file plays on both, as REAPER plays it.
    let loudest = |files: Vec<render::RenderedFile>| -> [f32; 2] {
        let path = Path::new(&files[0].path);
        let path = if path.is_absolute() {
            path.to_path_buf()
        } else {
            dir.path().join(path)
        };
        samples(&path).chunks(2).fold([0.0f32; 2], |most, frame| {
            [most[0].max(frame[0].abs()), most[1].max(frame[1].abs())]
        })
    };
    let span = render::Range::Span { from: 0.5, to: 2.5 };
    let [left, right] = loudest(render_mix(
        &engine,
        render::RenderRequest {
            range: span,
            ..render::RenderRequest::default()
        },
    ));
    assert!(
        left > 0.3 && right > 0.3,
        "the master heard its item on both sides: {left}, {right}"
    );
    let stem = render::RenderRequest {
        range: span,
        source: render::Source::Stems {
            tracks: [track].into_iter().collect(),
        },
        ..render::RenderRequest::default()
    };
    let [left, right] = loudest(render_mix(&engine, stem));
    assert!(left > 0.3 && right > 0.3, "the stem heard its item on both sides: {left}, {right}");
}

/// A REAPER project's first save, in a folder of its own away from the
/// project's media: opened again, it still plays it. And media the project
/// names in an album folder that's gone is found beside it.
#[test]
fn an_imported_song_saved_elsewhere_still_plays_its_media() {
    let dir = tempfile::tempdir().unwrap();
    let tone: Vec<f32> = (0..48_000).map(|n| 0.5 * (n as f32 * 0.05).sin()).collect();
    for song in ["Song A", "Song B"] {
        std::fs::create_dir_all(dir.path().join(song).join("Media")).unwrap();
        write(&dir.path().join(song).join("Media/tone.wav"), &tone);
    }
    let item = |at: u32, file: &str| {
        format!("    <ITEM\n      POSITION {at}\n      LENGTH 1\n      <SOURCE WAVE\n        FILE \"{file}\"\n      >\n    >\n")
    };
    let items = item(0, "Media/tone.wav") + &item(1, "/gone/album/Song B/Media/tone.wav");
    let file = dir.path().join("Song A/Song A.RPP");
    std::fs::write(
        &file,
        format!("<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    NAME T\n{items}  >\n>\n"),
    )
    .unwrap();
    let engine = offline();
    engine.open(&file).unwrap();
    let saved = dir.path().join("Mixes/Song A");
    std::fs::create_dir_all(dir.path().join("Mixes")).unwrap();
    let save = serde_json::json!({"action": "project_file.save_session", "to": saved.display().to_string()});
    let save: action_call::Value = serde_json::from_value(save).unwrap();
    engine.run(actions::Request::from_value(save).unwrap()).unwrap();
    drop(engine);
    let again = offline();
    again.open(&saved).unwrap();
    for second in [0.0, 1.0] {
        let range = render::Range::Span {
            from: second,
            to: second + 1.0,
        };
        let files = render_mix(
            &again,
            render::RenderRequest {
                range,
                ..render::RenderRequest::default()
            },
        );
        let path = Path::new(&files[0].path);
        let path = if path.is_absolute() { path.to_path_buf() } else { saved.join(path) };
        let loudest = samples(&path).iter().fold(0.0f32, |most, sample| most.max(sample.abs()));
        assert!(loudest > 0.3, "the item at {second} s is heard: {loudest}");
    }
}

/// A drum folder heard only through a send into its bus, as a mix of
/// stems is routed: the send carries both sides of its mono media.
#[test]
fn a_track_heard_through_a_send_into_a_bus_is_heard_on_both_sides() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("Media")).unwrap();
    let tone: Vec<f32> = (0..48_000).map(|n| 0.5 * (n as f32 * 0.05).sin()).collect();
    write(&dir.path().join("Media/kick.wav"), &tone);
    let item = "    <ITEM\n      POSITION 0\n      LENGTH 1\n      <SOURCE WAVE\n        FILE \"Media/kick.wav\"\n      >\n    >\n";
    let file = dir.path().join("Song.RPP");
    let tracks = format!(
        "  <TRACK\n    NAME Drums\n    ISBUS 1 1\n    MAINSEND 0 0\n  >\n  <TRACK\n    NAME Kick\n    ISBUS 2 -1\n    MAINSEND 1 0\n{item}  >\n  <TRACK\n    NAME \"MIX BUS\"\n    ISBUS 1 1\n  >\n  <TRACK\n    NAME \"INST BUS\"\n    ISBUS 1 1\n  >\n  <TRACK\n    NAME \"DRUM BUS\"\n    ISBUS 2 -2\n    AUXRECV 0 0 1 0 0 0 0 0 0 -1:U 31 -1 ''\n    MAINSEND 1 0\n  >\n"
    );
    std::fs::write(&file, format!("<REAPER_PROJECT 0.1 \"7.0\" 0\n{tracks}>\n")).unwrap();
    let engine = offline();
    engine.open(&file).unwrap();
    let files = render_mix(
        &engine,
        render::RenderRequest {
            range: render::Range::Span { from: 0.0, to: 1.0 },
            ..render::RenderRequest::default()
        },
    );
    let path = Path::new(&files[0].path);
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        dir.path().join(path)
    };
    let [left, right] = samples(&path).chunks(2).fold([0.0f32; 2], |most, frame| {
        [most[0].max(frame[0].abs()), most[1].max(frame[1].abs())]
    });
    assert!(
        left > 0.3 && (left - right).abs() < 1e-4,
        "both sides through the send: {left}, {right}"
    );
}

/// What the person solos, or keeps safe from a solo, is for their own
/// listening: a stem has its track alone in it, and a point is written
/// whatever else is soloed.
#[test]
fn a_stem_and_a_point_are_the_same_whatever_is_soloed_or_kept_safe() {
    let dir = tempfile::tempdir().unwrap();
    let engine = session(dir.path());
    let stem = |into: &str| {
        let request = render::RenderRequest {
            source: render::Source::Stems {
                tracks: [TrackId(1)].into(),
            },
            naming: render::Naming {
                folder: into.into(),
                pattern: "$track".into(),
            },
            ..render::RenderRequest::default()
        };
        samples(&dir.path().join("Song").join(&render_mix(&engine, request)[0].path))
    };
    let point = |into: &str| {
        let files = engine.listening.render_points(render::RenderPoints {
            points: vec![render::Point::post_fader(TrackId(1))],
            span: render::Span::new(0.0, 1.0),
            folder: Some(dir.path().join(into).display().to_string()),
            exact: true,
            master: None,
        });
        samples(Path::new(&files.unwrap()[0].path))
    };
    let (alone, tapped) = (stem("Alone"), point("Tapped"));
    assert!(tapped.iter().any(|sample| sample.abs() > 0.01));
    for action in [
        MixerAction::SetSoloSafe {
            id: TrackId(2),
            safe: true,
        },
        MixerAction::SetSolo {
            id: TrackId(2),
            soloed: true,
        },
        MixerAction::SetSoloMode {
            mode: mixer::SoloMode::IgnoreRouting,
        },
        MixerAction::SetExclusiveSolo { on: true },
    ] {
        run(&engine, ProjectAction::Mixer(action));
    }
    assert!(stem("Again") == alone, "the stem has the other track in it");
    assert!(point("Again") == tapped, "the point isn't what it was");
}

/// A listen to a track in a muted folder reads as a muted track's does:
/// nothing after its fader, itself before it; the same in one pass of the
/// mix as made alone.
#[test]
fn a_track_in_a_muted_folder_is_heard_before_its_fader_and_not_after() {
    let dir = tempfile::tempdir().unwrap();
    let engine = small_song(dir.path());
    let folder = TrackId(3);
    run(
        &engine,
        ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(folder, "Folder"),
        }),
    );
    run(
        &engine,
        ProjectAction::Track(TrackAction::MoveTrack {
            id: TrackId(1),
            parent: Some(folder),
            to: 0,
        }),
    );
    run(
        &engine,
        ProjectAction::Mixer(MixerAction::SetMute {
            id: StripId::Track(folder),
            muted: true,
        }),
    );
    let span = render::Span::new(0.0, 2.0);
    let points = [render::Tap::PostFader, render::Tap::PostFx]
        .map(|at| render::Point { track: TrackId(1), at })
        .to_vec();
    let files = engine
        .listening
        .render_points(render::RenderPoints {
            points: points.clone(),
            span,
            folder: Some(dir.path().display().to_string()),
            exact: true,
            master: None,
        })
        .unwrap();
    let heard = engine
        .listening
        .listen(render::Listen {
            points,
            span,
            solo: Default::default(),
            fresh: true,
            exact: true,
            bands: render::Bands::Octave,
        })
        .unwrap();
    let together: Vec<bool> = files.iter().map(|file| file.loudness.peak_dbfs > -20.0).collect();
    let alone: Vec<bool> = heard.points.iter().map(|point| point.figures.loudness.peak_dbfs > -20.0).collect();
    assert_eq!((together, alone), (vec![false, true], vec![false, true]));
}

#[test]
fn guitar_effects_keep_their_phase_and_tails_in_a_passage() {
    for kind in ["delay", "modulation", "reverb", "unison"] {
        let dir = tempfile::tempdir().unwrap();
        let engine = session(dir.path());
        let folder = dir.path().join("Song");
        let path = dir.path().join("Signal.wav");
        let rate = RATE as usize;
        let signal: Vec<_> = (0..rate * 10)
            .map(|n| {
                let x = n as f64 / rate as f64;
                (0.13 * (std::f64::consts::TAU * (176. * x + 6. * x * x)).sin() * (1. - (x * 4.7).fract())) as f32
            })
            .collect();
        write(&path, &signal);
        let item = AudioItem::new(path.display().to_string()).item(ItemId(50), TrackId(1), 2., 10.);
        run(&engine, ProjectAction::Item(ItemAction::AddItem { item }));
        let block = effect_block(10, &format!("fts:{kind}"), kind);
        run(&engine, add_block(effect_chains::Owner::Track(TrackId(1)), block));
        let file = |range, label: &str| {
            let request = render::RenderRequest {
                range,
                naming: render::Naming {
                    folder: label.into(),
                    pattern: "$project".into(),
                },
                ..Default::default()
            };
            samples(&folder.join(&render_mix(&engine, request)[0].path))
        };
        let whole = file(render::Range::WholeSong, "All");
        let passage = file(render::Range::Span { from: 8., to: 11. }, "Part");
        let part = &whole[16 * rate..22 * rate];
        assert_eq!(passage.len(), part.len());
        assert!(part.iter().any(|s| s.abs() > 0.01), "{kind} silent");
        let worst = passage.iter().zip(part).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
        assert!(worst < 1e-5, "{kind} differs by {worst}");
    }
}

#[test]
fn selected_bus_stems_sum_to_the_linear_mix_sample_for_sample() {
    let dir = tempfile::tempdir().unwrap();
    let engine = session(dir.path());
    for (n, name) in [(3, "Drums"), (4, "Guitars")] {
        let id = TrackId(n);
        run(
            &engine,
            ProjectAction::Track(TrackAction::AddTrack {
                track: Track::new(id, name),
            }),
        );
    }
    for (to, id, parent) in [(0, 3, None), (1, 1, Some(TrackId(3))), (2, 4, None), (3, 2, Some(TrackId(4)))] {
        run(
            &engine,
            ProjectAction::Track(TrackAction::MoveTrack {
                id: TrackId(id),
                to,
                parent,
            }),
        );
    }
    for (n, gain) in [(3, 0.5), (4, 0.75)] {
        run(
            &engine,
            ProjectAction::Mixer(MixerAction::SetVolume {
                id: StripId::Track(TrackId(n)),
                gain,
            }),
        );
    }
    engine
        .start_bounce(render::BounceRequest {
            stems: true,
            buses: vec!["#3".into(), "#4".into()],
            sample: render::Sample::Float32,
            folder: Some(dir.path().join("Bounce").display().to_string()),
            ..Default::default()
        })
        .unwrap();
    engine.bounces.wait();
    let report = engine.bounces.read(None).unwrap();
    let files = &report.songs[0].files;
    assert_eq!(files.len(), 3, "{report:?}");
    let [whole, a, b] = [0, 1, 2].map(|i| samples(Path::new(&files[i].path)));
    for stem in [&a, &b] {
        assert_eq!(stem.len(), whole.len());
        assert!(stem.iter().any(|x| x.abs() > 0.01));
    }
    for (i, ((a, b), mix)) in a.iter().zip(b).zip(whole).enumerate() {
        assert_eq!(a + b, mix, "sample {i}");
    }
}

#[test]
fn compare_mix_is_an_exact_read_with_matched_audio_and_no_history() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use changes::Changes as _;
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let engine = session(dir.path());
    let call = |body| {
        engine
            .run(actions::Request::from_value(serde_json::from_value(body).unwrap()).unwrap())
            .map(|v| v.unwrap_or_default())
    };
    let history = || call(json!({"action":"project_history_read.list_history"})).unwrap();
    let before = engine.project.state();
    let revision = engine.since(None).next;
    let kept = history();
    let edit = json!({"action":"mixer.set_volume","id":"master","gain":10_f64.powf(-3./20.)});
    let request = json!({"action":"listen.compare","span":{"from":{"bar":1},"to":{"marker":"Out"}},"change":[edit],"inline":true});
    let result = call(request.clone()).unwrap();
    assert!((result["delta"]["rms_dbfs"].as_f64().unwrap() + 3.).abs() < 0.001);
    assert_eq!(result["audible"], true);
    assert!((result["match_db"]["before"].as_f64().unwrap() + 3.).abs() < 0.05);
    let png = STANDARD.decode(result["waveform_png_base64"].as_str().unwrap()).unwrap();
    assert!(png.starts_with(b"\x89PNG"));
    if let Some(dir) = std::env::var_os("STUDIO_SHOTS") {
        std::fs::write(Path::new(&dir).join("1049.png"), png).unwrap();
    }
    let wav = STANDARD.decode(result["wav_base64"]["after"].as_str().unwrap()).unwrap();
    assert!(wav.len() <= 320044);
    let read = hound::WavReader::new(std::io::Cursor::new(wav)).unwrap();
    assert_eq!((read.spec().channels, read.spec().sample_rate, read.duration()), (1, 16000, 32000));
    // In short: words first, no picture, and a page of figures less.
    let short =
        call(json!({"action":"listen.compare","span":{"from":{"bar":1},"to":{"marker":"Out"}},"change":[edit],"short":true})).unwrap();
    assert!(short["findings"][0].as_str().unwrap().starts_with("b is 3.0 dB quieter"), "{short}");
    assert!((short["matched_db"].as_f64().unwrap() - 3.).abs() < 0.05 && short["audible"] == true);
    assert_eq!(short["clipped_samples"], json!({"a": 0, "b": 0}));
    assert!(
        short.get("waveform_png_base64").is_none() && short.to_string().len() < 2_000,
        "{short}"
    );
    let mut unchanged = request.clone();
    unchanged["change"][0]["gain"] = json!(1.);
    let same = call(unchanged).unwrap();
    assert_eq!(same["audible"], false);
    assert!(same["null_db"].as_f64().unwrap() < -90.);
    let mut refused = request;
    refused["change"] = json!([edit,{"action":"transport.play"}]);
    assert!(call(refused).is_err());
    assert_eq!(engine.project.state(), before);
    assert_eq!((engine.since(None).next, history()), (revision, kept));
    call(edit).unwrap();
    let applied = call(json!({"action":"listen.compare","span":{"from":0.,"to":2.}})).unwrap();
    assert_eq!(result["after"], applied["before"]);
}

/// An export of the song, held against the song by the same call an agent
/// or the command line makes: unchanged it's the mix; pushed into clipping
/// it isn't, in any kind of file the app reads.
#[test]
fn an_export_is_compared_with_the_mix_it_came_from() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let engine = session(dir.path());
    let call = |body| {
        engine
            .run(actions::Request::from_value(serde_json::from_value(body).unwrap()).unwrap())
            .map(|v| v.unwrap_or_default())
    };
    let export = |file_type: &str, pattern: &str| {
        let request = json!({"format": {"sample_rate": 44100, "sample": "int24", "channels": "stereo", "file_type": file_type}, "naming": {"folder": "Renders", "pattern": pattern}});
        let made = call(json!({"action": "listen.render_mix", "request": request})).unwrap();
        made[0]["path"].as_str().unwrap().to_owned()
    };
    for file_type in ["wav", "aiff"] {
        let path = export(file_type, file_type);
        let read = call(json!({"action": "listen.compare_sounds", "b": {"file": {"path": path}}})).unwrap();
        assert_eq!(read["same_recording"], true, "{read}");
        assert!(
            read["lined_up"]["b_later_s"].as_f64().unwrap().abs() < 0.0001,
            "{}",
            read["lined_up"]
        );
        assert!(read["matched_db"].as_f64().unwrap().abs() < 0.05, "{}", read["matched_db"]);
        assert_eq!(read["warnings"], json!([]));
        let short = call(json!({"action": "listen.compare_sounds", "b": {"file": {"path": path}}, "short": true})).unwrap();
        assert_eq!((&short["findings"], &short["warnings"]), (&read["findings"], &read["warnings"]));
        assert!(
            short["whole"]["a"]["integrated_lufs"].is_number() && short.to_string().len() < 2_000,
            "{short}"
        );
        assert!(
            read["findings"][0].as_str().unwrap().starts_with("no clear difference"),
            "{}",
            read["findings"]
        );
    }
    let refused = call(json!({"action": "listen.compare_sounds", "b": "song"})).unwrap_err();
    assert!(refused.to_string().contains("two sounds"), "{refused}");
    let missing = call(json!({"action": "listen.compare_sounds", "b": {"file": {"path": "Renders/None.wav"}}})).unwrap_err();
    assert!(missing.to_string().contains("None.wav"), "{missing}");
}

/// A mix per language is the song with the other languages' tracks muted,
/// by hand or through the VCA that leads them, and the song keeps its mutes.
#[test]
fn a_mix_per_version_mutes_the_others_in_the_render_alone() {
    let dir = tempfile::tempdir().unwrap();
    let engine = session(dir.path());
    let folder = dir.path().join("Song");
    let mute = |id, muted| {
        let id = StripId::Track(TrackId(id));
        run(&engine, ProjectAction::Mixer(MixerAction::SetMute { id, muted }));
    };
    let made = |name: &str, source| {
        let naming = render::Naming {
            folder: "Out".into(),
            pattern: format!("{name} $track"),
        };
        let request = render::RenderRequest {
            source,
            naming,
            ..render::RenderRequest::default()
        };
        let files = render_mix(&engine, request);
        files.iter().map(|file| samples(&folder.join(&file.path))).collect::<Vec<_>>()
    };
    // Track 1 is under everything; 2 is one language, 3 the other, led by a VCA.
    let other = TrackId(3);
    let lead = TrackId(4);
    for (id, name) in [(other, "Other"), (lead, "Other VCA")] {
        run(
            &engine,
            ProjectAction::Track(TrackAction::AddTrack {
                track: Track::new(id, name),
            }),
        );
    }
    let item = AudioItem::new(dir.path().join("One.wav").display().to_string()).item(ItemId(60), other, 0.7, 1.2);
    run(&engine, ProjectAction::Item(ItemAction::AddItem { item }));
    run(&engine, routing::RoutingAction::SetParentSend { track: lead, on: false }.into());
    let vca = group::GroupId(1);
    run(
        &engine,
        group::GroupAction::CreateGroup {
            id: vca,
            name: "VCA".into(),
            linked: Some([group::Family::Vca].into()),
        }
        .into(),
    );
    for (track, lead) in [(lead, true), (other, false)] {
        run(&engine, group::GroupAction::AssignVca { id: vca, track, lead }.into());
    }

    mute(3, true);
    let one = made("one", render::Source::Master);
    mute(3, false);
    mute(2, true);
    let two = made("two", render::Source::Master);
    assert_ne!(one, two);
    // The language not heard now is muted, and something is soloed.
    run(
        &engine,
        ProjectAction::Mixer(MixerAction::SetSolo {
            id: TrackId(1),
            soloed: true,
        }),
    );
    let before = engine.project.state();
    let version = |name: &str, track: TrackId| render::Version {
        name: name.into(),
        tracks: [track].into(),
    };
    for theirs in [other, lead] {
        let versions = vec![version("First", TrackId(2)), version("Second", theirs)];
        let files = made(&format!("by {}", theirs.0), render::Source::Versions { versions });
        assert!(files[0] == one[0], "the first language, without the other");
        assert!(files[1] == two[0], "the second, without the first");
    }
    assert!(engine.project.state() == before, "the song keeps its mutes and solos");
}

/// A bus printed after its effects and its fader onto a new track: the mix
/// is the same with the print in its place, as one set of edits.
#[test]
fn a_bus_printed_to_a_new_track_takes_its_place_in_the_mix() {
    for sends_inside in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let engine = session(dir.path());
        let folder = dir.path().join("Song");
        let (bus, room) = (TrackId(3), TrackId(4));
        for (id, name) in [(bus, "Bus"), (room, "Room")] {
            run(
                &engine,
                ProjectAction::Track(TrackAction::AddTrack {
                    track: Track::new(id, name),
                }),
            );
        }
        for (to, id, parent) in [(0, 3, None), (1, 1, Some(bus)), (2, 2, Some(bus))] {
            run(
                &engine,
                ProjectAction::Track(TrackAction::MoveTrack {
                    id: TrackId(id),
                    to,
                    parent,
                }),
            );
        }
        run(
            &engine,
            add_block(effect_chains::Owner::Track(bus), effect_block(10, "fts:comp", "Compressor")),
        );
        run(
            &engine,
            ProjectAction::Mixer(MixerAction::SetVolume {
                id: StripId::Track(bus),
                gain: 0.7,
            }),
        );
        run(
            &engine,
            ProjectAction::Mixer(MixerAction::SetPan {
                id: StripId::Track(bus),
                pan: 0.3,
            }),
        );
        let send = |id, from| {
            routing::Send::new(
                routing::SendId(id),
                from,
                routing::Destination::Track {
                    track: room,
                    channels: routing::Channels::STEREO,
                },
            )
        };
        run(&engine, routing::RoutingAction::AddSend { send: send(1, bus) }.into());
        if sends_inside {
            run(&engine, routing::RoutingAction::AddSend { send: send(2, TrackId(1)) }.into());
        }
        let heard = |name: &str| {
            let naming = render::Naming {
                folder: "Out".into(),
                pattern: name.into(),
            };
            let request = render::RenderRequest {
                naming,
                ..render::RenderRequest::default()
            };
            samples(&folder.join(&render_mix(&engine, request)[0].path))
        };
        let before = heard("before");
        assert!(before.iter().any(|sample| sample.abs() > 0.05));
        let edits = engine.print_track(bus, 0.5, true).expect("a print");
        engine.project.execute_all(edits).expect("the song takes it");
        let song = engine.project.state();
        let order: Vec<&str> = song.tracks.all().iter().map(|track| track.name.as_str()).collect();
        assert_eq!(order, ["Bus", "One", "Two", "Bus print", "Room"]);
        assert_eq!(song.mixer.strip(bus).muted, !sends_inside, "what leaves from inside plays on");
        let after = heard("after");
        let worst = before.iter().zip(&after).map(|(a, b)| (a - b).abs()).fold(0.0_f32, f32::max);
        eprintln!("the print against the bus: worst {worst:e}, sends inside {sends_inside}");
        assert!(worst < 1e-6, "{worst:e}");
        // Beside the original, it's the print that is muted.
        let print = engine.project.state().tracks.all()[3].id;
        let beside = engine.print_track(print, 0.0, false).expect("a print");
        engine.project.execute_all(beside).expect("the song takes it");
        assert!(heard("beside") == after);
    }
}
