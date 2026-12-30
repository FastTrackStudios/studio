//! What plays at a seek is the source at that time: the engine seeked to T
//! and played renders an audio item's source from (T − the item's start),
//! within a block, before and after each tempo change, whether it starts
//! there or plays through it.
//!
//! `measure_a_session` (ignored; `PLAYBACK_SESSION=<a .session>`) measures a
//! real session the same way, by cross-correlating what renders against the
//! item's source file, and prints the offset at several times.

use super::studio_parts;
use std::path::Path;

use crate::{Config, Engine, Output};
use project::Project as _;
use project::ProjectState;
use transport::{Transport, TransportAction};

const RATE: u32 = 48_000;

/// A WAV's samples, mixed to mono.
fn mono(wav: &[u8]) -> Vec<f32> {
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).expect("a wav");
    let channels = usize::from(reader.spec().channels);
    let samples: Vec<f32> = match reader.spec().sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().map(Result::unwrap).collect(),
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u32 << (reader.spec().bits_per_sample - 1)) as f32;
            reader.samples::<i32>().map(|s| s.unwrap() as f32 * scale).collect()
        }
    };
    samples
        .chunks(channels)
        .map(|frame| frame.iter().sum::<f32>() / channels as f32)
        .collect()
}

/// An engine playing `project`, offline, the metronome off.
fn engine_with(project: &ProjectState) -> Engine {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 480,
        ..Config::default()
    })
    .expect("offline opens");
    // One step, as opening it does (video items need no device offline).
    engine.project.execute_all(project.building_actions()).expect("the session builds");
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine
}

/// Seek to `at`, play, and render `seconds`: mono.
fn play_from(engine: &Engine, at: f64, seconds: f64) -> Vec<f32> {
    // Refused when it isn't playing: nothing to stop.
    let _ = engine.transport.execute(TransportAction::Stop);
    engine.transport.execute(TransportAction::Seek { seconds: at }).unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    mono(&engine.render_wav((seconds * f64::from(RATE)) as u64).unwrap())
}

/// Where in `source` (samples) `heard` best matches, searched within
/// `expected ± span`: coarse on 8× decimated sums, then exact.
fn found_at(source: &[f32], heard: &[f32], expected: i64, span: i64) -> i64 {
    let decimate = |x: &[f32]| x.chunks(8).map(|c| c.iter().sum::<f32>()).collect::<Vec<f32>>();
    let (s8, h8) = (decimate(source), decimate(heard));
    let score = |s: &[f32], h: &[f32], at: i64| -> f64 {
        if at < 0 || at as usize + h.len() > s.len() {
            return f64::NEG_INFINITY;
        }
        let window = &s[at as usize..at as usize + h.len()];
        let (mut sh, mut ss) = (0.0f64, 1e-12f64);
        for (a, b) in window.iter().zip(h) {
            sh += f64::from(*a) * f64::from(*b);
            ss += f64::from(*a) * f64::from(*a);
        }
        sh / ss.sqrt()
    };
    let coarse = ((expected - span) / 8..=(expected + span) / 8)
        .max_by(|a, b| score(&s8, &h8, *a).total_cmp(&score(&s8, &h8, *b)))
        .unwrap();
    (coarse * 8 - 16..=coarse * 8 + 16)
        .max_by(|a, b| score(source, heard, *a).total_cmp(&score(source, heard, *b)))
        .unwrap()
}

