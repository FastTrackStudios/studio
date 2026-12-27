//! The performance bench (#932): a complicated song made from a few
//! numbers (`benchmark-scenarios`), played by the engine on the null
//! device in real time, its clock thread made real-time as a sound card's
//! is, and every device block timed against its deadline. Prints a table
//! and one JSON line; `--record` appends the line to
//! `perf/results/<machine>.jsonl`.
//!
//! ```sh
//! cargo bench -p studio-engine --bench mix -- --tracks 200 --items 40 --processors 4 \
//!     --weight medium --sends 1 --folders 8 --live 2 --block 128 --seconds 20
//! cargo bench -p studio-engine --bench mix -- --case live-instrument --tracks 200 --instrument
//! ```
//!
//! `--instrument` adds a synth track played live from a virtual MIDI
//! keyboard (a chord of four notes every 120 ms, each held 240 ms) while
//! the rest of the mix plays. `--ahead on` asks for render-ahead (the
//! device setting); the line says what was asked.

#[path = "../tests/studio_parts/mod.rs"]
mod studio_parts;
use std::{
    io::Write as _,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use benchmark_scenarios::{Report, Scenario, Weight};
use project::Project as _;
use studio_engine::{Config, Engine, Output};
use transport::{Transport as _, TransportAction};

const RATE: u32 = 48_000;
/// Each piece of media: a few seconds of a moving tone, stereo.
const MEDIA_SECONDS: f64 = 4.0;

/// The device block's length, for the clock thread's promotion.
static PERIOD_NS: AtomicU64 = AtomicU64::new(2_666_667);

/// On the null device's clock thread, before its first block: made
/// real-time for the device's block, as a sound card's thread is.
fn promote() {
    let period = Duration::from_nanos(PERIOD_NS.load(Ordering::Relaxed));
    let _ = realtime_thread::promote_current(realtime_thread::Role::Audio, period, None);
}

struct Args {
    case: String,
    scenario: Scenario,
    block: u32,
    workers: Option<usize>,
    ahead: bool,
    /// Buffer Guard's block and window.
    guard_block: u32,
    window_ms: u32,
    play_seconds: f64,
    warm_seconds: f64,
    record: bool,
    profile: String,
    /// Ask for real-time graph workers. The null clock always asks for audio priority.
    realtime: bool,
    /// The owner's song (the golden session) instead of a made-up one;
    /// with stand-in audio generated for its media; played from this many
    /// seconds.
    golden: bool,
    session: Option<PathBuf>,
    generate: bool,
    from: f64,
    /// Halfway through the measured play, a locate here: seconds, or the
    /// second where the most items start (`densest`: the drum edit).
    locate_to: Option<String>,
}

fn args() -> Args {
    let mut a = Args {
        case: "mix".into(),
        scenario: Scenario {
            tracks: 64,
            items_per_track: 16,
            processors: 2,
            weight: Weight::Medium,
            sends: 1,
            folder_size: 8,
            live: 0,
            live_instrument: None,
            seconds: 60.0,
            folder_processors: 0,
            master_processors: 0,
        },
        block: 128,
        workers: None,
        ahead: false,
        guard_block: 1_024,
        window_ms: 200,
        play_seconds: 10.0,
        warm_seconds: 2.0,
        record: false,
        profile: "release-fast".into(),
        realtime: true,
        golden: false,
        session: None,
        generate: false,
        locate_to: None,
        from: 60.0,
    };
    let mut instrument = false;
    let words: Vec<String> = std::env::args().skip(1).collect();
    let mut it = words.iter();
    while let Some(word) = it.next() {
        let mut value = || it.next().cloned().unwrap_or_default();
        match word.as_str() {
            "--case" => a.case = value(),
            "--tracks" => a.scenario.tracks = value().parse().expect("--tracks N"),
            "--items" => a.scenario.items_per_track = value().parse().expect("--items N (per track)"),
            "--processors" => a.scenario.processors = value().parse().expect("--processors N (per track)"),
            "--weight" => a.scenario.weight = Weight::named(&value()).expect("--weight light|medium|heavy"),
            "--sends" => a.scenario.sends = value().parse().expect("--sends N (per track)"),
            "--folders" => a.scenario.folder_size = value().parse().expect("--folders N (tracks per folder, 0 none)"),
            "--live" => a.scenario.live = value().parse().expect("--live N (armed, monitored tracks)"),
            "--folder-fx" => a.scenario.folder_processors = value().parse().expect("--folder-fx N (reverbs per folder)"),
            "--master-fx" => a.scenario.master_processors = value().parse().expect("--master-fx N (reverbs on the master)"),
            "--song" => a.scenario.seconds = value().parse().expect("--song SECONDS"),
            "--block" => a.block = value().parse().expect("--block FRAMES"),
            "--workers" => a.workers = Some(value().parse().expect("--workers N")),
            "--ahead" | "--guard" => a.ahead = value() == "on",
            "--guard-block" => a.guard_block = value().parse().expect("--guard-block FRAMES"),
            "--window" => a.window_ms = value().parse().expect("--window MS"),
            "--seconds" => a.play_seconds = value().parse().expect("--seconds S (measured)"),
            "--warm" => a.warm_seconds = value().parse().expect("--warm S"),
            "--instrument" => instrument = true,
            "--record" => a.record = true,
            "--rt" => a.realtime = value() != "off",
            "--session" => a.session = Some(PathBuf::from(value())),
            "--golden" => a.golden = true,
            "--generate" => a.generate = true,
            "--from" => a.from = value().parse().expect("--from SECONDS"),
            "--locate-to" => a.locate_to = Some(value()),
            // The cargo profile it was built in, as the command said it.
            "--profile" => a.profile = value(),
            // cargo bench's own.
            "--bench" => {}
            other => panic!("unknown argument {other}"),
        }
    }
    if instrument {
        a.scenario.live_instrument = Some(0);
    }
    a
}

/// Four pieces of media in the bench's own folder (under `target/`),
/// written once.
fn media() -> Vec<String> {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("bench-media");
    std::fs::create_dir_all(&folder).expect("the bench's media folder");
    (0..4u32)
        .map(|m| {
            let path = folder.join(format!("tone-{m}.wav"));
            if !path.exists() {
                let spec = hound::WavSpec {
                    channels: 2,
                    sample_rate: RATE,
                    bits_per_sample: 32,
                    sample_format: hound::SampleFormat::Float,
                };
                let mut writer = hound::WavWriter::create(&path, spec).expect("a WAV file");
                let frames = (MEDIA_SECONDS * f64::from(RATE)) as u32;
                for n in 0..frames {
                    let t = n as f32 / RATE as f32;
                    let sample = 0.1 * (t * (110.0 + 55.0 * m as f32) * std::f32::consts::TAU + (t * 0.7).sin()).sin();
                    writer.write_sample(sample).expect("a sample");
                    writer.write_sample(-sample).expect("a sample");
                }
                writer.finalize().expect("the WAV file closed");
            }
            path.display().to_string()
        })
        .collect()
}

/// A virtual keyboard the engine lists as a MIDI input, and the input's
/// place among the computer's inputs.
#[cfg(unix)]
fn keyboard(engine: &Engine) -> (midir::MidiOutputConnection, u8) {
    use midi_device::{Direction, MidiDevice as _, MidiDeviceAction};
    use midir::os::unix::VirtualOutput as _;
    let name = format!("studio bench keys {}", std::process::id());
    let keys = midir::MidiOutput::new("studio bench")
        .expect("the MIDI driver")
        .create_virtual(&name)
        .expect("a virtual source");
    let ports = Arc::new(midi_ports::MidiPorts::new("studio bench", midi_ports::Clock::monotonic()).expect("the MIDI driver answers"));
    let listed = ports.state();
    let inputs: Vec<_> = listed.devices(Direction::Input).collect();
    let device = inputs.iter().position(|port| port.name == name).expect("the keyboard is listed");
    ports
        .execute(MidiDeviceAction::EnableInput {
            port: inputs[device].id.clone(),
            enabled: true,
        })
        .expect("the input opens");
    engine.open_midi(ports);
    (keys, u8::try_from(device).expect("fewer than 256 inputs"))
}

/// Chords on the keyboard until `stop`: four notes every 120 ms, each
/// held 240 ms. How many notes it played.
#[cfg(unix)]
fn play_keys(mut keys: midir::MidiOutputConnection, stop: Arc<AtomicBool>) -> u64 {
    let chords: [[u8; 4]; 4] = [[48, 55, 60, 64], [45, 52, 57, 60], [41, 48, 53, 57], [43, 50, 55, 59]];
    let mut notes = 0u64;
    let mut held: Vec<u8> = Vec::new();
    let mut n = 0usize;
    while !stop.load(Ordering::Relaxed) {
        for note in held.drain(..) {
            let _ = keys.send(&[0x80, note, 0]);
        }
        for note in chords[n % chords.len()] {
            let _ = keys.send(&[0x90, note, 96]);
            notes += 1;
            held.push(note);
        }
        n += 1;
        std::thread::sleep(Duration::from_millis(120));
    }
    for note in held {
        let _ = keys.send(&[0x80, note, 0]);
    }
    notes
}

/// The process's CPU time so far (user and system).
fn process_cpu() -> Duration {
    // SAFETY: `getrusage` fills the struct it's handed; a zeroed one is valid.
    let usage = unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &mut usage);
        usage
    };
    let tv = |t: libc::timeval| Duration::new(t.tv_sec as u64, (t.tv_usec as u32) * 1_000);
    tv(usage.ru_utime) + tv(usage.ru_stime)
}

