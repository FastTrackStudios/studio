//! Document playback driven like a host (document mode phases 2 and 3):
//! a fake transport advancing block by block through [`DocumentPlayer`],
//! held against the offline walker (`document::render_schedule`).
//!
//! - From the top, and from any start — inside a legato transition, mid
//!   sustain, in a release tail, on a prefire, on an arrival — the output
//!   is the full render sliced there, bit for bit.
//! - A seek reconstructed on the worker is silent until the playhead
//!   reaches where it was built, fades in, then is the full render again.
//! - Live input beside the document is summed in and leaves the
//!   document's own output exact.
//! - A new schedule (an edit) swapped in mid-playback plays on with no
//!   silent block: the next block is the new full render's.
//!
//! The library is a synthetic CSS-shaped legato patch (sines), the one the
//! phase-2 host-sim used.

use std::sync::Arc;

use crate::{BlockTransport, DocumentPlayer, Input, LiveEvent, Played, Schedule, SeekPolicy};

// The fixture library and the song, shared with tests/no_alloc.rs.
#[path = "support/fixture.rs"]
mod fixture;
use fixture::{Fixture, ID, SLOW_DELAY_FRAMES, song};

fn bits(audio: &[f32]) -> Vec<u32> {
    audio.iter().map(|s| s.to_bits()).collect()
}

/// A host playing from `start` for `frames` frames, in blocks of `block`.
struct Host<'a> {
    player: &'a mut DocumentPlayer,
    sched: Option<Arc<Schedule>>,
    pos: i64,
    block: usize,
    input: Input,
}

impl Host<'_> {
    fn play(&mut self, frames: usize, live: &[(i64, LiveEvent)]) -> (Vec<f32>, Vec<Played>) {
        let mut audio = Vec::with_capacity(frames * 2);
        let mut played = Vec::new();
        let mut buf = vec![0.0f32; self.block * 2];
        let mut done = 0usize;
        while done < frames {
            let n = self.block.min(frames - done);
            let t = BlockTransport {
                playing: true,
                pos_frame: self.pos,
                tempo_bpm: Some(120.0),
            };
            let events: Vec<(u32, LiveEvent)> = live
                .iter()
                .filter(|(at, _)| *at >= self.pos && *at < self.pos + n as i64)
                .map(|(at, e)| ((at - self.pos) as u32, *e))
                .collect();
            played.push(self.player.process(
                self.sched.as_ref(),
                &t,
                self.input,
                &events,
                &mut buf[..n * 2],
            ));
            audio.extend_from_slice(&buf[..n * 2]);
            self.pos += n as i64;
            done += n;
        }
        (audio, played)
    }
}

#[test]
fn from_the_top_the_player_is_the_offline_render() {
    let fx = Fixture::new("top");
    let sched = fx.schedule(&song());
    let full = fx.full(&sched);
    for block in [512, 479, 64] {
        let mut player = DocumentPlayer::new(ID, fx.bank(), Some(fx.bank()), 512);
        let (out, played) = Host {
            player: &mut player,
            sched: Some(sched.clone()),
            pos: 0,
            block,
            input: Input::Live,
        }
        .play(full.len() / 2, &[]);
        assert!(played.iter().all(|p| *p == Played::Document));
        assert_eq!(bits(&out), bits(&full), "block {block}");
        assert_eq!(player.scheduler().reconstructed_voices(), 0);
    }
}

/// The adversarial starts, and what each must reconstruct.
fn starts() -> Vec<(i64, &'static str)> {
    let tick2: i64 = 48_000; // QN 2 at 120 bpm
    let prefire2 = tick2 - SLOW_DELAY_FRAMES;
    vec![
        (20_000, "mid-sustain of the first note"),
        (
            prefire2 + SLOW_DELAY_FRAMES / 2,
            "inside the 333 ms legato transition",
        ),
        (prefire2, "exactly on the prefire"),
        (tick2, "exactly on the arrival"),
        (146_000, "in the release tail after the last note-off"),
    ]
}

