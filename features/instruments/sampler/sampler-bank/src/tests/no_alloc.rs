//! `DocumentPlayer::process` says it allocates nothing and takes no lock
//! that can wait. Held to it, on the audio thread, block after block:
//!
//! - a schedule with legato prefires, played from the top;
//! - live input beside it (and the track's own notes dropped, and the
//!   transport stopped, the events played live);
//! - a new schedule swapped in at a block boundary, inline and built on the
//!   worker while the old one plays on;
//! - both kinds of seek: inline (bit-exact at the seek block) and deferred
//!   to the shadow bank on the worker, silent until it comes in, then faded in;
//! - all of these together while another thread publishes schedules;
//! - the bank as `sampler-engine`'s processor plays it live.
//!
//! **What holds.** All of it: the player's own code, and `sampler-dsp`'s
//! voice engine on the CSS-shaped fixture (zoned legato, CC dynamics,
//! keyswitches), which `sampler-engine`'s own guard (a one-zone sustain patch)
//! never reaches. The engine copies ids and layer labels into fixed-capacity
//! names (`engine::Name`) instead of strings, keeps its scratch at load (a
//! key's release records, a line's note order, the zones a short layers),
//! takes pitch shifters from a pool built at load and gives them back when a
//! voice ends, builds its default tables at load, and hands loop analysis to
//! a worker through a ring it made at load.
//!
//! Every test also digests what it rendered (`NO_ALLOC_DIGEST=<file>`
//! records it): the five whose blocks don't depend on a worker's timing
//! rendered bit for bit what they rendered before the engine stopped
//! allocating. The three with a worker (a seek or an edit built on it) differ
//! from one run to the next on any build, with when the worker comes in.
//!
//! Every allocation or free on the audio thread fails a test, naming it, how
//! many times the allocator was called and where from (sampled backtraces,
//! the sampler's own frames). `NO_ALLOC_REPORT_ONLY=1` prints that instead of
//! failing, and lets the test's own assertions run. The fixture library and
//! the song are the ones `document_player.rs` holds the output exact with.

// The fixture library and the song, shared with tests/document_player.rs.
#[path = "support/fixture.rs"]
#[allow(dead_code)] // each test target uses part of it
mod fixture;

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::{Cell, RefCell},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use crate::{BlockTransport, DocumentPlayer, Input, LiveEvent, Played, Schedule, SeekPolicy, TrackDocument};
use fixture::{Fixture, ID, song};

// ── an allocator that samples the call sites on the watched thread ──────

thread_local! {
    static WATCHED: Cell<bool> = const { Cell::new(false) };
    static TRACING: Cell<bool> = const { Cell::new(false) };
    /// Allocator calls made while watched.
    static CALLS: Cell<u64> = const { Cell::new(0) };
    /// The distinct call sites among the ones sampled.
    static SITES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// A backtrace is taken at each of the first calls, and at every this-many-th after.
const SAMPLE_FIRST: u64 = 96;
const SAMPLE_EVERY: u64 = 499;

/// The most distinct call sites kept.
const SITES_KEPT: usize = 24;

struct Watching;

fn called() {
    let _ = WATCHED.try_with(|watched| {
        // Capturing a backtrace allocates: not counted while it does.
        if !watched.get() || TRACING.with(Cell::get) {
            return;
        }
        let calls = CALLS.with(|calls| {
            calls.set(calls.get() + 1);
            calls.get()
        });
        if calls <= SAMPLE_FIRST || calls.is_multiple_of(SAMPLE_EVERY) {
            TRACING.with(|tracing| tracing.set(true));
            let site = ours(&std::backtrace::Backtrace::force_capture().to_string());
            SITES.with(|sites| {
                let mut sites = sites.borrow_mut();
                if sites.len() < SITES_KEPT && !sites.contains(&site) {
                    sites.push(site);
                }
            });
            TRACING.with(|tracing| tracing.set(false));
        }
    });
}

// SAFETY: every call is forwarded, with its pointer and layout, to the system allocator.
unsafe impl GlobalAlloc for Watching {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        called();
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        called();
        unsafe { System.dealloc(pointer, layout) }
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        called();
        unsafe { System.realloc(pointer, layout, size) }
    }
}