/// Each core's (busy, total) ticks so far, as the system counts them.
#[cfg(target_os = "macos")]
fn core_ticks() -> Vec<(u64, u64)> {
    unsafe extern "C" {
        fn mach_host_self() -> u32;
        fn host_processor_info(host: u32, flavor: i32, count: *mut u32, info: *mut *mut i32, info_count: *mut u32) -> i32;
    }
    const PROCESSOR_CPU_LOAD_INFO: i32 = 2;
    let (mut count, mut info, mut info_count) = (0u32, std::ptr::null_mut::<i32>(), 0u32);
    // SAFETY: the kernel hands back `count` cores of four tick counters
    // (user, system, idle, nice); the few bytes are left to the process.
    unsafe {
        if host_processor_info(mach_host_self(), PROCESSOR_CPU_LOAD_INFO, &mut count, &mut info, &mut info_count) != 0 || info.is_null() {
            return Vec::new();
        }
        let ticks = std::slice::from_raw_parts(info.cast::<u32>(), (count * 4) as usize);
        ticks
            .chunks_exact(4)
            .map(|c| {
                let busy = u64::from(c[0]) + u64::from(c[1]) + u64::from(c[3]);
                (busy, busy + u64::from(c[2]))
            })
            .collect()
    }
}

#[cfg(target_os = "linux")]
fn core_ticks() -> Vec<(u64, u64)> {
    let stat = std::fs::read_to_string("/proc/stat").unwrap_or_default();
    stat.lines()
        .filter(|line| line.starts_with("cpu") && line.as_bytes().get(3).is_some_and(u8::is_ascii_digit))
        .map(|line| {
            let n: Vec<u64> = line.split_whitespace().skip(1).filter_map(|v| v.parse().ok()).collect();
            let idle = n.get(3).copied().unwrap_or(0) + n.get(4).copied().unwrap_or(0);
            let total: u64 = n.iter().sum();
            (total - idle, total)
        })
        .collect()
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn core_ticks() -> Vec<(u64, u64)> {
    Vec::new()
}

fn machine() -> String {
    let mut name = [0u8; 256];
    // SAFETY: the buffer is as long as said.
    unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len()) };
    let end = name.iter().position(|b| *b == 0).unwrap_or(0);
    let host = String::from_utf8_lossy(&name[..end]).to_lowercase();
    host.split('.').next().unwrap_or("unknown").to_string()
}