#[test]
fn any_start_is_the_full_render_sliced_there() {
    let fx = Fixture::new("starts");
    let sched = fx.schedule(&song());
    let full = fx.full(&sched);
    for (p, what) in starts() {
        let slice = &full[(p as usize) * 2..];
        let mut player = DocumentPlayer::new(ID, fx.bank(), None, 512);
        let (out, _) = Host {
            player: &mut player,
            sched: Some(sched.clone()),
            pos: p,
            block: 512,
            input: Input::Track,
        }
        .play(slice.len() / 2, &[]);
        assert_eq!(bits(&out), bits(slice), "start at {p} ({what})");
        assert!(player.scheduler().reconstructed_voices() > 0, "{what}");
    }
}

#[test]
fn a_seek_built_on_the_worker_is_silent_then_the_full_render() {
    let fx = Fixture::new("worker");
    let sched = fx.schedule(&song());
    let full = fx.full(&sched);
    let policy = SeekPolicy {
        inline_max_frames: 0, // every replay goes to the worker
        lead_frames: 4_800,
        catch_up_max: 48_000,
        fade_frames: 240,
    };
    for (p, what) in starts() {
        let mut player = DocumentPlayer::new(ID, fx.bank(), None, 512)
            .with_worker(fx.bank(), policy)
            .expect("worker");
        let mut host = Host {
            player: &mut player,
            sched: Some(sched.clone()),
            pos: p,
            block: 256,
            input: Input::Track,
        };
        // Play until it comes in (the worker is quick, but real time is
        // not simulated: wait a little between blocks while silent).
        let mut out = Vec::new();
        let mut came_in = None;
        for _ in 0..2_000 {
            let (block, played) = host.play(256, &[]);
            if played[0] == Played::Reconstructing {
                assert!(
                    block.iter().all(|s| *s == 0.0),
                    "{what}: silent while it builds"
                );
                std::thread::sleep(std::time::Duration::from_micros(200));
            } else if came_in.is_none() {
                came_in = Some(host.pos - 256);
            }
            out.extend_from_slice(&block);
            if came_in.is_some_and(|c| host.pos > c + 9_600) {
                break;
            }
        }
        let came_in = came_in.unwrap_or_else(|| panic!("{what}: never came in"));
        assert!(
            came_in >= p + 4_800,
            "{what}: not before where it was built"
        );
        // From the end of the fade-in on: the full render, bit for bit.
        let from = (came_in + 240) as usize;
        let ours = &out[(from - p as usize) * 2..];
        // A late worker plays on past the song's end (even coming in after
        // it, on a loaded machine): compare what both have.
        let start = (from * 2).min(full.len());
        let ours = &ours[..ours.len().min(full.len() - start)];
        let theirs = &full[start..start + ours.len()];
        assert_eq!(bits(ours), bits(theirs), "{what}: after the fade");
    }
}

#[test]
fn live_input_beside_the_document_leaves_it_exact() {
    let fx = Fixture::new("live");
    let sched = fx.schedule(&song());
    let full = fx.full(&sched);
    let live = [
        (
            10_000,
            LiveEvent::NoteOn {
                note: 72,
                velocity: 100,
            },
        ),
        (40_000, LiveEvent::NoteOff { note: 72 }),
        (
            50_000,
            LiveEvent::NoteOn {
                note: 74,
                velocity: 60,
            },
        ),
        (90_000, LiveEvent::NoteOff { note: 74 }),
    ];
    let frames = full.len() / 2;
    let mut player = DocumentPlayer::new(ID, fx.bank(), Some(fx.bank()), 512);
    let (both, _) = Host {
        player: &mut player,
        sched: Some(sched.clone()),
        pos: 0,
        block: 512,
        input: Input::Live,
    }
    .play(frames, &live);

    // The live part alone, played the same way on a plain live bank.
    let mut alone = DocumentPlayer::new(ID, fx.bank(), None, 512);
    let (live_only, _) = Host {
        player: &mut alone,
        sched: None,
        pos: 0,
        block: 512,
        input: Input::Live,
    }
    .play(frames, &live);
    assert!(live_only.iter().any(|s| *s != 0.0), "the live notes sound");
    let sum: Vec<f32> = full.iter().zip(&live_only).map(|(d, l)| d + l).collect();
    assert_eq!(
        bits(&both),
        bits(&sum),
        "document + live, the document's own part untouched"
    );

    // Without the host's claim, the same events are the track's own
    // notes: dropped, the document alone.
    let mut track = DocumentPlayer::new(ID, fx.bank(), Some(fx.bank()), 512);
    let (doc_only, _) = Host {
        player: &mut track,
        sched: Some(sched),
        pos: 0,
        block: 512,
        input: Input::Track,
    }
    .play(frames, &live);
    assert_eq!(bits(&doc_only), bits(&full));
}