#[test]
#[ignore = "measures a real session: PLAYBACK_SESSION=<path to a .session>"]
fn measure_a_session() {
    let path = std::env::var("PLAYBACK_SESSION").expect("PLAYBACK_SESSION");
    let project = session_text::from_text(&std::fs::read_to_string(&path).unwrap()).expect("reads");
    let item = project
        .items
        .all()
        .iter()
        .find(|item| item.kind == "audio")
        .expect("an audio item")
        .clone();
    let source_path = audio_item::AudioItem::from_data(&item.data).expect("its data").source.0.clone();
    let source = mono(&std::fs::read(Path::new(&source_path)).unwrap());
    let beat = 60.0 / std::env::var("PLAYBACK_BPM").map_or(85.001, |bpm| bpm.parse().unwrap());
    eprintln!("item at {} s, beat {beat:.4} s", item.position);
    let engine = engine_with(&project);
    let heard_s = 1.0;
    for at in [3.0, 5.0, 5.647, 6.252, 10.0, 28.84, 60.0, 87.0, 87.53, 90.0, 120.0] {
        let heard = play_from(&engine, at, heard_s);
        let skip = 4800; // past the declick's fade in
        let expected = ((at - item.position) * f64::from(RATE)) as i64 + skip as i64;
        let found = found_at(&source, &heard[skip..], expected, (2.0 * f64::from(RATE)) as i64);
        let off = (found - expected) as f64 / f64::from(RATE);
        eprintln!(
            "seek {at:>8.3} s: plays source {:>8.3} s, expected {:>8.3}: offset {:+8.1} ms = {:+.3} beats",
            found as f64 / 48e3,
            expected as f64 / 48e3,
            off * 1e3,
            off / beat
        );
    }
    // Played through: from 0, the window at each time.
    let all = play_from(&engine, 0.0, 95.0);
    for at in [3.0, 10.0, 60.0, 90.0] {
        let start = (at * f64::from(RATE)) as usize;
        let heard = &all[start..start + RATE as usize];
        let expected = ((at - item.position) * f64::from(RATE)) as i64;
        let found = found_at(&source, heard, expected, (2.0 * f64::from(RATE)) as i64);
        let off = (found - expected) as f64 / f64::from(RATE);
        eprintln!("through {at:>6.1} s: offset {:+8.1} ms = {:+.3} beats", off * 1e3, off / beat);
    }
}

/// The live path, as the window's engine plays (the null device, Buffer
/// Guard on, media streamed): seek to `at`, play, wait `seconds` in real
/// time; where in the source the sound began, and the transport's position
/// then against where what was heard last had got to.
fn live_from(engine: &Engine, source: &[f32], item_at: f64, at: f64) -> (f64, f64) {
    use render::{Point, Tap};
    let point = Point {
        track: track::TrackId(1),
        at: Tap::PostFader,
    };
    let _ = engine.transport.execute(TransportAction::Stop);
    std::thread::sleep(std::time::Duration::from_millis(400));
    engine.live_taps.close(&point);
    engine.live_taps.open(&point, 4.0).expect("a tap");
    engine.transport.execute(TransportAction::Seek { seconds: at }).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    engine.transport.execute(TransportAction::Play).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(2_000));
    let state = engine.transport.state();
    let heard = engine.live_taps.heard(&point, 4.0).expect("open");
    let now = state.position_at(engine.device_heard().expect("null").frames()).0 as f64 / f64::from(RATE);
    let mono: Vec<f32> = heard.samples.chunks(2).map(|f| (f[0] + f[1]) / 2.0).collect();
    let first = mono.iter().position(|x| x.abs() > 1e-4).expect("it sounded");
    let skip = first + 2_400;
    let window = &mono[skip..skip + 24_000];
    let expected = ((at - item_at) * f64::from(RATE)) as i64 + 2_400;
    let found = found_at(source, window, expected, (3.0 * f64::from(RATE)) as i64);
    let began = (found - 2_400) as f64 / f64::from(RATE) + item_at;
    // The last frame the tap holds against the transport's position now.
    let last = (found + (mono.len() - skip) as i64) as f64 / f64::from(RATE) + item_at;
    (began - at, now - last)
}

