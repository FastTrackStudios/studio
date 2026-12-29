//! Old Studio's render-ahead unit tests (`ahead.rs` at `6985ad98f`: the
//! course, the place, the aim, the chunk size and the player), ported.

use super::*;
use std::sync::atomic::AtomicU64;

architect::rt::count_allocations!();

fn course(at: f64, block: usize) -> Course {
    Course { at, block, into_block: 0 }
}

/// With no loop a chunk is as long as asked, and the course runs on.
#[test]
fn without_a_loop_the_course_runs_straight() {
    let (frames, next) = course(1000.0, 128).next(1024, None);
    assert_eq!(frames, 1024);
    assert_eq!(next.at, 2024.0);
    assert_eq!(next.into_block, 0);
    let (frames, next) = course(0.0, 128).next(100, None);
    assert_eq!((frames, next.into_block), (100, 100));
}

/// Old: the block that reached the loop's end played to its own end, past
/// the loop (old Studio's transport wrapped there). The new transport wraps
/// on the loop's end exactly, mid-block, so the course does too: from 1000,
/// a loop of 1000 to 2000 asked for 4096 takes the 1000 to its end and goes
/// on from its start, 1000 frames on in the device's blocks.
#[test]
fn a_loop_wraps_at_the_end_of_the_block_that_reaches_it() {
    let wrap = Some(Wrap {
        start: 1000.0,
        end: 2000.0,
    });
    let (frames, next) = course(1000.0, 128).next(4096, wrap);
    assert_eq!(frames, 1000);
    assert_eq!(next.at, 1000.0, "on the loop's end exactly, back to its start");
    assert_eq!(next.into_block, 1000 % 128);
    // A chunk that stops short of that block is not wrapped.
    let (frames, next) = course(1000.0, 128).next(512, wrap);
    assert_eq!((frames, next.at), (512, 1512.0));
}

/// Old: a course already past the loop's end wrapped at its very next
/// block end. The new transport never comes back from past the loop's end
/// (it plays on), so neither does the course.
#[test]
fn past_the_loop_the_next_block_end_wraps() {
    let wrap = Some(Wrap { start: 0.0, end: 500.0 });
    let start = Course {
        at: 600.0,
        block: 128,
        into_block: 28,
    };
    let (frames, next) = start.next(1024, wrap);
    assert_eq!(frames, 1024);
    assert_eq!(next.at, 1624.0, "past the end: on, as the transport plays");
}

/// Taken back to a frame it rendered, the render ahead is where the course
/// was then, across a loop's wrap too.
#[test]
fn a_place_rewinds_to_any_frame_still_ahead() {
    let wrap = Some(Wrap { start: 0.0, end: 1000.0 });
    let mut place = Place::new(course(512.0, 128));
    for _ in 0..4 {
        let (frames, next) = place.course.next(256, wrap);
        place.advance(frames, next);
    }
    // From 512: 256, then 232 to the loop's end (wrapped to 0), 256, 256.
    assert_eq!(place.produced, 1000);
    let ahead = place.course;
    place.rewind(600, wrap);
    assert_eq!(place.produced, 600);
    assert_eq!(place.course.at, 112.0, "the chunk from 0 (produced 488), 112 on");
    assert_eq!(place.course.skip(400, wrap), ahead, "and on to where it was");
}

/// The aim goes deep the moment the fill dips, and back down a step at a
/// time after windows of keeping well ahead, never under its floor.
#[test]
fn the_aim_follows_the_machine() {
    let mut aim = Aim::new(2_000, 9_600);
    assert_eq!(aim.target, 9_600, "deep to start");
    for _ in 0..CALM_WINDOWS {
        aim.saw(9_000);
        aim.settle(0.2);
    }
    assert_eq!(aim.target, 7_200, "a step down, calm");
    aim.saw(7_000);
    aim.settle(0.8);
    aim.saw(7_000);
    aim.settle(0.8);
    assert_eq!(aim.target, 7_200, "busy: not lower");
    aim.saw(1_000);
    aim.settle(0.2);
    assert_eq!(aim.target, 9_600, "a dip: deep at once");
    for _ in 0..CALM_WINDOWS * 20 {
        aim.saw(aim.target);
        aim.settle(0.1);
    }
    assert_eq!(aim.target, 2_000, "no lower than the floor");
    aim.settle(0.1);
    assert_eq!(aim.target, 2_000, "a window unseen changes nothing");
}

#[test]
fn chunks_start_small_and_grow() {
    assert_eq!(chunk_size(0, 128, 1024, 9600), 128);
    assert_eq!(chunk_size(300, 128, 1024, 9600), 512);
    assert_eq!(chunk_size(5000, 128, 1024, 9600), 1024);
    assert_eq!(chunk_size(9500, 128, 1024, 9600), 128);
}