#[test]
fn an_edit_swapped_in_mid_playback_plays_on_without_a_dropout() {
    let fx = Fixture::new("edit");
    let before = fx.schedule(&song());
    let mut edited = song();
    edited.notes[2].pitch = 67; // the third note moves up
    edited.notes[2].vel = 40; // and slows its transition
    let after = fx.schedule(&edited);
    let full_after = fx.full(&after);

    let mut player = DocumentPlayer::new(ID, fx.bank(), None, 512);
    let mut host = Host {
        player: &mut player,
        sched: Some(before),
        pos: 0,
        block: 512,
        input: Input::Track,
    };
    let _ = host.play(512 * 100, &[]); // 1.07 s in: mid first note
    host.sched = Some(after);
    let swap_at = host.pos as usize;
    let (rest, played) = host.play(48_000, &[]);
    assert!(played.iter().all(|p| *p == Played::Document));
    assert!(
        rest[..1024].iter().any(|s| *s != 0.0),
        "the block after the edit sounds"
    );
    assert_eq!(
        bits(&rest),
        bits(&full_after[swap_at * 2..swap_at * 2 + rest.len()]),
        "from the swap on: the edited song's full render"
    );
}

#[test]
fn an_edit_built_on_the_worker_takes_over_ahead_without_a_gap() {
    let fx = Fixture::new("edit-worker");
    let before = fx.schedule(&song());
    let mut edited = song();
    edited.notes[2].pitch = 67;
    edited.notes[2].vel = 40;
    let after = fx.schedule(&edited);
    let (full_before, full_after) = (fx.full(&before), fx.full(&after));
    let policy = SeekPolicy {
        inline_max_frames: 0, // every replay goes to the worker
        lead_frames: 4_800,
        catch_up_max: 48_000,
        fade_frames: 240,
    };
    let mut player = DocumentPlayer::new(ID, fx.bank(), None, 256)
        .with_worker(fx.bank(), policy)
        .expect("worker");
    let mut host = Host {
        player: &mut player,
        sched: Some(before),
        pos: 0,
        block: 256,
        input: Input::Track,
    };
    // From the top: no replay, so no worker.
    let (head, _) = host.play(256 * 200, &[]);
    assert_eq!(bits(&head), bits(&full_before[..head.len()]));
    let edit_at = host.pos as usize;
    host.sched = Some(after);
    let mut out = Vec::new();
    for _ in 0..400 {
        let (block, played) = host.play(256, &[]);
        assert_eq!(played[0], Played::Document, "never silent across an edit");
        out.extend_from_slice(&block);
        std::thread::sleep(std::time::Duration::from_micros(100));
    }
    // The old schedule up to a block boundary at least `lead` on, the new
    // one from there, bit for bit.
    let at = |f: usize| (f - edit_at) * 2;
    let boundary = (edit_at + 4_800..edit_at + out.len() / 2)
        .step_by(256)
        .map(|b| b - (b - edit_at) % 256)
        .find(|b| {
            out[at(*b)..] == full_after[*b * 2..*b * 2 + out.len() - at(*b)]
                && out[..at(*b)] == full_before[edit_at * 2..*b * 2]
        });
    assert!(
        boundary.is_some(),
        "the old schedule, then the edited one from a frame ahead"
    );
}