#[test]
#[ignore = "measures a real session live, in real time: PLAYBACK_SESSION=<path to a .session>"]
fn measure_a_session_live() {
    let path = std::env::var("PLAYBACK_SESSION").expect("PLAYBACK_SESSION");
    let project = session_text::from_text(&std::fs::read_to_string(&path).unwrap()).expect("reads");
    let item = project
        .items
        .all()
        .iter()
        .find(|item| item.kind == "audio")
        .expect("an audio item")
        .clone();
    let source_path = audio_item::AudioItem::from_data(&item.data).expect("its data").source.0.clone();
    let source = mono(&std::fs::read(Path::new(&source_path)).unwrap());
    let beat = 60.0 / 85.001;
    let engine = studio_parts::start(Config {
        output: Output::Null,
        buffer_guard: Some(crate::BufferGuard::default()),
        ..Config::default()
    })
    .expect("null opens");
    engine.project.execute_all(project.building_actions()).expect("builds");
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    if std::env::var_os("PLAYBACK_GUARD").is_some() {
        let action = actions::Action::from_value(
            serde_json::from_value(serde_json::json!({"action": "render_ahead.set_render_ahead", "on": true})).unwrap(),
        )
        .expect("the action");
        engine
            .run(actions::Request {
                by: session::Author::LOCAL,
                action,
            })
            .expect("Buffer Guard on");
        eprintln!("Buffer Guard on");
    }
    play_from_live_warm(&engine);
    eprintln!("graph latency {:?} frames", engine.latency());
    for at in [3.0, 6.252, 28.84, 60.0, 90.0] {
        let (offset, cursor_ahead) = live_from(&engine, &source, item.position, at);
        eprintln!(
            "live seek {at:>7.3} s: sound began at source+item {:+8.1} ms = {:+.3} beats from the seek; the transport is {:+7.1} ms past the last frame heard",
            offset * 1e3,
            offset / beat,
            cursor_ahead * 1e3
        );
    }
}

fn play_from_live_warm(engine: &Engine) {
    let _ = engine.transport.execute(TransportAction::Play);
    std::thread::sleep(std::time::Duration::from_millis(500));
}

/// Open `setlist` from a copy of a setlist's data (`PLAYBACK_SETLIST_DATA`,
/// holding `Songs` and `Setlists`) as `just setlist` does: its first song
/// loaded through the session's history (text and WAL), the performer's
/// changes made. Then measure as above, offline and live.
#[test]
#[ignore = "measures a real setlist: PLAYBACK_SETLIST_DATA=<copy of studio-data/<id>> PLAYBACK_SETLIST=<id>"]
fn measure_a_setlist_song() {
    use setlist_files::Folders;
    let data = std::path::PathBuf::from(std::env::var("PLAYBACK_SETLIST_DATA").expect("PLAYBACK_SETLIST_DATA"));
    let id = setlist::SetlistId(std::env::var("PLAYBACK_SETLIST").expect("PLAYBACK_SETLIST"));
    let beat = 60.0 / 85.001;
    for live in [false, true] {
        let output = if live { Output::Null } else { Output::Offline };
        let engine = studio_parts::start(Config {
            output,
            block_frames: 480,
            buffer_guard: Some(crate::BufferGuard::default()),
            ..Config::default()
        })
        .expect("opens");
        engine.open_setlists(Folders {
            songs: data.join("Songs"),
            setlists: data.join("Setlists"),
        });
        let performer = engine.performer().unwrap();
        {
            use setlist::SetPerformer as _;
            performer
                .perform(setlist::PerformAction::OpenSetlist {
                    setlist: id.clone(),
                    from: None,
                })
                .expect("opens");
        }
        eprintln!("{} loaded {:?}", if live { "live" } else { "offline" }, engine.session_folder());
        let project = engine.project.state();
        let item = project
            .items
            .all()
            .iter()
            .find(|item| item.kind == "audio")
            .expect("an audio item")
            .clone();
        eprintln!(
            "  item at {} s, {} tempo points: {:?}",
            item.position,
            project.tempo.points().len(),
            project.tempo.points().iter().map(|p| (p.at, p.bpm)).collect::<Vec<_>>()
        );
        let source_path = audio_item::AudioItem::from_data(&item.data).expect("its data").source.0.clone();
        let source = mono(&std::fs::read(Path::new(&source_path)).unwrap());
        engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
        for at in [3.0, 6.252, 28.2352, 60.0, 90.0] {
            if live {
                let (offset, cursor) = live_from(&engine, &source, item.position, at);
                eprintln!(
                    "  live seek {at:>8.3} s: offset {:+8.1} ms = {:+.3} beats; transport {:+7.1} ms past what was heard",
                    offset * 1e3,
                    offset / beat,
                    cursor * 1e3
                );
            } else {
                let heard = play_from(&engine, at, 1.0);
                let skip = 4800;
                let expected = ((at - item.position) * f64::from(RATE)) as i64 + skip as i64;
                let found = found_at(&source, &heard[skip..], expected, (2.0 * f64::from(RATE)) as i64);
                let off = (found - expected) as f64 / f64::from(RATE);
                eprintln!(
                    "  offline seek {at:>8.3} s: offset {:+8.1} ms = {:+.3} beats",
                    off * 1e3,
                    off / beat
                );
            }
        }
    }
}