#[test]
fn a_late_worker_can_get_out_of_the_one_block_trap() {
    let prefs = Prefs::at(48_000);
    for block in [32, 64] {
        let mut place = Place::new(course(0., block));
        let mut played = 0;
        for round in 0..2 {
            let missed = place.produced < played;
            place.catch_up(played, None);
            let frames = prefs.next_chunk(0, block, 9600, missed);
            assert_eq!(frames, if round == 0 { block } else { 1024 });
            let (_, next) = place.course.next(frames, None);
            place.advance(frames, next);
            // Two blocks of fixed work plus 25% per sample.
            played += (2 * block + frames / 4) as u64;
        }
        assert!(place.produced > played);
        assert_eq!(prefs.next_chunk(0, block, 3 * block, true), 3 * block);
    }
}

fn player(fade_len: usize) -> (Player, Rings, Arc<Control>, Arc<Counters>) {
    let (control, counters) = (Arc::new(Control::default()), Arc::new(Counters::default()));
    let (p, rings) = Player::new(control.clone(), counters.clone(), 128, fade_len);
    (p, rings, control, counters)
}

/// A chunk of the live set 5, every sample `value`.
fn chunk(generation: u64, edition: u64, first: u64, frames: usize, value: f32) -> Box<Chunk> {
    let mut feed = Feed::default();
    feed.reset(frames, 5, 0);
    feed.master.fill(value);
    Box::new(Chunk {
        generation,
        edition,
        first,
        start: first as f64,
        frames,
        feed,
    })
}

/// The left channel of `blocks` blocks of 128 played from block
/// `from_block`.
fn heard(p: &mut Player, from_block: usize, blocks: usize) -> Vec<f32> {
    (from_block..from_block + blocks)
        .flat_map(|b| {
            p.window((b * 128) as f64, 128, None);
            p.heard().master.iter().step_by(2).copied().collect::<Vec<_>>()
        })
        .collect()
}

fn count(of: &AtomicU64) -> u64 {
    of.load(Ordering::Relaxed)
}

/// The block plays the frames rendered for where it is, across chunks; the
/// first block of a run, with nothing ready, is silent and counted
/// against the render ahead.
#[test]
fn a_block_plays_the_chunks_for_where_it_is() {
    let (mut p, mut rings, _, counters) = player(4);
    assert_eq!(p.window(0.0, 4, None), Heard::Took(None), "nothing ready yet");
    assert_eq!(count(&counters.underruns), 1);
    assert_eq!(p.heard().master, vec![0.0; 8]);
    let generation = p.generation();
    let _ = rings.filled.push(chunk(generation, 0, 4, 6, 1.0));
    let _ = rings.filled.push(chunk(generation, 0, 10, 6, 2.0));
    assert_eq!(p.window(4.0, 4, None), Heard::Took(Some(5)));
    assert_eq!(p.heard().master, vec![1.0; 8]);
    assert_eq!(p.window(8.0, 4, None), Heard::Took(Some(5)));
    assert_eq!(p.heard().master, vec![1.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 2.0]);
    assert_eq!(p.pending.len(), 1, "the first chunk is passed and given back");
    assert_eq!(rings.spent.slots(), 1, "given back to the render ahead");
}

/// A chunk of an older run is passed over; one for another place on the
/// timeline from the block's start says so, taking nothing; from within the
/// block, it starts a new run from that frame.
#[test]
fn a_chunk_for_elsewhere_starts_a_new_run() {
    let (mut p, mut rings, _, _) = player(4);
    let _ = p.window(0.0, 4, None);
    let generation = p.generation();
    let _ = rings.filled.push(chunk(generation.wrapping_sub(1), 0, 4, 4, 9.0));
    let mut far = chunk(generation, 0, 4, 4, 7.0);
    far.start = 50_000.0;
    let _ = rings.filled.push(far);
    assert_eq!(p.window(4.0, 4, None), Heard::Elsewhere);
    assert_eq!(p.generation(), generation, "the caller starts it");

    let (mut p, mut rings, _, _) = player(4);
    let _ = p.window(0.0, 4, None);
    let generation = p.generation();
    let _ = rings.filled.push(chunk(generation, 0, 4, 2, 1.0));
    let mut far = chunk(generation, 0, 6, 2, 7.0);
    far.start = 50_000.0;
    let _ = rings.filled.push(far);
    assert_eq!(p.window(4.0, 4, None), Heard::Took(Some(5)));
    assert_eq!(p.heard().master, vec![1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0]);
    assert_ne!(p.generation(), generation, "a new run from frame 6");
    let prime = p.prime.expect("its start waits to be handed over");
    assert_eq!((prime.course.at, prime.produced, p.at), (8.0, 2, 2));
}