/// A live host's usual start: the playhead put somewhere while stopped,
/// then Play. The replay is too long to run inline, but the stopped blocks
/// tell the player where play will start, so the worker builds it there
/// first (a cue): from the first playing frame the output is the full
/// render, bit for bit, with no silence and no fade. Moving the playhead
/// while stopped builds it again where it now is.
#[test]
fn a_start_cued_while_stopped_is_the_full_render_from_its_first_frame() {
    let fx = Fixture::new("cue");
    let sched = fx.schedule(&song());
    let full = fx.full(&sched);
    let policy = SeekPolicy {
        inline_max_frames: 0, // every replay goes to the worker
        lead_frames: 4_800,
        catch_up_max: 0,
        fade_frames: 240,
    };
    for (p, what) in starts() {
        let mut player = DocumentPlayer::new(ID, fx.bank(), None, 512)
            .with_worker(fx.bank(), policy)
            .expect("worker");
        let mut buf = vec![0.0f32; 512];
        // Stopped somewhere else first, then at the start.
        for (at, blocks) in [(p / 2, 3), (p, 0)] {
            let stopped = BlockTransport { playing: false, pos_frame: at, tempo_bpm: Some(120.0) };
            let mut n = 0;
            while n == 0 || n < blocks || (blocks == 0 && !player.cued()) {
                player.process(Some(&sched), &stopped, Input::Track, &[], &mut buf);
                std::thread::sleep(std::time::Duration::from_micros(200));
                n += 1;
                assert!(n < 20_000, "{what}: the cue never came");
            }
        }
        let slice = &full[(p as usize) * 2..];
        let (out, played) = Host {
            player: &mut player,
            sched: Some(sched.clone()),
            pos: p,
            block: 256,
            input: Input::Track,
        }
        .play(slice.len() / 2, &[]);
        assert!(played.iter().all(|x| *x == Played::Document), "{what}: never silent: {:?}", &played[..played.len().min(6)]);
        assert_eq!(bits(&out), bits(slice), "start at {p} ({what})");
    }
}

/// A loop in a live host: each wrap is a jump back to the loop's start,
/// whose replay is too long to run inline. Told the loop
/// ([`DocumentPlayer::set_loop`]), the player has its start built on the
/// worker while a pass plays (a cue, as from a stop), and swaps it in on
/// the wrap with no fade: every pass is the full render from the loop's
/// start, bit for bit, never silent.
#[test]
fn every_pass_of_a_loop_is_the_full_render_from_its_start() {
    let fx = Fixture::new("loop");
    let sched = fx.schedule(&song());
    let full = fx.full(&sched);
    let policy = SeekPolicy {
        inline_max_frames: 0, // every replay goes to the worker
        lead_frames: 4_800,
        catch_up_max: 0,
        fade_frames: 240,
    };
    const BLOCK: usize = 256;
    // Inside the slow transition, for 100 blocks: the wrap lands mid-way
    // into the next note.
    let start = (48_000 - SLOW_DELAY_FRAMES / 2) as usize / BLOCK * BLOCK;
    let end = start + 100 * BLOCK;
    let mut player = DocumentPlayer::new(ID, fx.bank(), None, 512)
        .with_worker(fx.bank(), policy)
        .expect("worker");
    player.set_loop(Some((start as i64, end as i64)));
    let mut buf = vec![0.0f32; BLOCK * 2];
    let stopped = BlockTransport { playing: false, pos_frame: start as i64, tempo_bpm: Some(120.0) };
    let mut n = 0;
    while n == 0 || !player.cued() {
        player.process(Some(&sched), &stopped, Input::Track, &[], &mut buf);
        std::thread::sleep(std::time::Duration::from_micros(200));
        n += 1;
        assert!(n < 20_000, "the first pass's cue never came");
    }
    let want = &full[start * 2..end * 2];
    for pass in 0..3 {
        let mut out = Vec::with_capacity(want.len());
        for b in 0..(end - start) / BLOCK {
            let t = BlockTransport { playing: true, pos_frame: (start + b * BLOCK) as i64, tempo_bpm: Some(120.0) };
            let played = player.process(Some(&sched), &t, Input::Track, &[], &mut buf);
            assert_eq!(played, Played::Document, "pass {pass}, block {b}: never silent");
            out.extend_from_slice(&buf);
        }
        assert_eq!(bits(&out), bits(want), "pass {pass}");
        // A pass here takes no time: the wrap waits for the worker, which on
        // a busy machine may not have had its turn yet.
        let mut n = 0;
        while !player.loop_cued() {
            std::thread::sleep(std::time::Duration::from_micros(200));
            n += 1;
            assert!(n < 20_000, "pass {pass}: the loop's start never came");
        }
    }
}