/// A song shaped like Sleigh Ride's session: 85.001 bpm, a 4/4 point 15 µs
/// past the second barline (the setlist's song start, leaving a bar 0
/// ticks long), another at 87.5294 s; an audio item at 0.101 s holding
/// `seconds` of seeded noise with a click on every beat from that start (the
/// noise makes every place in it unique, so a match a beat off can't pass).
fn shaped_like_sleigh_ride(dir: &Path, seconds: f64) -> (ProjectState, Vec<f32>) {
    let path = dir.join("song.wav");
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    let beat = 60.0 / 85.001;
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut source = Vec::new();
    for n in 0..(seconds * f64::from(RATE)) as usize {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let noise = ((seed >> 40) as f32 / (1u64 << 24) as f32 - 0.5) * 0.2;
        let timeline = n as f64 / f64::from(RATE) + 0.101;
        let since = (timeline - 5.647).rem_euclid(beat);
        let click = if timeline >= 5.647 && since < 0.005 { 0.8 } else { 0.0 };
        let sample = noise + click;
        writer.write_sample(sample).unwrap();
        writer.write_sample(sample).unwrap();
        source.push(sample);
    }
    writer.finalize().unwrap();
    let text = format!(
        "version 1\ntempo {{bpm 85.001, signature 4/4}}\ntempo-changes (\n    {{at 0, bpm 85.001, signature 4/4}}\n    {{at 5.647, bpm 85.001, signature 4/4}}\n    {{at 87.5294, bpm 85.001}}\n)\ntimebase time\ntracks (\n    {{id 1, name Reference}}\n)\nitems (\n    {{id 1, track 1, kind audio, at 0.10099999999999998, length {seconds}, data {{channels \"normal\", gain 1, source \"{}\"}}}}\n)\n",
        path.display()
    );
    (session_text::from_text(&text).expect("the session reads"), source)
}

/// Where in the source (seconds of the timeline) what played from a seek
/// to `at` came from, against what it should be.
fn offset_offline(engine: &Engine, source: &[f32], at: f64) -> f64 {
    let heard = play_from(engine, at, 0.5);
    let skip = 4_800;
    let expected = ((at - 0.101) * f64::from(RATE)) as i64 + skip as i64;
    let found = found_at(source, &heard[skip..], expected, (2.0 * f64::from(RATE)) as i64);
    (found - expected) as f64 / f64::from(RATE)
}

/// Seeking to each place (before, at and after each tempo point, a
/// section's start) and playing, offline, plays the source at that place,
/// within a block; so does playing through from the start.
#[test]
fn what_plays_from_a_seek_is_the_source_there() {
    let dir = tempfile::tempdir().unwrap();
    let (project, source) = shaped_like_sleigh_ride(dir.path(), 100.0);
    let engine = engine_with(&project);
    for at in [1.0, 5.6, 5.647, 6.252, 28.2352, 50.8235, 87.0, 87.5294, 90.0] {
        let offset = offset_offline(&engine, &source, at);
        assert!(
            offset.abs() <= 480.0 / f64::from(RATE),
            "from {at} s the source plays {:.1} ms off",
            offset * 1e3
        );
    }
    let through = play_from(&engine, 0.0, 92.0);
    for at in [10.0, 30.0, 88.0] {
        let start = (at * f64::from(RATE)) as usize;
        let expected = ((at - 0.101) * f64::from(RATE)) as i64;
        let found = found_at(&source, &through[start..start + 24_000], expected, (2.0 * f64::from(RATE)) as i64);
        assert!(
            (found - expected).abs() <= 480,
            "played through, at {at} s the source is {} frames off",
            found - expected
        );
    }
}