/// After an edit the new edition takes over at its cut, faded in over the
/// old one; what came before the cut is the old one's.
#[test]
fn an_edition_takes_over_at_its_cut_with_a_fade() {
    let (mut p, mut rings, control, counters) = player(4);
    p.restart(0.0, 128, 0);
    let g = p.generation();
    let _ = rings.filled.push(chunk(g, 0, 0, 1024, 1.0));
    control.cut(1, 512);
    let _ = rings.filled.push(chunk(g, 1, 512, 512, 3.0));
    let left = heard(&mut p, 0, 8);
    assert!(left[..512].iter().all(|s| *s == 1.0), "before the cut");
    let fade: Vec<f32> = left[512..517].iter().map(|s| (s * 10.0).round() / 10.0).collect();
    assert_eq!(fade, vec![1.4, 1.8, 2.2, 2.6, 3.0], "linear over the fade");
    assert!(left[517..].iter().all(|s| *s == 3.0), "the new edition");
    assert_eq!(count(&counters.stale_frames), 0);
}

/// An edit whose new frames are not here yet: the old ones play on
/// meanwhile (the edit late, not a gap), and the new take over where they
/// arrive.
#[test]
fn a_late_edition_plays_the_old_one_meanwhile() {
    let (mut p, mut rings, control, counters) = player(4);
    p.restart(0.0, 128, 0);
    let g = p.generation();
    let _ = rings.filled.push(chunk(g, 0, 0, 1024, 1.0));
    control.cut(1, 256);
    let early = heard(&mut p, 0, 3);
    assert!(early.iter().all(|s| *s == 1.0), "no gap: {early:?}");
    assert_eq!(count(&counters.stale_frames), 128);
    let _ = rings.filled.push(chunk(g, 1, 256, 512, 3.0));
    let later = heard(&mut p, 3, 2);
    assert!((later[0] - 1.4).abs() < 1e-6, "faded in where the new arrived");
    assert!(later[4..].iter().all(|s| *s == 3.0));
    assert_eq!(count(&counters.underruns), 0);
}

/// Stale chunks a newer edition covers are given back, and so is
/// everything behind the playhead.
#[test]
fn replaced_and_passed_chunks_are_given_back() {
    let (mut p, mut rings, control, _) = player(4);
    p.restart(0.0, 128, 0);
    let g = p.generation();
    let _ = rings.filled.push(chunk(g, 0, 0, 256, 1.0));
    let _ = rings.filled.push(chunk(g, 0, 256, 256, 1.0));
    let _ = rings.filled.push(chunk(g, 0, 512, 256, 1.0));
    control.cut(1, 256);
    let _ = rings.filled.push(chunk(g, 1, 256, 512, 3.0));
    let _ = heard(&mut p, 0, 3);
    assert!(p.pending.iter().all(|c| c.first != 512), "the replaced chunk is gone");
    let _ = heard(&mut p, 3, 3);
    assert!(p.pending.is_empty(), "all passed");
}

/// The player's blocks allocate nothing once it's made: chunks handed over,
/// played, faded and given back.
#[test]
fn a_block_allocates_nothing() {
    let (mut p, mut rings, control, _) = player(4);
    p.restart(0.0, 128, 0);
    let g = p.generation();
    let _ = rings.filled.push(chunk(g, 0, 0, 1024, 1.0));
    control.cut(1, 512);
    let _ = rings.filled.push(chunk(g, 1, 512, 512, 3.0));
    architect::rt::assert_no_alloc(|| {
        for b in 0..8 {
            p.window((b * 128) as f64, 128, None);
        }
    });
}

/// With lanes and meters too, the player's blocks allocate nothing once its
/// window has room for them: a lane met for the first time, faded from one
/// edition to the next, and padded.
#[test]
fn a_block_with_lanes_allocates_nothing() {
    let (control, counters) = (Arc::new(Control::default()), Arc::new(Counters::default()));
    let (mut p, mut rings) = Player::sized(control.clone(), counters, 128, 4, 4, 4);
    p.restart(0.0, 128, 0);
    let g = p.generation();
    let with_lanes = |edition, first, frames: usize, value: f32| {
        let mut c = chunk(g, edition, first, frames, value);
        c.feed.reset(frames, 5, 4);
        c.feed.master.fill(value);
        c.feed.give_lane(2, &vec![value; frames * 2], false);
        c.feed.give_lane(3, &vec![value; frames * 2], true);
        c.feed.meter(1, &vec![value; frames * 2]);
        c
    };
    let _ = rings.filled.push(with_lanes(0, 0, 1024, 1.0));
    control.cut(1, 512);
    let _ = rings.filled.push(with_lanes(1, 512, 256, 3.0));
    architect::rt::assert_no_alloc(|| {
        for b in 0..8 {
            p.window((b * 128) as f64, 128, None);
        }
    });
    assert_eq!(
        p.heard().lane(2, false).map(<[f32]>::len),
        Some(256),
        "the bus lane, the block long"
    );
}

