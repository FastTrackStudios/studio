//! Old Studio's render-scheduler suites, ported: `6985ad98f`
//! `crates/studio-engine/daw/standalone/src/audio_engine/render/parallel_tests.rs`
//! (4: a song of nested folders, sends and stateful latent effects renders
//! the same samples on one thread as on many) and the 2 unit tests of
//! `render/parallel.rs` (the lane pool the tracks ran on).
//!
//! Rendering on several threads: `graph-engine`'s worker pool runs each
//! depth of the graph's independent processors side by side
//! (`graph_with_workers`; the engine's `Config::workers`), and must render
//! what one thread renders, bit for bit.
//!
//! What changed in the meaning, said once:
//! - The old test effect (`Work:<stages>:<latency>`, an in-process
//!   `PluginInstance`) is a processor hosted by an in-process plug-in host
//!   here (`old_support::InProcess`), one plug-in per stages and latency.
//!   It ignores a key: a hosted plug-in has no key input in the new graph
//!   (only the built-in gate takes one), so the Trig's send into its Kick
//!   In's channels 3 and 4 is in the song, as in the old one, and keys
//!   nothing.
//! - Old `ProjectRenderer::offline` with its taps is the engine's playback
//!   here, its master; the old taps' check (every track's post-fader) is
//!   in the scenario of the ignored tests.
//! - Old "realtime render (its own lane pool) against the offline one" is
//!   the engine's playback against the render service's copy of the song.
//! - The lane pool's own tests (`parallel.rs`) protected that every job
//!   runs once a batch and sees what came before it: with no pool, they
//!   are ported as that behaviour of the graph, every effect run once a
//!   block, its state carried to the next; they hold on one thread now and
//!   must on many.

#[allow(dead_code)] // each old suite's port uses part of it
mod old_support;

use std::sync::{
    Arc,
    atomic::{AtomicI64, Ordering},
};

use audio::Audio;
use effect_chains::Owner;
use mixer::{MasterWord, MixerAction, StripId};
use old_support::{InProcess, Making, Plug, RATE, Song, left_of_file};
use processor::{Inputs, Outputs, Port, Processor};
use project::ProjectAction;
use routing::{Channels, Destination, RoutingAction, Send, SendId, Tap};
use time::Block;
use track::TrackId;

const THROUGH: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];

/// A test effect with memory and a cost (old `Work`): `stages` one-pole
/// filters in a row, then `latency` frames of delay (and it says so). A
/// block run with the wrong state, input or delay shows.
struct Work {
    stages: Vec<[f32; 2]>,
    line: Vec<[f32; 2]>,
    at: usize,
    making: Making,
}

impl Processor for Work {
    fn name(&self) -> &'static str {
        "work"
    }

    fn ports(&self) -> &[Port] {
        THROUGH
    }

    fn latency(&self) -> u32 {
        self.line.len() as u32
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        self.making.ran.fetch_add(1, Ordering::Relaxed);
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let frames = (block.frames as usize).min(out.frames());
        let right = 1.min(input.channels() - 1);
        for f in 0..frames {
            let (mut l, mut r) = (input.channel(0)[f], input.channel(right)[f]);
            for (s, st) in self.stages.iter_mut().enumerate() {
                let c = 0.02 + 0.6 * ((s % 13) as f32 / 13.0);
                st[0] += c * (l - st[0]);
                st[1] += c * (r - st[1]);
                l = st[0] * 0.9 + l * 0.1;
                r = st[1] * 0.9 + r * 0.1;
            }
            if !self.line.is_empty() {
                let [dl, dr] = std::mem::replace(&mut self.line[self.at], [l, r]);
                self.at = (self.at + 1) % self.line.len();
                (l, r) = (dl, dr);
            }
            out.channel_mut(0)[f] = l;
            if out.channels() > 1 {
                out.channel_mut(1)[f] = r;
            }
        }
    }
}