fn commit() -> String {
    std::process::Command::new("git")
        .args(["rev-parse", "--short=9", "HEAD"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .ok()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .unwrap_or_default()
}

fn set_render_ahead(engine: &Engine, on: bool) {
    let body: action_call::Value =
        serde_json::from_value(serde_json::json!({"action": "render_ahead.set_render_ahead", "on": on})).expect("an object");
    let action = actions::Action::from_value(body).expect("render_ahead.set_render_ahead");
    engine
        .run(actions::Request {
            by: session::Author::LOCAL,
            action,
        })
        .expect("the setting");
}

/// The golden session written out as a project in the bench's own folder
/// (under `target/`), its media beside it: the owner's (`GOLDEN_MEDIA`,
/// linked), generated stand-ins (`--generate`), or none (media offline:
/// the items are silent).
fn golden(a: &Args) -> PathBuf {
    let project = golden_session::project();
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("golden-bench").join("session");
    std::fs::create_dir_all(&folder).expect("the bench's golden folder");
    let file = folder.join("unbreakable.json");
    std::fs::write(&file, serde_json::to_string(&*project).expect("the project as JSON")).expect("written");
    let real = std::env::var_os(golden_session::MEDIA_ENV).map(PathBuf::from);
    let extents = benchmark_scenarios::media_extents(&project, true);
    let (mut files, mut seconds) = (0usize, 0f64);
    for (source, extent) in &extents {
        let path = folder.join(source);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("a media folder");
        }
        if let Some(real) = &real {
            let target = real.join(source);
            if target.exists() && !path.exists() {
                #[cfg(unix)]
                let _ = std::os::unix::fs::symlink(&target, &path);
            }
            continue;
        }
        if !a.generate {
            continue;
        }
        let frames = ((extent + 1.0) * f64::from(RATE)) as u32;
        let current = hound::WavReader::open(&path).is_ok_and(|reader| reader.duration() >= frames);
        if !current {
            stand_in(&path, frames, files as u32);
        }
        files += 1;
        seconds += extent + 1.0;
    }
    println!(
        "golden session: {} media files sounding (of {} referenced); {}",
        extents.len(),
        benchmark_scenarios::media_extents(&project, false).len(),
        if real.is_some() {
            "the owner's media linked".to_string()
        } else if a.generate {
            format!(
                "{files} stand-ins generated or kept ({:.0} min of mono 16-bit audio)",
                seconds / 60.0
            )
        } else {
            "media offline (the items are silent; the players and effects still run)".to_string()
        }
    );
    file
}

/// `frames` of stand-in audio at `path`: mono, 16-bit, a tone of its own
/// with a little noise, so every effect has something to work on.
fn stand_in(path: &Path, frames: u32, n: u32) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).expect("a stand-in WAV");
    let hz = 80.0 + 37.0 * (n % 23) as f32;
    let mut seed = 0x9e37_79b9_u32.wrapping_mul(n + 1);
    for k in 0..frames {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let noise = (seed as f32 / u32::MAX as f32 - 0.5) * 0.05;
        let t = k as f32 / RATE as f32;
        let sample = 0.2 * (t * hz * std::f32::consts::TAU).sin() + noise;
        writer.write_sample((sample * f32::from(i16::MAX)) as i16).expect("a sample");
    }
    writer.finalize().expect("the stand-in closed");
}