/// The tracks ahead, made up: every sample its timeline position plus an
/// offset an edit moves (the offset is its print).
struct Ramp(Arc<AtomicU64>);

impl Ahead for Ramp {
    fn render(&mut self, at: f64, frames: usize, feed: &mut Feed) {
        let offset = self.0.load(Ordering::Relaxed) as f32;
        feed.reset(frames, 1, 0);
        for (k, frame) in feed.master.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            frame.fill(at as f32 + k as f32 + offset);
        }
    }
    fn print(&mut self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
    fn wrap(&self) -> Option<Wrap> {
        None
    }
}

/// Until `ready` (bounded: an answer, not a sleep).
fn wait_until(mut ready: impl FnMut() -> bool) {
    let began = std::time::Instant::now();
    while !ready() {
        assert!(
            began.elapsed() < std::time::Duration::from_secs(10),
            "the render ahead never caught up"
        );
        std::thread::yield_now();
    }
}

/// A player and a render ahead of `Ramp`, its first block played.
fn played_ahead(offset: &Arc<AtomicU64>) -> (Player, AheadThread, Arc<Counters>) {
    let (control, counters) = (Arc::new(Control::default()), Arc::new(Counters::default()));
    let (mut p, rings) = Player::new(control.clone(), counters.clone(), 128, 16);
    let thread = AheadThread::start(
        Box::new(Ramp(offset.clone())),
        rings,
        control,
        counters.clone(),
        Prefs::at(48_000),
        48_000,
        Box::new(|| {}),
    );
    // The device renders the opening block whole before handing over.
    p.begin_run(0.0, 128, 0);
    p.skip_whole(128, None);
    p.hand_over();
    (p, thread, counters)
}

/// What an offline block's wait on the render ahead counts: its thread's
/// rounds, there and going on while it runs, gone once it stops.
#[test]
fn the_render_aheads_rounds_are_there_while_its_thread_runs() {
    let (control, counters) = (Arc::new(Control::default()), Arc::new(Counters::default()));
    let (p, rings) = Player::new(control.clone(), counters.clone(), 128, 16);
    assert_eq!(p.ahead_rounds(), None, "no thread yet");
    let ramp = Box::new(Ramp(Arc::new(AtomicU64::new(0))));
    let thread = AheadThread::start(ramp, rings, control, counters, Prefs::at(48_000), 48_000, Box::new(|| {}));
    let first = p.ahead_rounds().expect("running from its start");
    wait_until(|| p.ahead_rounds().is_some_and(|now| now > first));
    drop(thread);
    assert_eq!(p.ahead_rounds(), None, "stopped");
}

/// Tracks ahead whose render panics.
struct Broken;

impl Ahead for Broken {
    fn render(&mut self, _at: f64, _frames: usize, _feed: &mut Feed) {
        panic!("a render ahead that breaks (on purpose)");
    }
    fn print(&mut self) -> u64 {
        0
    }
    fn wrap(&self) -> Option<Wrap> {
        None
    }
}

/// A render ahead that panics is gone at once: a wait on it ends, rather
/// than lasting forever.
#[test]
fn a_render_ahead_that_panics_has_no_rounds() {
    let (control, counters) = (Arc::new(Control::default()), Arc::new(Counters::default()));
    let (mut p, rings) = Player::new(control.clone(), counters.clone(), 128, 16);
    let _thread = AheadThread::start(
        Box::new(Broken),
        rings,
        control,
        counters,
        Prefs::at(48_000),
        48_000,
        Box::new(|| {}),
    );
    assert_eq!(p.window(0.0, 128, None), Heard::Took(None), "a run's first block: it renders");
    wait_until(|| p.ahead_rounds().is_none());
}

/// [`Ramp`] whose steps the block may have: `begin` asks `may`, and where
/// each chunk was rendered from is kept.
struct Asked<F> {
    ramp: Ramp,
    may: F,
    from: Arc<std::sync::Mutex<Vec<f64>>>,
}

