//! Old Studio's render-ahead unit tests (`ahead.rs` at `6985ad98f`: the
//! course, the place, the aim, the chunk size and the player), ported.

use super::*;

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

/// The block that reaches the loop's end plays to its own end, past the
/// loop; the course then starts where the transport wraps to.
#[test]
fn a_loop_wraps_at_the_end_of_the_block_that_reaches_it() {
    let wrap = Some(Wrap { start: 1000.0, end: 2000.0 });
    // Blocks from 1000: 1000, 1128, …, 1896 (ends 2024 ≥ 2000).
    let (frames, next) = course(1000.0, 128).next(4096, wrap);
    assert_eq!(frames, 1024);
    assert_eq!(next.at, 1024.0, "2024 wraps to 1000 + 24");
    assert_eq!(next.into_block, 0);
    // A chunk that stops short of that block is not wrapped.
    let (frames, next) = course(1000.0, 128).next(512, wrap);
    assert_eq!((frames, next.at), (512, 1512.0));
}

/// A course already past the loop's end wraps at its very next block end,
/// as the transport does.
#[test]
fn past_the_loop_the_next_block_end_wraps() {
    let wrap = Some(Wrap { start: 0.0, end: 500.0 });
    let start = Course {
        at: 600.0,
        block: 128,
        into_block: 28,
    };
    let (frames, next) = start.next(1024, wrap);
    assert_eq!(frames, 100);
    assert_eq!(next.at, 200.0, "700 wraps to 200");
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
    assert_eq!(place.produced, 1024);
    let ahead = place.course;
    place.rewind(600, wrap);
    assert_eq!(place.produced, 600);
    assert_eq!(place.course.at, 112.0, "the block ending 1024 wraps to 24; 88 on");
    assert_eq!(place.course.skip(424, wrap), ahead, "and on to where it was");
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

fn player(fade_len: usize) -> (Player, Rings, Arc<Control>, Arc<Counters>) {
    let (control, counters) = (Arc::new(Control::default()), Arc::new(Counters::default()));
    let (p, rings) = Player::new(control.clone(), counters.clone(), 128, fade_len);
    (p, rings, control, counters)
}

/// A chunk of the live set 5, every sample `value`.
fn chunk(generation: u64, edition: u64, first: u64, frames: usize, value: f32) -> Box<Chunk> {
    let mut feed = Feed::default();
    feed.reset(frames, 5);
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
            p.window((b * 128) as f64, 128);
            p.heard().master.iter().step_by(2).copied().collect::<Vec<_>>()
        })
        .collect()
}

fn count(of: &AtomicU64) -> u64 {
    of.load(Ordering::Relaxed)
}

/// The block plays the frames rendered for where it is, across chunks; the
/// first block of a run, with nothing ready, is silent and not counted
/// against the render ahead.
#[test]
fn a_block_plays_the_chunks_for_where_it_is() {
    let (mut p, mut rings, _, counters) = player(4);
    assert_eq!(p.window(0.0, 4), Heard::Took(None), "nothing ready yet");
    assert_eq!(count(&counters.underruns), 0);
    assert_eq!(p.heard().master, vec![0.0; 8]);
    let generation = p.generation();
    let _ = rings.filled.push(chunk(generation, 0, 4, 6, 1.0));
    let _ = rings.filled.push(chunk(generation, 0, 10, 6, 2.0));
    assert_eq!(p.window(4.0, 4), Heard::Took(Some(5)));
    assert_eq!(p.heard().master, vec![1.0; 8]);
    assert_eq!(p.window(8.0, 4), Heard::Took(Some(5)));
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
    let _ = p.window(0.0, 4);
    let generation = p.generation();
    let _ = rings.filled.push(chunk(generation.wrapping_sub(1), 0, 4, 4, 9.0));
    let mut far = chunk(generation, 0, 4, 4, 7.0);
    far.start = 50_000.0;
    let _ = rings.filled.push(far);
    assert_eq!(p.window(4.0, 4), Heard::Elsewhere);
    assert_eq!(p.generation(), generation, "the caller starts it");

    let (mut p, mut rings, _, _) = player(4);
    let _ = p.window(0.0, 4);
    let generation = p.generation();
    let _ = rings.filled.push(chunk(generation, 0, 4, 2, 1.0));
    let mut far = chunk(generation, 0, 6, 2, 7.0);
    far.start = 50_000.0;
    let _ = rings.filled.push(far);
    assert_eq!(p.window(4.0, 4), Heard::Took(Some(5)));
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
            p.window((b * 128) as f64, 128);
        }
    });
}