#[global_allocator]
static WATCHING: Watching = Watching;

/// A backtrace's innermost frames that are the sampler's (not std's, not
/// the test's), as one call site.
fn ours(trace: &str) -> String {
    let frames: Vec<&str> = trace
        .lines()
        .map(str::trim)
        .filter(|line| line.contains("::") && !line.starts_with("at "))
        .filter(|line| {
            ["sampler_bank", "sampler_dsp", "sample_stream", "amp_sim"]
                .iter()
                .any(|name| line.contains(name))
        })
        .map(|line| line.split_once(": ").map_or(line, |(_, frame)| frame))
        .take(5)
        .collect();
    if frames.is_empty() {
        "(no frame of the sampler's)".to_owned()
    } else {
        frames.join(" <- ")
    }
}

/// Stops watching when dropped, even by a panic.
struct Unwatch;

impl Drop for Unwatch {
    fn drop(&mut self) {
        WATCHED.with(|watched| watched.set(false));
    }
}

/// Run `work` on this thread, the audio thread, watched: it fails, naming
/// `what`, how many times the allocator was called and where from (sampled),
/// if it allocated or freed anything.
fn guarded<R>(what: &str, work: impl FnOnce() -> R) -> R {
    CALLS.with(|calls| calls.set(0));
    SITES.with(|sites| sites.borrow_mut().clear());
    let unwatch = Unwatch;
    WATCHED.with(|watched| watched.set(true));
    let result = work();
    drop(unwatch);
    let calls = CALLS.with(Cell::get);
    if calls > 0 {
        let sites = SITES.with(|sites| sites.borrow().iter().map(|site| format!("\n  - {site}")).collect::<String>());
        let report = format!("allocated in {what}: {calls} allocator calls on the audio thread, sampled at:{sites}");
        assert!(std::env::var_os("NO_ALLOC_REPORT_ONLY").is_some(), "{report}");
        eprintln!("{report}");
    }
    result
}

// ── a host, as far as the audio thread sees it ──────────────────────────

const BLOCK: usize = 256;

/// Every replay goes to the worker: no seek is inline.
const WORKER: SeekPolicy = SeekPolicy {
    inline_max_frames: 0,
    lead_frames: 4_800,
    catch_up_max: 48_000,
    fade_frames: 240,
};

/// Short replays inline (bit-exact at the seek block), long ones deferred.
const MIXED: SeekPolicy = SeekPolicy {
    inline_max_frames: 4_800,
    ..WORKER
};

/// What the blocks of a run were.
#[derive(Debug, Default, Clone, Copy)]
struct Tally {
    document: usize,
    live: usize,
    reconstructing: usize,
    last: Option<Played>,
}

impl Tally {
    fn add(&mut self, played: Played) {
        match played {
            Played::Document => self.document += 1,
            Played::Live => self.live += 1,
            Played::Reconstructing => self.reconstructing += 1,
        }
        self.last = Some(played);
    }

    fn blocks(&self) -> usize {
        self.document + self.live + self.reconstructing
    }

    fn then(mut self, later: Tally) -> Tally {
        self.document += later.document;
        self.live += later.live;
        self.reconstructing += later.reconstructing;
        self.last = later.last;
        self
    }
}

/// The schedule the host publishes at each block.
#[derive(Clone, Copy)]
enum Published<'a> {
    Nothing,
    One(&'a Arc<Schedule>),
    /// Another thread flips which of two is published.
    Flipping(&'a [Arc<Schedule>; 2], &'a AtomicUsize),
}

impl<'a> Published<'a> {
    fn now(self) -> Option<&'a Arc<Schedule>> {
        match self {
            Published::Nothing => None,
            Published::One(schedule) => Some(schedule),
            Published::Flipping(both, flipped) => Some(&both[flipped.load(Ordering::Relaxed) & 1]),
        }
    }
}