impl<F: FnMut() -> bool + Send> Ahead for Asked<F> {
    fn begin(&mut self) -> bool {
        (self.may)()
    }
    fn render(&mut self, at: f64, frames: usize, feed: &mut Feed) {
        self.from.lock().unwrap().push(at);
        self.ramp.render(at, frames, feed);
    }
    fn print(&mut self) -> u64 {
        self.ramp.print()
    }
    fn wrap(&self) -> Option<Wrap> {
        None
    }
}

/// A player and a render ahead of [`Asked`]; where it rendered from.
fn asking(may: impl FnMut() -> bool + Send + 'static) -> (Player, AheadThread, Arc<Counters>, Arc<std::sync::Mutex<Vec<f64>>>) {
    let (control, counters) = (Arc::new(Control::default()), Arc::new(Counters::default()));
    let (p, rings) = Player::new(control.clone(), counters.clone(), 128, 16);
    let from = Arc::default();
    let ahead = Asked {
        ramp: Ramp(Arc::new(AtomicU64::new(0))),
        may,
        from: Arc::clone(&from),
    };
    let thread = AheadThread::start(
        Box::new(ahead),
        rings,
        control,
        counters.clone(),
        Prefs::at(48_000),
        48_000,
        Box::new(|| {}),
    );
    (p, thread, counters, from)
}

/// The block has the steps (it took them back between the render ahead's
/// look and its render): nothing is rendered and no empty chunk handed
/// over, for as long as it has them. Handed back, the run goes on from
/// where it was.
#[test]
fn a_chunk_it_may_not_render_is_not_handed_over() {
    let free = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let may = Arc::clone(&free);
    let (mut p, _thread, counters, _) = asking(move || may.load(Ordering::SeqCst));
    p.restart(0.0, 128, 0);
    let from = p.ahead_rounds().expect("running");
    wait_until(|| p.ahead_rounds().is_some_and(|now| now > from + 20));
    assert!(!p.covers(128), "nothing to play");
    assert_eq!(count(&counters.frames), 0, "nothing rendered");
    free.store(true, Ordering::SeqCst);
    wait_until(|| p.ready(128));
    assert_eq!(p.window(0.0, 128, None), Heard::Took(Some(1)));
    assert_eq!(p.heard().master[..4], [0.0, 0.0, 1.0, 1.0], "the song from its first frame");
}

/// A new run started while the render ahead was on its way to render the
/// one before (the block took the steps back and handed them over again):
/// it renders none of the old place with them.
#[test]
fn a_run_started_as_it_takes_hold_is_the_run_it_renders() {
    let (asks, asked) = std::sync::mpsc::channel();
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let (mut p, _thread, _, from) = asking(move || {
        // The first time only: once the test is done waiting, at once.
        if asks.send(()).is_ok() {
            let _ = wait.recv();
        }
        true
    });
    p.restart(0.0, 128, 0);
    asked.recv().expect("it's about to render the run from 0");
    p.pause();
    p.restart(9_600.0, 128, 0);
    drop(asked);
    drop(go);
    wait_until(|| p.ready(128));
    assert_eq!(from.lock().unwrap().first(), Some(&9_600.0), "nothing rendered from 0");
    assert_eq!(p.window(9_600.0, 128, None), Heard::Took(Some(1)));
}

/// On its own thread the render ahead keeps ahead of the playhead, and
/// every block hears exactly the frames for where it is: no gap, one run.
#[test]
fn the_thread_renders_ahead_and_every_block_hears_its_own_frames() {
    let offset = Arc::new(AtomicU64::new(0));
    let (mut p, _thread, counters) = played_ahead(&offset);
    for b in 1..200usize {
        wait_until(|| p.ready(128));
        assert_eq!(p.window((b * 128) as f64, 128, None), Heard::Took(Some(1)));
        let left: Vec<f32> = p.heard().master.iter().step_by(2).copied().collect();
        assert!(
            left.iter().enumerate().all(|(k, s)| *s == (b * 128 + k) as f32),
            "block {b}: {:?}",
            &left[..4]
        );
    }
    assert_eq!((count(&counters.underruns), count(&counters.restarts)), (0, 1));
    assert!(count(&counters.frames) >= 200 * 128 - 128, "rendered ahead");
}