/// The same on the live path (the null device, Buffer Guard on, the media
/// streamed): from a section's start the sound begins with the source there,
/// and the transport is where what was heard has got to.
#[test]
fn what_plays_live_from_a_seek_is_the_source_there() {
    let dir = tempfile::tempdir().unwrap();
    let (project, source) = shaped_like_sleigh_ride(dir.path(), 100.0);
    let engine = studio_parts::start(Config {
        output: Output::Null,
        buffer_guard: Some(crate::BufferGuard::default()),
        ..Config::default()
    })
    .expect("null opens");
    engine.project.execute_all(project.building_actions()).expect("builds");
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    for at in [28.2352, 90.0] {
        let (offset, cursor) = live_from(&engine, &source, 0.101, at);
        let block = 1_024.0 / f64::from(RATE);
        assert!(offset.abs() <= block, "from {at} s the sound began {:.1} ms off", offset * 1e3);
        assert!(cursor.abs() <= block, "the transport is {:.1} ms off what was heard", cursor * 1e3);
    }
}

/// Add a processor only to the original graph. Dropping or signalling
/// the sender releases it even when a test assertion fails.
pub(super) fn hold_one_block(engine: &Engine) -> std::sync::mpsc::Sender<()> {
    use std::{sync::mpsc, time::Duration};
    struct Held(Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>);
    impl processor::Processor for Held {
        fn name(&self) -> &'static str {
            "Held processor"
        }
        fn ports(&self) -> &[processor::Port] {
            const PORTS: &[processor::Port] = &[processor::Port::output::<audio::Audio>("out")];
            PORTS
        }
        fn process(&mut self, _: &time::Block, _: &processor::Inputs<'_>, _: &mut processor::Outputs<'_>) {
            if let Some((entered, release)) = self.0.take() {
                let _ = entered.send(());
                let _ = release.recv_timeout(Duration::from_secs(180));
            }
        }
    }
    let (entered, waiting) = mpsc::channel();
    let (release, held) = mpsc::channel();
    {
        let mut mix = engine.mix.lock().unwrap();
        let outlet = mix.nodes[&crate::Role::Outlet];
        let node = mix.graph.add(Held(Some((entered, held)))).unwrap();
        mix.graph.connect(node, "out", outlet, "in").unwrap();
        mix.graph.commit().unwrap();
    }
    waiting.recv_timeout(Duration::from_secs(3)).unwrap();
    release
}

#[test]
fn sound_recovery_keeps_the_listener_and_the_stalled_callback_alive() {
    use std::{
        sync::{Arc, atomic::Ordering},
        time::{Duration, Instant},
    };
    let dir = tempfile::tempdir().unwrap();
    let (project, _) = shaped_like_sleigh_ride(dir.path(), 8.);
    let engine = Arc::new(
        studio_parts::start(Config {
            output: Output::Null,
            workers: Some(2),
            ..Config::default()
        })
        .unwrap(),
    );
    engine.project.execute_all(project.building_actions()).unwrap();
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine.transport.execute(TransportAction::Seek { seconds: 2. }).unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    let mut reader = engine.outgoing.read();
    let release = hold_one_block(&engine);
    let began = Instant::now();
    let clock = engine.sound_clock.as_ref().unwrap();
    let blocks = clock.progress().0;
    while reader.take(1).is_some() {}
    engine.keep_device();
    while engine.sound_source.load(Ordering::Acquire) == 0 {
        assert!(began.elapsed() < Duration::from_secs(4));
        std::thread::park_timeout(Duration::from_millis(20));
    }
    loop {
        assert!(began.elapsed() < Duration::from_secs(4));
        if let Some(heard) = reader.take(256) {
            if heard.samples.iter().any(|s| s.abs() > 0.001) {
                assert!(heard.marks.iter().any(|mark| mark.playing() && mark.position >= 95_999.));
                break;
            }
        } else {
            std::thread::yield_now();
        }
    }
    eprintln!("sound returned in {:?}", began.elapsed());
    assert_eq!(clock.progress().0, blocks);
    release.send(()).unwrap();
    while engine.sound_source.load(Ordering::Acquire) != 0 || clock.progress().0 == blocks {
        assert!(began.elapsed() < Duration::from_secs(6));
        std::thread::yield_now();
    }
    assert!(engine.transport.sent().playing);
}