/// How the host plays a stretch.
#[derive(Clone, Copy)]
struct Mode {
    input: Input,
    playing: bool,
    /// Hand the block its live events.
    events: bool,
    /// Wait a little after each block, as a device's clock does, so the
    /// worker gets its time.
    pace: bool,
    /// A host that neither handed over its playback nor marks live input
    /// (REAPER): the events told apart by what the document plays.
    unclaimed: bool,
}

const TRACK: Mode = Mode {
    input: Input::Track,
    playing: true,
    events: false,
    pace: false,
    unclaimed: false,
};
const LIVE: Mode = Mode {
    input: Input::Live,
    playing: true,
    events: true,
    pace: false,
    unclaimed: false,
};

/// A running FNV-1a digest of every sample a test rendered: the proof that
/// making the engine allocation-free left its output bit for bit as it was
/// (`NO_ALLOC_DIGEST=<file>` records each test's, to compare two builds).
#[derive(Clone, Copy)]
struct Digest(u64);

impl Digest {
    const START: Digest = Digest(0xcbf2_9ce4_8422_2325);

    fn add(&mut self, samples: &[f32]) {
        for s in samples {
            for b in s.to_bits().to_le_bytes() {
                self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
            }
        }
    }

    /// Append `name digest` to the file `NO_ALLOC_DIGEST` names, if set.
    fn record(self, name: &str) {
        let Some(path) = std::env::var_os("NO_ALLOC_DIGEST") else { return };
        use std::io::Write as _;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .expect("the digest file opens");
        writeln!(f, "{name} {:016x}", self.0).expect("the digest is written");
    }
}

/// The host: where the playhead is, and what is made before the count.
struct Host {
    pos: i64,
    out: Vec<f32>,
    digest: Digest,
    /// One block's live events each, round and round.
    events: Vec<Vec<(u32, LiveEvent)>>,
    next: usize,
}

impl Host {
    fn new(pos: i64) -> Host {
        let on = |at, note, velocity| (at, LiveEvent::NoteOn { note, velocity });
        Host {
            pos,
            out: vec![0.0; BLOCK * 2],
            digest: Digest::START,
            events: vec![
                vec![],
                vec![on(10, 72, 100), (200, LiveEvent::Cc { cc: 1, value: 80 })],
                vec![],
                vec![(30, LiveEvent::NoteOff { note: 72 }), on(100, 76, 90)],
                vec![on(5, 74, 60), (120, LiveEvent::NoteOff { note: 76 })],
                vec![(200, LiveEvent::NoteOff { note: 74 })],
            ],
            next: 0,
        }
    }

    /// The playhead jumps to `pos`.
    fn seek(&mut self, pos: i64) {
        self.pos = pos;
    }

    /// `blocks` blocks through `player`.
    fn play(&mut self, player: &mut DocumentPlayer, published: Published<'_>, mode: Mode, blocks: usize) -> Tally {
        let mut tally = Tally::default();
        for _ in 0..blocks {
            let t = BlockTransport {
                playing: mode.playing,
                pos_frame: self.pos,
                tempo_bpm: Some(120.0),
            };
            let events: &[(u32, LiveEvent)] = if mode.events {
                &self.events[self.next % self.events.len()]
            } else {
                &[]
            };
            self.next += 1;
            // The instance's live version, set each block as a plug-in
            // does when its setting changes (allocating nothing).
            player.set_live_version(
                !self.next.is_multiple_of(7),
                sampler_dsp::LiveOverride {
                    transition_ms: Some(60),
                    legato_interval_max: Some(3),
                },
            );
            tally.add(if mode.unclaimed {
                player.process_unclaimed(published.now(), &t, events, &[], &mut self.out)
            } else {
                player.process(published.now(), &t, mode.input, events, &mut self.out)
            });
            self.digest.add(&self.out);
            // A stopped transport's playhead stands still.
            if mode.playing {
                self.pos += BLOCK as i64;
            }
            if mode.pace {
                std::thread::sleep(Duration::from_micros(100));
            }
        }
        tally
    }