/// An edit to the tracks ahead is heard a guard past the playhead: a new
/// edition from its cut, faded in; never a gap; counted as a rewind.
#[test]
fn an_edit_ahead_is_heard_from_its_cut_without_a_gap() {
    let offset = Arc::new(AtomicU64::new(0));
    let (mut p, _thread, counters) = played_ahead(&offset);
    let mut heard = Vec::new();
    for b in 1..400usize {
        if b == 100 {
            // Once the render ahead is well ahead; and, as an engine that
            // plays as fast as it can edits between blocks, played on once
            // the render ahead has taken the edit (a new edition, from its
            // cut).
            wait_until(|| count(&counters.fill_frames) > 4_000);
            offset.store(1_000, Ordering::Relaxed);
            wait_until(|| count(&counters.rewinds) == 1);
        }
        wait_until(|| p.ready(128));
        p.window((b * 128) as f64, 128, None);
        heard.extend(
            p.heard()
                .master
                .iter()
                .step_by(2)
                .enumerate()
                .map(|(k, s)| s - (b * 128 + k) as f32),
        );
    }
    assert!(
        heard.iter().all(|d| (0.0..=1_000.0).contains(d)),
        "only the song, old or new: no gap"
    );
    let first_new = heard.iter().position(|d| *d == 1_000.0).expect("the edit is heard");
    assert!(heard[first_new..].iter().all(|d| *d == 1_000.0), "and from then on");
    // The edit at heard frame 99 × 128: the new edition from a block and
    // the guard past it (3 ms), faded in over 16 frames.
    let edit = 99 * 128;
    let (guard, fade) = (Prefs::at(48_000).guard, 16);
    assert!(
        first_new > edit && first_new <= edit + 128 + guard + fade + 1,
        "heard a guard past the edit ({} frames)",
        first_new - edit
    );
    assert_eq!(count(&counters.rewinds), 1);
    assert_eq!(
        (count(&counters.underruns), count(&counters.stale_frames)),
        (0, 0),
        "waited for, never stale"
    );
}

/// The transport wraps a loop on its end exactly, mid-block: a block that
/// takes the loop's end and then its start, from two chunks, is one run,
/// heard in order.
#[test]
fn a_block_across_the_loops_end_plays_on_round_it() {
    let (mut p, mut rings, _, counters) = player(4);
    let wrap = Some(Wrap { start: 100.0, end: 200.0 });
    p.restart(160.0, 128, 0);
    let g = p.generation();
    // 40 frames to the loop's end, then its start on.
    let mut end = chunk(g, 0, 0, 40, 1.0);
    end.start = 160.0;
    let mut round = chunk(g, 0, 40, 200, 2.0);
    round.start = 100.0;
    let _ = rings.filled.push(end);
    let _ = rings.filled.push(round);
    assert_eq!(p.window(160.0, 128, wrap), Heard::Took(Some(5)));
    let left: Vec<f32> = p.heard().master.iter().step_by(2).copied().collect();
    assert!(left[..40].iter().all(|s| *s == 1.0) && left[40..].iter().all(|s| *s == 2.0));
    assert_eq!(count(&counters.restarts), 1, "the restart that began it, no other");
    assert_eq!(
        p.window(Wrap::advanced(wrap, 160.0, 128), 128, wrap),
        Heard::Took(Some(5)),
        "and on from round the loop"
    );
}

/// An underrun mid-run: the block plays what it has, then fades each
/// signal from its last value to silence over a few frames (never a
/// step), counts it, and fades back in when the render ahead catches up;
/// allocating nothing.
#[test]
fn an_underrun_fades_out_and_back_in_and_is_counted_without_allocating() {
    let (control, counters) = (Arc::new(Control::default()), Arc::new(Counters::default()));
    let (mut p, mut rings) = Player::sized(control.clone(), counters.clone(), 128, 4, 0, 64);
    p.restart(0.0, 128, 0);
    let g = p.generation();
    // Past the run's start, and a steady 0.5 up to frame 4096 + 192.
    p.skip_whole(STARTUP as usize, None);
    let _ = rings.filled.push(chunk(g, 0, STARTUP, 192, 0.5));
    let at = STARTUP as f64;
    let mut out = Vec::with_capacity(2 * 128 * 2);
    architect::rt::assert_no_alloc(|| {
        for b in 0..2u64 {
            p.window(at + (b * 128) as f64, 128, None);
            out.extend_from_slice(&p.heard().master);
        }
    });
    assert_eq!(counters.underruns.load(Ordering::Relaxed), 1);
    let left: Vec<f32> = out.iter().step_by(2).copied().collect();
    assert!(left[..192].iter().all(|s| *s == 0.5));
    let step = left.windows(2).map(|w| (w[0] - w[1]).abs()).fold(0.0_f32, f32::max);
    assert!(step < 0.5 / 32.0, "a step of {step}: faded, not cut");
    assert_eq!(
        left[192 + UNDERRUN_FADE..],
        vec![0.0; 256 - 192 - UNDERRUN_FADE][..],
        "then silence"
    );
    // Back: faded in from silence.
    let _ = rings.filled.push(chunk(g, 0, STARTUP + 256, 512, 0.5));
    p.window(at + 256.0, 128, None);
    let back: Vec<f32> = p.heard().master.iter().step_by(2).copied().collect();
    assert!(back[0] < 0.05 && back[127] == 0.5, "faded in: {} .. {}", back[0], back[127]);
}