/// `work.<stages>.<latency>`.
fn work_id(stages: usize, latency: usize) -> &'static str {
    Box::leak(format!("work.{stages}.{latency}").into_boxed_str())
}

fn work(stages: usize, latency: usize) -> Plug {
    Plug::new(work_id(stages, latency), latency as u32, move |making| {
        Box::new(Work {
            stages: vec![[0.0; 2]; stages],
            line: vec![[0.0; 2]; latency],
            at: 0,
            making,
        })
    })
}

/// Noise of its own for each item, `seconds` long.
fn noise(seed: u32, seconds: f64) -> Vec<f32> {
    let mut x = seed.wrapping_mul(2_654_435_761).max(1);
    (0..(seconds * f64::from(RATE)) as usize)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x as f32 / u32::MAX as f32 - 0.5) * 0.4
        })
        .collect()
}

/// The song (old `kit_song`): `kits` drum folders, each a Kit folder
/// holding a Kick folder (In, Out), a Snare folder (Top, Bottom), OH and
/// Rooms; a Trig keying each Kick In; a Verb bus every Snare Top sends to
/// pre-FX, every Kick folder post-fader (at half, panned -0.3) and every
/// Rooms post-FX; and a Bass. Every track has a `Work` of `stages` (more
/// on the folders), two of them latent (Kick Out 64, Snare Top 32). OH at
/// 0.7, Snare Bot panned 0.4 and inverted, the master at 0.6. Every
/// leaf's item its own noise, at most 8 s.
fn kit_song(name: &str, kits: usize, stages: usize, seconds: f64, block: u32) -> (Song, Arc<InProcess>) {
    kit_song_on(name, kits, stages, seconds, block, None)
}

/// [`kit_song`], the graph on `workers` threads beside the real-time one.
fn kit_song_on(name: &str, kits: usize, stages: usize, seconds: f64, block: u32, workers: Option<usize>) -> (Song, Arc<InProcess>) {
    kit_song_with(name, kits, stages, seconds, block, workers, false)
}