    /// Blocks until one is played that isn't silent for the seek's
    /// rebuilding: the first, when nothing is deferred. Gives up after
    /// `limit` blocks, which the caller finds out from the tally's `last`.
    fn until_it_comes_in(&mut self, player: &mut DocumentPlayer, published: Published<'_>, mode: Mode, limit: usize) -> Tally {
        let mut tally = Tally::default();
        while tally.blocks() < limit {
            tally = tally.then(self.play(player, published, Mode { pace: true, ..mode }, 1));
            if tally.last != Some(Played::Reconstructing) {
                break;
            }
        }
        tally
    }
}

fn player(fx: &Fixture, live: bool, worker: Option<SeekPolicy>) -> DocumentPlayer {
    let player = DocumentPlayer::new(ID, fx.bank(), live.then(|| fx.bank()), BLOCK);
    match worker {
        Some(policy) => player.with_worker(fx.bank(), policy).expect("the worker starts"),
        None => player,
    }
}

/// Where the seeks go: inside the first note, mid-sustain, inside the
/// 333 ms legato transition into the second, the release tail after the
/// last note, and back to the top.
const SEEKS: [i64; 6] = [3_000, 20_000, 40_000, 146_000, 100, 96_000];

// ── the tests ───────────────────────────────────────────────────────────

/// What the player does itself, with nothing for the voice engine to do (a
/// schedule with no notes, no live events): published schedules adopted and
/// changed, the transport started, sought, stopped and started again, the
/// live bank's tails summed in, the worker's exchange looked at. None of it
/// allocates or frees.
#[test]
fn the_players_own_plumbing_allocates_nothing_with_nothing_to_play() {
    let fx = Fixture::new("no-alloc-plumbing");
    let (one, other) = (fx.schedule(&TrackDocument::default()), fx.schedule(&TrackDocument::default()));
    let mut player = player(&fx, true, Some(WORKER));
    let mut host = Host::new(0);
    let tally = guarded("the player's own plumbing", || {
        let mut tally = Tally::default();
        for round in 0..20 {
            let schedule = if round % 2 == 0 { &one } else { &other };
            host.seek(round * 7_000);
            tally = tally.then(host.play(&mut player, Published::One(schedule), TRACK, 60));
            tally = tally.then(host.play(&mut player, Published::One(schedule), Mode { playing: false, ..TRACK }, 10));
            tally = tally.then(host.play(&mut player, Published::Nothing, TRACK, 10));
        }
        tally
    });
    assert_eq!(tally.blocks(), 20 * 80, "{tally:?}");
}

/// Legato transitions and short notes are fired ahead of their ticks
/// (`LegatoPrefire`), each on its frame inside a block: the document from
/// the top, four times round, blocks of the song and beyond it.
#[test]
fn a_schedule_with_legato_prefires_allocates_nothing() {
    let fx = Fixture::new("no-alloc-prefires");
    let schedule = fx.schedule(&song());
    let mut player = player(&fx, false, None);
    let mut host = Host::new(0);
    let played = guarded("document playback with legato prefires", || {
        (0..4).fold(Tally::default(), |tally, _| {
            host.seek(0);
            tally.then(host.play(&mut player, Published::One(&schedule), TRACK, 800))
        })
    });
    assert_eq!(played.document, 3_200, "the document played every block: {played:?}");
    host.digest.record("a_schedule_with_legato_prefires_allocates_nothing");
}

/// Live notes on the live bank beside the document, the track's own notes
/// dropped, the two told apart by what the document plays (a host that
/// marks nothing), and a stopped transport playing them on the document's
/// bank.
#[test]
fn live_input_beside_the_document_allocates_nothing() {
    let fx = Fixture::new("no-alloc-live");
    let schedule = fx.schedule(&song());
    let mut player = player(&fx, true, None);
    let mut host = Host::new(0);
    let published = Published::One(&schedule);
    let (beside, dropped, unmarked, stopped) = guarded("live input beside the document", || {
        let beside = host.play(&mut player, published, LIVE, 800);
        host.seek(0);
        let dropped = host.play(
            &mut player,
            published,
            Mode {
                input: Input::Track,
                events: true,
                ..TRACK
            },
            200,
        );
        let unmarked = host.play(
            &mut player,
            published,
            Mode {
                input: Input::Track,
                unclaimed: true,
                ..LIVE
            },
            300,
        );
        let stopped = host.play(&mut player, published, Mode { playing: false, ..LIVE }, 300);
        (beside, dropped, unmarked, stopped)
    });
    let (beside, dropped, unmarked, stopped) = (beside, dropped, unmarked, stopped);
    assert_eq!(
        (beside.document, dropped.document, unmarked.document),
        (800, 200, 300),
        "the document played under it: {beside:?} {dropped:?} {unmarked:?}"
    );
    assert_eq!(stopped.live, 300, "a stopped transport plays the events live: {stopped:?}");
    host.digest.record("live_input_beside_the_document_allocates_nothing");
}