/// A jump moves the place to its frame with the new position, though the
/// marks there are gone (the playhead went past them): no mark needed.
#[test]
fn a_place_jumps_to_a_frame_whatever_its_marks() {
    let mut place = Place::new(Course {
        at: 1_000.0,
        block: 128,
        into_block: 0,
    });
    for _ in 0..10 {
        let (frames, next) = place.course.next(512, None);
        place.advance(frames, next);
    }
    place.catch_up(3_000, None);
    place.jump(2_000, 90_000.0);
    assert_eq!(place.produced, 2_000);
    assert_eq!(place.course.at, 90_000.0);
    assert_eq!(place.course.into_block, 2_000 % 128);
}

/// Says the render ahead's stand-in is to stop, even when the test panics.
struct Over<'a>(&'a AtomicBool);

impl Drop for Over<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// The real-time side while the render ahead runs on a thread of its own:
/// chunks handed over and given back, an edit cut in every few chunks
/// (rendered again from a frame ahead of the playhead, so what was handed
/// over goes stale and is replaced), and the player asked whether a block
/// is covered, for tens of thousands of blocks. Whether the block was
/// short of frames (a fade to silence and back) or not, the real-time
/// thread's blocks allocate and free nothing. As the render ahead itself,
/// its stand-in never has more than [`POOL`] chunks out: what the player can
/// give back always fits the ring it goes back through, however long either
/// thread is kept waiting.
#[test]
fn blocks_allocate_nothing_while_the_render_ahead_hands_over_edits_and_takes_back() {
    let (mut p, mut rings, control, _) = player(32);
    p.restart(0.0, 128, 0);
    let generation = p.generation();
    let done = AtomicBool::new(false);
    let edits = AtomicU64::new(0);
    let blocks = std::thread::scope(|scope| {
        scope.spawn(|| {
            let (mut next, mut edition, mut made, mut out) = (0u64, 0u64, 0u64, 0usize);
            while !done.load(Ordering::Relaxed) {
                // What the player gave back is freed here, off the real-time side.
                while rings.spent.pop().is_ok() {
                    out -= 1;
                }
                let played = control.played.load(Ordering::Relaxed);
                if next >= played + 4096 || out == POOL || rings.filled.is_full() {
                    std::thread::yield_now();
                    continue;
                }
                if made % 40 == 39 {
                    // An edit: from just ahead of the playhead on, rendered again.
                    edition += 1;
                    next = (played + 1024).min(next);
                    control.cut(edition, next);
                    edits.fetch_add(1, Ordering::Relaxed);
                }
                let _ = rings.filled.push(chunk(generation, edition, next, 512, edition as f32 + 1.0));
                next += 512;
                made += 1;
                out += 1;
            }
        });
        let over = Over(&done);
        let blocks = architect::rt::assert_no_alloc(|| {
            let mut blocks = 0u64;
            // At least 20,000 blocks, and until twenty edits have been cut in.
            while blocks < 20_000 || (edits.load(Ordering::Relaxed) < 20 && blocks < 400_000) {
                p.window((blocks * 128) as f64, 128, None);
                if blocks.is_multiple_of(97) {
                    let _ = p.covers(128);
                }
                blocks += 1;
            }
            blocks
        });
        drop(over);
        blocks
    });
    assert!(
        edits.load(Ordering::Relaxed) >= 20,
        "{} edits in {blocks} blocks",
        edits.load(Ordering::Relaxed)
    );
}

#[test]
fn a_filled_window_renders_guard_blocks_instead_of_device_blocks() {
    let prefs = crate::Prefs::at(48_000);
    for block in [32, 64, 128, 137, 256, 512] {
        let batch = prefs.chunk / block * block;
        let depth = prefs.depth / block * block;
        let mut buffered = depth;
        let mut runs = 0;
        for _ in 0..(8 * batch / block) {
            buffered -= block;
            if !prefs.full(buffered, depth, block) {
                let frames = chunk_size(buffered, block, prefs.chunk, depth);
                assert_eq!(frames, batch);
                buffered += frames;
                runs += 1;
            }
        }
        assert_eq!(runs, 8);
        assert_eq!(buffered, depth);
        assert!(!prefs.full(0, depth, block));
        assert!(!prefs.full(block, block * 2, block));
    }
}