/// The second of the song where the most audio items start (the drum
/// edit's slices): where a locate is hardest on the reader.
fn densest(project: &project::ProjectState) -> f64 {
    let mut starts = std::collections::BTreeMap::<i64, usize>::new();
    for item in project.items.all().iter().filter(|item| item.kind == audio_item::KIND) {
        *starts.entry(item.position.floor() as i64).or_default() += 1;
    }
    starts.into_iter().max_by_key(|(_, n)| *n).map_or(0.0, |(second, _)| second as f64)
}

/// Set up the same monitored inputs on scratch songs as on generated ones.
fn monitor_session(engine: &Engine, count: usize, from: f64, until: f64) {
    if count == 0 {
        return;
    }
    let state = engine.project.state();
    let mut monitored = Vec::new();
    let mut actions = Vec::new();
    for track in state.tracks.all() {
        let strip = state.mixer.strip(track.id);
        let sounding = !strip.muted
            && state
                .items
                .on(track.id)
                .any(|item| item.kind == audio_item::KIND && !item.muted && item.position < until && item.position + item.length > from);
        if monitored.len() < count && sounding {
            monitored.push(track.id);
            actions.extend(benchmark_scenarios::live_audio(track.id));
        } else if strip.armed {
            actions.push(
                mixer::MixerAction::SetRecordArm {
                    id: track.id,
                    armed: false,
                }
                .into(),
            );
        }
    }
    assert_eq!(monitored.len(), count, "not enough audio tracks in the measured section");
    engine.project.execute_all(actions).expect("set the scratch mix's live inputs");
    let live = engine.live_tracks();
    assert!(monitored.iter().all(|id| live.contains(id)));
    println!("monitoring {monitored:?}, {} tracks live including routing", live.len());
}