/// A new schedule is adopted at a block boundary: at once when the replay is
/// short (or there is no worker), built on the worker for a frame ahead
/// while the old one plays on when it is long.
#[test]
fn a_new_schedule_swapped_in_at_a_block_boundary_allocates_nothing() {
    let fx = Fixture::new("no-alloc-edit");
    let before = fx.schedule(&song());
    let mut edited = song();
    edited.notes[2].pitch = 67;
    edited.notes[2].vel = 40;
    let after = fx.schedule(&edited);

    // Inline: no worker, the new schedule is walked from the playhead in the next block.
    let mut inline = player(&fx, true, None);
    let mut host = Host::new(0);
    let swaps = guarded("a new schedule swapped in inline", || {
        let mut tally = host.play(&mut inline, Published::One(&before), LIVE, 300);
        for schedule in [&after, &before, &after] {
            tally = tally.then(host.play(&mut inline, Published::One(schedule), LIVE, 300));
        }
        tally
    });
    assert_eq!(swaps.document, 1_200, "{swaps:?}");
    host.digest
        .record("a_new_schedule_swapped_in_at_a_block_boundary_allocates_nothing (inline)");

    // On the worker: the old schedule plays on until the new one is built a lead ahead.
    let mut worker = player(&fx, true, Some(MIXED));
    let mut host = Host::new(0);
    let swapped = guarded("a new schedule built on the worker", || {
        let head = host.play(&mut worker, Published::One(&before), TRACK, 200);
        let mut tally = head;
        // Until the worker's bank has taken over (the schedule playing is the new one).
        while !worker.scheduler().schedule().is_some_and(|playing| Arc::ptr_eq(playing, &after)) && tally.blocks() < 5_000 {
            tally = tally.then(host.play(&mut worker, Published::One(&after), Mode { pace: true, ..LIVE }, 1));
        }
        tally.then(host.play(&mut worker, Published::One(&after), LIVE, 100))
    });
    assert!(
        worker.scheduler().schedule().is_some_and(|playing| Arc::ptr_eq(playing, &after)),
        "the edit came in on the worker: {swapped:?}"
    );
    host.digest
        .record("a_new_schedule_swapped_in_at_a_block_boundary_allocates_nothing (worker)");
}

/// A seek whose replay is run inline, at the seek block, from where the
/// activity span begins: everywhere from the first note to the release tail.
#[test]
fn an_inline_seek_allocates_nothing() {
    let fx = Fixture::new("no-alloc-inline");
    let schedule = fx.schedule(&song());
    let mut player = player(&fx, true, None);
    let mut host = Host::new(0);
    let played = guarded("an inline seek", || {
        let mut tally = host.play(&mut player, Published::One(&schedule), LIVE, 50);
        for at in SEEKS {
            host.seek(at);
            tally = tally.then(host.play(&mut player, Published::One(&schedule), LIVE, 60));
            // Stopped, and started again where it stopped: the document is left and entered.
            tally = tally.then(host.play(&mut player, Published::One(&schedule), Mode { playing: false, ..LIVE }, 5));
        }
        tally
    });
    assert_eq!(played.reconstructing, 0, "nothing is deferred without a worker: {played:?}");
    assert!(player.scheduler().reconstructed_voices() > 0, "the seeks replayed voices inline");
    host.digest.record("an_inline_seek_allocates_nothing");
}