#[test]
fn a_calm_window_keeps_its_reserve_through_a_batched_refill() {
    let mut prefs = crate::Prefs::at(48_000);
    let mut aim = prefs.aim();
    for _ in 0..100 {
        aim.saw(aim.target);
        aim.settle(0.1);
    }
    assert!(aim.target < prefs.depth);
    for block in [32, 64, 128, 137, 256, 512, 1024] {
        let mut buffered = aim.target / block * block;
        while prefs.full(buffered, aim.target, block) {
            buffered -= block;
        }
        let batch = chunk_size(buffered, block, prefs.chunk, aim.target);
        assert!(buffered >= prefs.floor + batch, "block {block}");
        // Pass at 48 kHz: 58 ms runnable wait plus 8 ms to refill.
        assert!(buffered >= 66 * 48);
    }
    prefs.depth = 50 * 48;
    let mut shallow = prefs.aim();
    for _ in 0..100 {
        shallow.saw(shallow.target);
        shallow.settle(0.1);
    }
    assert_eq!(shallow.target, prefs.depth);
}

#[test]
fn a_seek_with_little_in_reserve_keeps_the_old_course_until_the_new_one_is_heard() {
    let free = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let may = Arc::clone(&free);
    let (mut player, _thread, counters, _) = asking(move || may.load(Ordering::SeqCst));
    player.restart(0.0, 128, 0);
    let from = player.ahead_rounds().unwrap();
    wait_until(|| player.ahead_rounds().is_some_and(|now| now > from + 2));
    assert!(player.jump(256, 48000., 768));
    free.store(true, Ordering::SeqCst);
    for frame in (0..=768).step_by(128) {
        let at = if frame < 768 { frame } else { 48512 };
        wait_until(|| player.ready(128));
        assert_eq!(player.window(at as f64, 128, None), Heard::Took(Some(1)));
        assert_eq!(player.heard().master[0], at as f32);
    }
    assert_eq!(count(&counters.underruns), 0);
}

/// Force exactly one device period per worker round. When a short first
/// block arrives just as its deadline passes, the worker cannot get ahead
/// again by repeatedly delivering one more expired block.
#[test]
fn a_starved_worker_recovers_even_when_it_finishes_exactly_at_the_playhead() {
    let (asks, asked) = std::sync::mpsc::channel();
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let (mut p, thread, counters, _) = asking(move || {
        if asks.send(()).is_ok() {
            let _ = wait.recv();
        }
        true
    });
    p.restart(0., 128, 0);
    let mut first = None;
    for block in 0..200 {
        asked.recv().unwrap();
        if p.covers(128) {
            first = Some(block);
            break;
        }
        p.window((block * 128) as f64, 128, None);
        go.send(()).unwrap();
    }
    drop(asked);
    drop(go);
    drop(thread);
    assert_eq!(first, Some(2));
    assert_eq!(count(&counters.underruns), 2);
    assert_eq!(p.window(256., 128, None), Heard::Took(Some(1)));
    assert_eq!(p.heard().master[0], 256.);
}

/// The 128-frame outgoing test seeks at a block boundary with 200 frames
/// of compensation. The old chunk spans the landing, 72 frames into a
/// block. Hold the worker before the cut, then after it but before audio.
#[test]
fn a_locate_inside_a_block_waits_for_both_sides_of_the_cut() {
    let (mut p, mut rings, control, counters) = player(16);
    p.restart(0., 128, 0);
    let generation = p.generation();
    assert!(rings.filled.push(chunk(generation, 0, 0, 1024, 1.)).is_ok());
    assert!(p.jump(256, 96_000., 456));
    for start in [0., 128., 96_000.] {
        assert!(p.ready(128));
        assert_eq!(p.window(start, 128, None), Heard::Took(Some(5)));
    }
    let early = p.ready(128);
    control.cut(1, 456);
    control.jumps_taken.store(1, Ordering::Release);
    if early {
        // The worker published the cut between ready and window.
        p.window(96_128., 128, None);
        panic!(
            "accepted old audio across landing, paused={}, prime={:?}",
            control.paused.load(Ordering::SeqCst),
            p.prime
        );
    }
    assert!(!p.ready(128));
    let mut next = chunk(generation, 1, 456, 256, 2.);
    next.start = 96_200.;
    assert!(rings.filled.push(next).is_ok());
    assert!(p.ready(128));
    assert_eq!(p.window(96_128., 128, None), Heard::Took(Some(5)));
    assert_eq!(p.heard().master[..144], [1.; 144]);
    assert_eq!(p.heard().master[144..], [2.; 112]);
    assert!(p.ready(128));
    assert_eq!(p.window(96_256., 128, None), Heard::Took(Some(5)));
    assert_eq!(count(&counters.underruns), 0);
    assert_eq!(p.generation(), generation);
}