/// [`kit_song_on`], the workers made real-time for the block if `realtime`.
fn kit_song_with(
    name: &str,
    kits: usize,
    stages: usize,
    seconds: f64,
    block: u32,
    workers: Option<usize>,
    realtime: bool,
) -> (Song, Arc<InProcess>) {
    let mut plugs = vec![
        work(stages, 0),
        work(stages, 64),
        work(stages, 32),
        work(stages * 2, 0),
        work(stages * 3, 0),
    ];
    plugs.dedup_by(|a, b| a.id == b.id);
    let host = InProcess::new(plugs);
    let song = Song::configured(
        &format!("parallel-{name}"),
        Some(&host),
        studio_engine::Config {
            output: studio_engine::Output::Offline,
            block_frames: block,
            workers,
            realtime_workers: Some(realtime),
            ..studio_engine::Config::default()
        },
    );
    let mut next = 0;
    let mut add = |name: String, parent: Option<u64>| {
        next += 1;
        song.track(next, &name, parent);
        next
    };
    let mut leaves = Vec::new();
    let mut folders = Vec::new();
    let mut fx = Vec::new();
    let mut sends = Vec::new();
    let verb_and_bass = (kits * 10 + 1, kits * 10 + 2);
    let verb = TrackId(verb_and_bass.0 as u64);
    for k in 0..kits {
        let kit = add(format!("Kit {k}"), None);
        let kick = add(format!("Kick {k}"), Some(kit));
        let snare = add(format!("Snare {k}"), Some(kit));
        let kick_in = add(format!("Kick In {k}"), Some(kick));
        let kick_out = add(format!("Kick Out {k}"), Some(kick));
        let snare_top = add(format!("Snare Top {k}"), Some(snare));
        let snare_bot = add(format!("Snare Bot {k}"), Some(snare));
        let oh = add(format!("OH {k}"), Some(kit));
        let rooms = add(format!("Rooms {k}"), Some(kit));
        let trig = add(format!("Trig {k}"), None);
        leaves.extend([kick_in, kick_out, snare_top, snare_bot, oh, rooms, trig]);
        folders.extend([kit, kick, snare]);
        fx.extend([
            (kick_in, work_id(stages, 0)),
            (kick_out, work_id(stages, 64)),
            (snare_top, work_id(stages, 32)),
            (snare_bot, work_id(stages, 0)),
            (oh, work_id(stages, 0)),
            (rooms, work_id(stages, 0)),
            (kick, work_id(stages * 2, 0)),
            (snare, work_id(stages * 2, 0)),
            (kit, work_id(stages * 3, 0)),
        ]);
        let base = (k * 4) as u64;
        sends.push(Send {
            tap: Tap::PreFx,
            ..Send::to_track(SendId(base + 1), TrackId(snare_top), verb)
        });
        sends.push(Send {
            tap: Tap::PreFader,
            ..Send::to_track(SendId(base + 2), TrackId(rooms), verb)
        });
        sends.push(Send {
            gain: 0.5,
            pan: -0.3,
            ..Send::to_track(SendId(base + 3), TrackId(kick), verb)
        });
        sends.push(Send::new(
            SendId(base + 4),
            TrackId(trig),
            Destination::Track {
                track: TrackId(kick_in),
                channels: Channels { start: 2, count: 2 },
            },
        ));
        song.act(ProjectAction::Routing(RoutingAction::SetParentSend {
            track: TrackId(trig),
            on: false,
        }));
        song.act(ProjectAction::Mixer(MixerAction::SetVolume {
            id: StripId::Track(TrackId(oh)),
            gain: 0.7,
        }));
        song.act(ProjectAction::Mixer(MixerAction::SetPan {
            id: StripId::Track(TrackId(snare_bot)),
            pan: 0.4,
        }));
        song.act(ProjectAction::Mixer(MixerAction::SetPolarity {
            id: StripId::Track(TrackId(snare_bot)),
            inverted: true,
        }));
    }
    let verb_id = add("Verb".into(), None);
    let bass = add("Bass".into(), None);
    assert_eq!((verb_id as usize, bass as usize), verb_and_bass);
    leaves.push(bass);
    fx.push((verb_id, work_id(stages * 2, 0)));
    fx.push((bass, work_id(stages, 0)));
    // Each item's noise seeded by its place: the same song every run.
    for (i, track) in leaves.iter().enumerate() {
        song.audio(*track, *track, 0.0, &noise(i as u32 + 1, seconds.min(8.0)));
    }
    for (n, (track, id)) in fx.iter().enumerate() {
        song.effect(Owner::Track(TrackId(*track)), 1_000 + n as u64, &format!("clap:{id}"), &[]);
    }
    for send in sends {
        song.act(ProjectAction::Routing(RoutingAction::AddSend { send }));
    }
    song.act(ProjectAction::Mixer(MixerAction::SetVolume {
        id: StripId::Master(MasterWord::Master),
        gain: 0.6,
    }));
    let _ = folders;
    (song, host)
}

/// The master, `blocks` blocks of `frames` played from the start, both
/// channels.
fn render(song: &Song, blocks: u64, frames: u32) -> Vec<f32> {
    song.play_from(0.0);
    song.render(blocks * u64::from(frames))
}