/// A seek handed to the worker: silent while the shadow bank is rebuilt for
/// a frame ahead, then swapped in, caught up and faded in.
#[test]
fn a_seek_deferred_to_the_worker_allocates_nothing() {
    let fx = Fixture::new("no-alloc-deferred");
    let schedule = fx.schedule(&song());
    let mut player = player(&fx, true, Some(WORKER));
    let mut host = Host::new(0);
    let published = Published::One(&schedule);
    let (deferred, came_in) = guarded("a seek deferred to the worker", || {
        let (mut deferred, mut came_in) = (0, 0);
        for at in SEEKS {
            host.seek(at);
            let tally = host.until_it_comes_in(&mut player, published, LIVE, 5_000);
            deferred += usize::from(tally.reconstructing > 0);
            came_in += usize::from(tally.last == Some(Played::Document));
            // On past the fade-in (240 frames: a block) and the catch-up.
            host.play(&mut player, published, Mode { pace: true, ..LIVE }, 80);
        }
        (deferred, came_in)
    });
    assert!(deferred >= 3, "{deferred} of {} seeks were deferred", SEEKS.len());
    assert_eq!(came_in, deferred, "every deferred seek came in");
    host.digest.record("a_seek_deferred_to_the_worker_allocates_nothing");
}

/// All of it at once, round and round, while another thread publishes the
/// song and its edit, one then the other, as an editor saving would.
#[test]
fn the_document_player_allocates_nothing_through_prefires_live_input_edits_and_both_kinds_of_seek() {
    let fx = Fixture::new("no-alloc-all");
    let mut edited = song();
    edited.notes[2].pitch = 67;
    edited.notes[2].vel = 40;
    // The control side keeps both alive for good: the audio thread only ever
    // adds and drops a reference, never the schedule itself.
    let schedules = [fx.schedule(&song()), fx.schedule(&edited)];
    let flipped = AtomicUsize::new(0);
    let flips = AtomicUsize::new(0);
    let done = AtomicBool::new(false);
    let mut player = player(&fx, true, Some(MIXED));
    // A loop round the long replays: its start is asked of the worker
    // while the playhead is inside it.
    player.set_loop(Some((20_000, 60_000)));
    let mut host = Host::new(0);
    let published = Published::Flipping(&schedules, &flipped);
    let tally = std::thread::scope(|scope| {
        scope.spawn(|| {
            while !done.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(15));
                flipped.fetch_xor(1, Ordering::Relaxed);
                flips.fetch_add(1, Ordering::Relaxed);
            }
        });
        // Says the control side is to stop, even when the test panics.
        struct Over<'a>(&'a AtomicBool);
        impl Drop for Over<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Relaxed);
            }
        }
        let _over = Over(&done);
        guarded("document playback, live input, edits and seeks together", || {
            let mut tally = Tally::default();
            for _ in 0..3 {
                host.seek(0);
                tally = tally.then(host.play(&mut player, published, LIVE, 700));
                // Inline: a short replay, at the seek block.
                host.seek(3_000);
                tally = tally.then(host.play(&mut player, published, Mode { pace: true, ..LIVE }, 100));
                // Deferred: a long replay, on the worker.
                for at in [20_000, 40_000] {
                    host.seek(at);
                    tally = tally.then(host.until_it_comes_in(&mut player, published, LIVE, 5_000));
                    tally = tally.then(host.play(&mut player, published, Mode { pace: true, ..LIVE }, 100));
                }
                tally = tally.then(host.play(
                    &mut player,
                    published,
                    Mode {
                        playing: false,
                        pace: true,
                        ..LIVE
                    },
                    20,
                ));
                // Cued: stopped where the replay is long while it's built,
                // then played from there.
                host.seek(30_000);
                tally = tally.then(host.play(
                    &mut player,
                    published,
                    Mode {
                        playing: false,
                        pace: true,
                        ..LIVE
                    },
                    60,
                ));
                tally = tally.then(host.play(&mut player, published, Mode { pace: true, ..LIVE }, 100));
            }
            tally
        })
    });
    assert!(
        tally.document > 0 && tally.live > 0 && tally.reconstructing > 0,
        "every kind of block: {tally:?}"
    );
    assert!(
        flips.load(Ordering::Relaxed) >= 3,
        "{} schedules published meanwhile",
        flips.load(Ordering::Relaxed)
    );
    host.digest
        .record("the_document_player_allocates_nothing_through_prefires_live_input_edits_and_both_kinds_of_seek");
}