fn golden_layout(engine: &Engine) -> benchmark_scenarios::Layout {
    use project::Project as _;
    let state = engine.project.state();
    // The effect nodes the engine built (a chain run as one is one).
    let effects = engine.effects().len();
    benchmark_scenarios::Layout {
        tracks: state.tracks.all().iter().map(|track| track.id).collect(),
        items: state.items.all().len(),
        effects,
        sends: state.routing.sends().len(),
        ..benchmark_scenarios::Layout::default()
    }
}

fn main() {
    let a = args();
    let load_average = {
        let mut loads = [0f64; 3];
        // SAFETY: three slots, as asked.
        unsafe { libc::getloadavg(loads.as_mut_ptr(), 3) };
        loads[0]
    };
    PERIOD_NS.store(u64::from(a.block) * 1_000_000_000 / u64::from(RATE), Ordering::Relaxed);
    let media = media();
    let engine = studio_parts::start(Config {
        output: Output::Null,
        block_frames: a.block,
        workers: a.workers,
        on_audio_thread: a.realtime.then_some(promote as fn()),
        realtime_workers: Some(a.realtime),
        capacity: 64 + a.scenario.tracks * (8 + a.scenario.processors + a.scenario.sends) + 16,
        // The baseline has no Buffer Guard at all (its graph sized for the
        // device's block alone), not one that is off.
        buffer_guard: a.ahead.then_some(studio_engine::BufferGuard {
            block: a.guard_block,
            window_ms: a.window_ms,
        }),
        ..Config::default()
    })
    .expect("the engine starts on the null device");
    set_render_ahead(&engine, a.ahead);
    let mut scenario = a.scenario.clone();
    #[cfg(unix)]
    let keys = scenario.live_instrument.map(|_| {
        let (keys, device) = keyboard(&engine);
        scenario.live_instrument = Some(device);
        keys
    });
    // The golden session's stand-in audio is made before the clock starts.
    let golden_file = a.session.clone().or_else(|| a.golden.then(|| golden(&a)));
    let opened = Instant::now();
    let (layout, loop_range) = if let Some(file) = &golden_file {
        engine.open(file).expect("the session opens");
        monitor_session(&engine, scenario.live, a.from, a.from + a.warm_seconds + a.play_seconds);
        if let Some(fault) = engine.graph_fault() {
            panic!("the session graph: {fault}");
        }
        (
            golden_layout(&engine),
            (a.from, a.from + 60.0_f64.max(a.warm_seconds + a.play_seconds + 1.0)),
        )
    } else {
        let (actions, layout) = scenario.actions(&media);
        engine.project.execute_all(actions).expect("the song builds");
        (layout, (0.0, scenario.seconds))
    };
    let open_ms = opened.elapsed().as_secs_f64() * 1e3;
    for action in [
        TransportAction::SetMetronome { on: false },
        TransportAction::SetLoopRange {
            start: loop_range.0,
            end: loop_range.1,
        },
        TransportAction::SetLooping { on: true },
        TransportAction::Seek { seconds: loop_range.0 },
        TransportAction::Play,
    ] {
        engine.transport.execute(action).expect("the transport");
    }
    let heard = engine.device_heard().expect("the null device");
    // Only the control thread polls. Keep the same total warm-up even
    // when the chosen section starts with silence.
    let warm = Duration::from_secs_f64(a.warm_seconds);
    let warming = Instant::now();
    while a.session.is_some() && heard.loudest() == 0.0 && warming.elapsed() < warm {
        std::thread::sleep(Duration::from_micros(250));
    }
    let first_sound_ms = (a.session.is_some() && heard.loudest() > 0.0).then(|| opened.elapsed().as_secs_f64() * 1e3);
    std::thread::sleep(warm.saturating_sub(warming.elapsed()));
    let warm_health = engine.audio_health().unwrap_or_default();

    let stop = Arc::new(AtomicBool::new(false));
    #[cfg(unix)]
    let player = keys.map(|keys| {
        let stop = stop.clone();
        std::thread::spawn(move || play_keys(keys, stop))
    });
    heard.times().reset();
    let (cpu0, cores0, wall0) = (process_cpu(), core_ticks(), Instant::now());
    let short_at_start = engine.media_underruns();
    let mut locate_report = String::new();
    let mut located = None;
    if let Some(to) = &a.locate_to {
        let seconds = if to == "densest" {
            use project::Project as _;
            densest(&engine.project.state())
        } else {
            to.parse().expect("--locate-to SECONDS|densest")
        };
        std::thread::sleep(Duration::from_secs_f64(a.play_seconds / 2.0));
        let before = engine.media_underruns();
        // As any front end locates: through the engine (which reads where
        // it lands before the transport moves).
        engine
            .execute(studio_engine::EngineAction::Transport(TransportAction::Seek { seconds }))
            .expect("the locate");
        std::thread::sleep(Duration::from_secs_f64(a.play_seconds / 2.0));
        located = Some((seconds, engine.media_underruns() - before));
        locate_report = format!(
            "; a locate to {seconds:.1} s: {} short before it, {} after",
            before - short_at_start,
            engine.media_underruns() - before
        );
    } else if std::env::var_os("BENCH_TRACE").is_some() {
        for _ in 0..a.play_seconds as u64 {
            std::thread::sleep(Duration::from_secs(1));
            let h = engine.audio_health().unwrap_or_default();
            println!(
                "trace: fill {:.0} ms, aim {:.0} ms, underruns {}, restarts {}, rewinds {}, load {:.2}",
                h.ahead_ms, h.ahead_aim_ms, h.ahead_underruns, h.ahead_restarts, h.ahead_rewinds, h.ahead_load
            );
        }
    } else {
        std::thread::sleep(Duration::from_secs_f64(a.play_seconds));
    }
    let (cpu1, cores1, wall) = (process_cpu(), core_ticks(), wall0.elapsed());
    let playback_short = engine.media_underruns().saturating_sub(short_at_start);
    let times = heard.times().summary();
    let health = engine.audio_health().unwrap_or_default();
    if a.session.is_some() {
        println!("audio: {}", serde_json::to_string(&health).unwrap());
        println!("clock: {:?}, media short: {}", heard.granted(), playback_short);
        let mut meters = engine.meters();
        meters.sort_by(|a, b| b.stats.mean_micros.total_cmp(&a.stats.mean_micros));
        for meter in meters {
            let stats = meter.stats;
            println!(
                "node {} {} {:.3} us mean, {} us p99, {:.3} us max, {} blocks",
                meter.node.as_deref().unwrap_or("-"),
                meter.name,
                stats.mean_micros,
                stats.p99_micros,
                stats.max_micros,
                stats.blocks
            );
        }
    }
    stop.store(true, Ordering::Relaxed);
    #[cfg(unix)]
    let notes = player.map_or(0, |p| p.join().unwrap_or(0));
    #[cfg(not(unix))]
    let notes = 0;

    let per_core: Vec<f64> = cores0
        .iter()
        .zip(&cores1)
        .map(|((b0, t0), (b1, t1))| if t1 > t0 { (b1 - b0) as f64 / (t1 - t0) as f64 } else { 0.0 })
        .collect();
    let us = |ns: u64| ns as f64 / 1e3;
    let report = Report {
        case: {
            let mut case = a.case.clone();
            if a.session.is_some() {
                case = "session".into();
            } else if a.golden {
                case = format!("golden{}", if a.generate { " (generated audio)" } else { " (media offline)" });
            }
            if a.realtime {
                case
            } else {
                format!("{case} (normal-priority workers)")
            }
        },
        machine: machine(),
        profile: if cfg!(debug_assertions) {
            format!("{} (debug assertions)", a.profile)
        } else {
            a.profile.clone()
        },
        commit: commit(),
        block_frames: a.block,
        rate: RATE,
        workers: a.workers.unwrap_or_else(graph_engine::workers_for_this_machine),
        render_ahead: a.ahead,
        tracks: layout.tracks.len() + layout.folders.len() + layout.returns.len() + usize::from(layout.instrument.is_some()),
        items: layout.items,
        effects: layout.effects,
        sends: layout.sends,
        live: scenario.live,
        live_instrument: layout.instrument.is_some(),
        open_ms,
        seconds: wall.as_secs_f64(),
        blocks: times.blocks,
        deadline_us: f64::from(a.block) * 1e6 / f64::from(RATE),
        p50_us: us(times.p50_ns),
        p99_us: us(times.p99_ns),
        p999_us: us(times.p999_ns),
        worst_us: us(times.worst_ns),
        mean_us: us(times.mean_ns),
        missed: times.missed,
        incidents: times.incidents,
        first_sound_ms,
        late_worst_us: us(times.late_worst_ns),
        cpu_cores: (cpu1 - cpu0).as_secs_f64() / wall.as_secs_f64(),
        per_core,
        notes,
        load_average,
        guard_block: if a.ahead { a.guard_block } else { 0 },
        window_ms: if a.ahead { a.window_ms } else { 0 },
        ahead_underruns: health.ahead_underruns.saturating_sub(warm_health.ahead_underruns),
        ahead_restarts: health.ahead_restarts.saturating_sub(warm_health.ahead_restarts),
        ahead_load: health.ahead_load,
        media_short: engine.media_underruns(),
        playback_short,
        locate_to_s: located.map(|(seconds, _)| seconds),
        media_short_after_locate: located.map(|(_, short)| short),
        media_windows: engine.media_streamed().0,
        media_held_mb: engine.media_streamed().1 as f64 / 1e6,
    };
    let (worst, p999) = report.of_deadline();
    println!(
        "{} on {} ({}, {}), {} frames at {} Hz, {} workers, render-ahead {}",
        report.case,
        report.machine,
        report.profile,
        report.commit,
        report.block_frames,
        report.rate,
        report.workers,
        if report.render_ahead { "on" } else { "off" }
    );
    println!(
        "song: {} tracks, {} items, {} effects, {} sends, {} live{}; built in {:.0} ms",
        report.tracks,
        report.items,
        report.effects,
        report.sends,
        report.live,
        if report.live_instrument {
            format!(", a live instrument ({} notes)", report.notes)
        } else {
            String::new()
        },
        report.open_ms
    );
    println!(
        "{} blocks over {:.1} s, deadline {:.0} µs: p50 {:.0} µs, p99 {:.0} µs, p99.9 {:.0} µs ({:.0}%), worst {:.0} µs ({:.0}%), missed {} in {} incidents, latest wake {:.0} µs",
        report.blocks,
        report.seconds,
        report.deadline_us,
        report.p50_us,
        report.p99_us,
        report.p999_us,
        p999 * 100.0,
        report.worst_us,
        worst * 100.0,
        report.missed,
        report.incidents,
        report.late_worst_us
    );
    println!(
        "loudest sample handed to the device: {:.3} (the mix sounds); clip-blocks short of the reader: {} in all{locate_report}; {} windows streaming, {:.1} MB held",
        heard.loudest(),
        report.media_short,
        report.media_windows,
        report.media_held_mb
    );
    let cores: Vec<String> = report.per_core.iter().map(|c| format!("{:.0}", c * 100.0)).collect();
    println!(
        "cpu: {:.2} cores; per core % [{}]; load average {:.1} at the start",
        report.cpu_cores,
        cores.join(" "),
        report.load_average
    );
    if report.render_ahead {
        println!(
            "buffer guard: blocks of {} ahead, window {} ms; {} restarts, {} underruns, rendering ahead at {:.2} of real time",
            report.guard_block, report.window_ms, report.ahead_restarts, report.ahead_underruns, report.ahead_load
        );
    }
    println!("{}", report.line());
    if a.record {
        let file = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../perf/results")
            .join(format!("{}.jsonl", report.machine));
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("perf/results");
        let mut out = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&file)
            .expect("the results file");
        writeln!(out, "{}", report.line()).expect("the line written");
        println!("recorded in {}", file.display());
    }
    drop(engine);
}