/// The bits of every sample, as one number (FNV-1a).
fn print(samples: &[f32]) -> u64 {
    samples.iter().fold(0xcbf2_9ce4_8422_2325, |hash, sample| {
        (hash ^ u64::from(sample.to_bits())).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// (Six kits, four seconds: the size at which a worker late from one depth
/// once claimed a step of the next, a bug three kits didn't show.)
#[test]
fn a_render_on_many_threads_is_the_render_on_one_sample_for_sample() {
    let (song, _) = kit_song_on("many-0", 6, 2, 4.0, 512, Some(0));
    let one = render(&song, 375, 512);
    let rms = (one.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / one.len() as f64).sqrt();
    assert!(rms > 0.01, "the song is heard (rms {rms})");
    for threads in [1, 3, 7, 7] {
        let (song, _) = kit_song_on(&format!("many-{threads}"), 6, 2, 4.0, 512, Some(threads));
        assert_eq!(song.engine().workers(), threads);
        let many = render(&song, 375, 512);
        if let Some(k) = one.iter().zip(&many).position(|(a, b)| a.to_bits() != b.to_bits()) {
            panic!("{threads} workers: first difference at sample {k}: {} against {}", many[k], one[k]);
        }
    }
}

/// Old `the_scheduler_renders_what_the_topo_loop_rendered`: a render on
/// several workers is, bit for bit, the render on one thread in the
/// graph's order. Old Studio pinned its own engine's prints
/// (`BEFORE_MASTER` 4_633_907_255_700_715_687, `BEFORE_TAPS`
/// 17_720_041_530_141_603_407); those say nothing of this engine, and a
/// print taken on one platform isn't another's (libm), so the one-thread
/// render is made in the test and the five-worker render compared with it.
#[test]
fn the_scheduler_renders_what_the_topo_loop_rendered() {
    let (one, _) = kit_song_on("pinned-0", 3, 4, 2.0, 512, Some(0));
    let (five, _) = kit_song_on("pinned-5", 3, 4, 2.0, 512, Some(5));
    assert_eq!(print(&render(&five, 40, 512)), print(&render(&one, 40, 512)));
}

/// The render's speed against real time on each worker count of
/// `BENCH_THREADS` (workers beside the real-time thread: `0,1,3,7` is 1,
/// 2, 4 and 8 threads), each a fresh song, and its print (the same for
/// every count). The workers real-time for the block as a live engine's
/// are (`BENCH_REALTIME=0`: not), with what they were given and the blocks
/// the real-time thread waited for them.
#[test]
#[ignore = "a measurement: run by hand"]
fn render_scheduler_bench() {
    let number = |name: &str, default: usize| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default);
    let (kits, stages) = (number("BENCH_KITS", 6), number("BENCH_STAGES", 48));
    let seconds = 20.0;
    let blocks = (seconds * f64::from(RATE)) as u64 / 1_024;
    let threads: Vec<usize> = std::env::var("BENCH_THREADS")
        .ok()
        .map(|v| v.split(',').filter_map(|n| n.parse().ok()).collect())
        .unwrap_or_else(|| vec![0]);
    let mut report = format!("{kits} kits, {stages} stages a leaf effect, {seconds}s in {blocks} blocks of 1024\n");
    for t in threads {
        let realtime = std::env::var("BENCH_REALTIME").map_or(true, |v| v != "0");
        let (song, _) = kit_song_with(&format!("bench-{t}"), kits, stages, seconds, 1_024, Some(t), realtime);
        let _ = song.engine().audio_health();
        let began = std::time::Instant::now();
        let master = render(&song, blocks, 1_024);
        let ms = began.elapsed().as_secs_f64() * 1e3;
        let health = song.engine().audio_health().unwrap_or_default();
        report.push_str(&format!(
            "  {} threads: {:>6.2} ms a block  {:>5.1}x realtime  waited {} of {blocks} blocks, longest {:.3} ms  [{}]  (print {:x})\n",
            t + 1,
            ms / blocks as f64,
            seconds * 1e3 / ms,
            health.worker_waits,
            health.worker_wait_max_ms,
            if t == 0 {
                "no workers".to_string()
            } else {
                health.worker_priority.clone()
            },
            print(&master)
        ));
    }
    eprintln!("{report}");
}

/// The engine playing the song and the render service's copy of it render
/// the same song, sample for sample (old: a realtime renderer on its lane
/// pool against the serial offline one). Played from the start the
/// playback is the song's latency late; the render is lined up. They are
/// compared past play's fade in.
#[test]
fn a_realtime_render_is_the_offline_render_sample_for_sample() {
    use render::Listening as _;
    let (song, _) = kit_song("realtime", 2, 4, 1.0, 256);
    let late = song.engine().latency().unwrap() as usize;
    assert_eq!(late, 64, "Kick Out's 64");
    song.play_from(0.0);
    let played = song.render_left(40 * 256);
    let files = song
        .engine()
        .listening
        .render_mix(render::RenderMix {
            request: render::RenderRequest::default(),
            bypass_signal: false,
            exact: true,
            full: false,
        })
        .expect("a render");
    let rendered = left_of_file(&song.folder.join("Song").join(&files[0].path));
    let frames = 40 * 256 - late;
    assert!(rendered.len() >= frames, "{} frames rendered", rendered.len());
    // From past play's fade in (`bba10fa4a`: play fades in each strip over
    // `transport::DECLICK_FRAMES`; the render begins whole). Old Studio
    // compared from frame 0.
    let faded = transport::DECLICK_FRAMES as usize;
    let first = (faded..frames).find(|&f| played[f + late].to_bits() != rendered[f].to_bits());
    assert_eq!(
        first.map(|f| (f, played[f + late], rendered[f])),
        None,
        "the render differs from playback at (frame, played, rendered)"
    );
}

/// Old `every_job_runs_once_per_batch` (a pool of 3, 40 jobs, 2,000
/// batches): every effect in the graph runs exactly once a block. Forty
/// tracks, each with a counting effect, 2,000 blocks.
#[test]
fn every_job_runs_once_per_batch() {
    let host = InProcess::new(vec![work(0, 0)]);
    let song = Song::new("parallel-once", 16, Some(&host));
    for track in 1..=40 {
        song.track(track, &format!("T{track}"), None);
        song.effect(Owner::Track(TrackId(track)), 100 + track, &format!("clap:{}", work_id(0, 0)), &[]);
    }
    song.play_from(0.0);
    let _ = song.render(2_000 * 16);
    let ran = host.ran(work_id(0, 0));
    assert_eq!(ran.len(), 40);
    assert!(ran.iter().all(|n| *n == 2_000), "{ran:?}");
}

/// An effect that checks its probe holds what it wrote the block before
/// (or nothing before its first block), and writes its count of blocks;
/// a mismatch is written as -1 and kept.
struct Seen {
    blocks: i64,
    probe: Arc<AtomicI64>,
}

impl Processor for Seen {
    fn name(&self) -> &'static str {
        "seen"
    }

    fn ports(&self) -> &[Port] {
        THROUGH
    }

    fn process(&mut self, _: &Block, _: &Inputs<'_>, _: &mut Outputs<'_>) {
        let before = if self.blocks == 0 { i64::MIN } else { self.blocks };
        if self.probe.load(Ordering::Acquire) != before {
            self.probe.store(-1, Ordering::Release);
            return;
        }
        self.blocks += 1;
        self.probe.store(self.blocks, Ordering::Release);
    }
}

/// Old `a_batch_sees_what_was_written_before_it_and_is_seen_after` (a
/// pool of 2, 16 jobs, 500 rounds): each effect sees what it wrote the
/// block before, and the control side sees each block's writes once it
/// has rendered. Sixteen tracks, 500 blocks.
#[test]
fn a_batch_sees_what_was_written_before_it_and_is_seen_after() {
    let host = InProcess::new(vec![Plug::new("seen", 0, |making| {
        Box::new(Seen {
            blocks: 0,
            probe: making.probe,
        })
    })]);
    let song = Song::new("parallel-seen", 16, Some(&host));
    for track in 1..=16 {
        song.track(track, &format!("T{track}"), None);
        song.effect(Owner::Track(TrackId(track)), 100 + track, "clap:seen", &[]);
    }
    song.play_from(0.0);
    for round in 1..500 {
        let _ = song.render(16);
        let probes = host.probes("seen");
        assert!(
            probes.len() == 16 && probes.iter().all(|p| *p == round),
            "round {round}: {probes:?}"
        );
    }
}