/// The bank as `sampler-engine`'s processor plays it, on a library with
/// legato, keyswitches and CC dynamics (the fixture is CSS-shaped): MIDI
/// messages of every kind dispatched at their frames between renders, notes
/// that overlap (reactive legato), a chord, the sustain pedal, the
/// keyswitch (CC 58), CC 1 and 2, pitch bend and all notes off, and the
/// voices that ended handed out to be freed elsewhere.
#[test]
fn the_live_bank_allocates_nothing_through_cc_pedal_keyswitches_bend_and_legato() {
    use sampler_dsp::engine::voice::Voice;
    const KEPT: usize = 224;
    let fx = Fixture::new("no-alloc-bank");
    let mut bank = fx.bank();
    bank.keep_finished_voices(KEPT);
    // What the control side would free: room for every voice that ends.
    let mut ended: Vec<Voice> = Vec::with_capacity(4_096);
    // Block `n % 40`'s messages: (frame, status, data 1, data 2).
    let script: [&[(usize, u8, u8, u8)]; 40] = {
        let mut script: [&[(usize, u8, u8, u8)]; 40] = [&[]; 40];
        script[0] = &[(0, 0xB0, 58, 0)]; // the keyswitch: low-latency legato
        script[1] = &[(10, 0x90, 60, 90)];
        script[3] = &[(20, 0x90, 62, 80), (120, 0xB0, 1, 100)]; // overlapping: legato
        script[5] = &[(5, 0xB0, 2, 70), (60, 0xB0, 11, 90)];
        script[6] = &[(0, 0xE0, 0, 96)]; // pitch bend
        script[8] = &[(30, 0x80, 60, 0)];
        script[10] = &[(0, 0xB0, 64, 127)]; // pedal down
        script[12] = &[(40, 0x80, 62, 0), (50, 0x90, 64, 100)];
        script[14] = &[(0, 0xB0, 64, 0)]; // pedal up
        script[16] = &[(0, 0xB0, 58, 22), (100, 0x90, 66, 100)]; // the staccato keyswitch
        script[17] = &[(10, 0x80, 66, 0), (30, 0x90, 67, 110), (50, 0x90, 69, 40)];
        script[20] = &[(0, 0x90, 55, 70), (5, 0x90, 59, 70), (10, 0x90, 62, 70)]; // a chord
        script[23] = &[(0, 0xB0, 1, 20), (100, 0xB0, 1, 127)];
        script[26] = &[(0, 0xB0, 123, 0)]; // all notes off
        script[28] = &[(0, 0xB0, 58, 0), (10, 0x90, 48, 120), (200, 0x80, 48, 0)];
        script[31] = &[(0, 0xB0, 1, 0), (0, 0xB0, 2, 127), (30, 0x90, 50, 30)];
        script[35] = &[(0, 0xE0, 0, 32), (20, 0x80, 50, 0)];
        script
    };
    let mut out = [0.0_f32; 2 * BLOCK];
    let mut digest = Digest::START;
    let rendered = guarded("the live bank through every kind of message", || {
        let mut loud = 0.0_f32;
        for n in 0..2_000_usize {
            let mut at = 0;
            for &(frame, status, data1, data2) in script[n % 40] {
                if frame > at {
                    out[at * 2..frame * 2].fill(0.0);
                    bank.render(&mut out[at * 2..frame * 2]);
                    at = frame;
                }
                bank.midi_message_for(ID, [status, data1, data2], None);
            }
            out[at * 2..].fill(0.0);
            bank.render(&mut out[at * 2..]);
            loud = out.iter().fold(loud, |loud, sample| loud.max(sample.abs()));
            digest.add(&out);
            bank.take_finished_voices(|voice| ended.push(voice));
        }
        loud
    });
    assert!(rendered > 0.0, "it played");
    digest.record("the_live_bank_allocates_nothing_through_cc_pedal_keyswitches_bend_and_legato");
}
