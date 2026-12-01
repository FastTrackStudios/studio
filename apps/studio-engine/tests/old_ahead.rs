//! Old Studio's render-ahead suite, ported: `6985ad98f`
//! `crates/studio-engine/daw/standalone/src/audio_engine/ahead.rs` (20:
//! the dual-buffer engine, its plan and its player unit by unit, then the
//! song played whole and played ahead, nulled).
//!
//! Render-ahead is not built: `features/engine/render-ahead/render-ahead`
//! holds the setting (`RenderAhead`, served as `render_ahead.*`) and the
//! tracks kept live (`LiveTracks`), and the performance meter has its
//! readings (`AudioHealth::ahead_*`), but nothing renders ahead: no thread,
//! no chunks, no editions. Every test is ignored with that reason.
//!
//! - The 11 tests of the old machinery's parts (`Course`, `Place`, `Aim`,
//!   `chunk_size`, `Player`) have no API at all: their scenario is in
//!   their docs, their body `unimplemented!`.
//! - The 9 tests of the song played ahead are written whole against the
//!   engine: the song, its edits, render-ahead on and off by its setting,
//!   the counters read from `audio_health`. They run, and fail at the
//!   counters (no restarts, no rewinds counted), or pass where render-ahead
//!   off and on can't differ yet.
//!
//! What changed in the meaning, said once:
//! - Old `play` paced each block like a device (slept a block's time) so
//!   the render-ahead thread kept up. Tests here sleep on no clock: the
//!   engine is offline and renders block after block; a render ahead in an
//!   offline engine must keep up by itself (render what a block needs
//!   before handing it over).
//! - Old `split_song` (seeded media, `Smear` plug-ins) is audio items on
//!   generated WAVs and a hosted in-process `Smear`
//!   (`old_support::InProcess`). Lead's input is the offline device's,
//!   silent. Kick's key send into Lead's channels 3 and 4 is in the song
//!   and keys nothing (a hosted plug-in has no key input in the new graph).
//! - "Rendered whole" (old `prefs: None`) is render-ahead off
//!   (`render_ahead.set_render_ahead {"on": false}`); "dual" is on.
//! - Old `meters().cell(kick).peak(0)` is the engine's `levels().track(Kick).peak_left`.

#[allow(dead_code)] // each old suite's port uses part of it
mod old_support;

use action_call::Value as Body;
use actions::{Action, Request};
use audio::Audio;
use effect_chains::Owner;
use mixer::{Input, MasterWord, MixerAction, Monitoring, StripId};
use old_support::{InProcess, Making, Plug, Song};
use processor::{Inputs, Outputs, Port, Processor};
use project::ProjectAction;
use routing::{Channels, Destination, RoutingAction, Send, SendId};
use serde_json::{Value, json};
use time::Block;
use track::{TrackAction, TrackId};
use transport::TransportAction;

const NOT_BUILT: &str = "not built: render-ahead";
const BLOCK: u32 = 128;

const THROUGH: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];

/// A one-pole smear with memory (old `Smear`): a block run with the wrong
/// state shows.
struct Smear {
    state: [f32; 2],
    _making: Making,
}

impl Processor for Smear {
    fn name(&self) -> &'static str {
        "smear"
    }

    fn ports(&self) -> &[Port] {
        THROUGH
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let frames = (block.frames as usize).min(out.frames());
        let right = 1.min(input.channels() - 1);
        for f in 0..frames {
            self.state[0] += 0.05 * (input.channel(0)[f] - self.state[0]);
            self.state[1] += 0.05 * (input.channel(right)[f] - self.state[1]);
            out.channel_mut(0)[f] = self.state[0];
            if out.channels() > 1 {
                out.channel_mut(1)[f] = self.state[1];
            }
        }
    }
}

const VOCALS: u64 = 1;
const LEAD: u64 = 2;
const BGV: u64 = 3;
const DRUMS: u64 = 4;
const KICK: u64 = 5;
const SNARE: u64 = 6;
const LOOP: u64 = 7;

fn strip(track: u64) -> StripId {
    StripId::Track(TrackId(track))
}

/// The song (old `split_song`, as `play` set it up): Vocals{Lead, BGV},
/// Drums{Kick, Snare}, Loop; every item a second of a moving sine, its
/// pitch by its track's name. Lead armed and monitoring (live, and so its
/// Vocals folder), Loop sending into Vocals and Kick keying Lead (tracks
/// ahead feeding live ones), a stateful plug-in on Lead, Kick and Drums,
/// BGV muted and the master at 0.8. `ahead`: render-ahead on. `looped`:
/// the transport looping over that span, frames.
fn split_song(name: &str, ahead: bool, looped: Option<(i64, i64)>) -> Song {
    let host = InProcess::new(vec![Plug::new("smear", 0, |making| {
        Box::new(Smear {
            state: [0.0; 2],
            _making: making,
        })
    })]);
    let song = Song::new(&format!("ahead-{name}-{ahead}"), BLOCK, Some(&host));
    for (id, name, parent) in [
        (VOCALS, "Vocals", None),
        (LEAD, "Lead", Some(VOCALS)),
        (BGV, "BGV", Some(VOCALS)),
        (DRUMS, "Drums", None),
        (KICK, "Kick", Some(DRUMS)),
        (SNARE, "Snare", Some(DRUMS)),
        (LOOP, "Loop", None),
    ] {
        song.track(id, name, parent);
        if ![VOCALS, DRUMS].contains(&id) {
            let k = name.len() * 7 + name.as_bytes()[0] as usize;
            let sine: Vec<f32> = (0..48_000).map(|i| ((i as f32) * 0.0003 * k as f32).sin() * 0.3).collect();
            song.audio(id, id, 0.0, &sine);
        }
    }
    song.act(ProjectAction::Mixer(MixerAction::SetInput {
        id: TrackId(LEAD),
        input: Some(Input::Audio { channel: 0 }),
    }));
    song.act(ProjectAction::Mixer(MixerAction::SetMonitoring {
        id: TrackId(LEAD),
        monitoring: Monitoring::On,
    }));
    song.act(ProjectAction::Mixer(MixerAction::SetRecordArm {
        id: TrackId(LEAD),
        armed: true,
    }));
    for (n, track) in [LEAD, KICK, DRUMS].into_iter().enumerate() {
        song.effect(Owner::Track(TrackId(track)), 10 + n as u64, "clap:smear", &[]);
    }
    song.act(ProjectAction::Routing(RoutingAction::AddSend {
        send: Send::to_track(SendId(1), TrackId(LOOP), TrackId(VOCALS)),
    }));
    song.act(ProjectAction::Routing(RoutingAction::AddSend {
        send: Send::new(
            SendId(2),
            TrackId(KICK),
            Destination::Track {
                track: TrackId(LEAD),
                channels: Channels { start: 2, count: 2 },
            },
        ),
    }));
    song.act(ProjectAction::Mixer(MixerAction::SetMute {
        id: strip(BGV),
        muted: true,
    }));
    song.act(ProjectAction::Mixer(MixerAction::SetVolume {
        id: StripId::Master(MasterWord::Master),
        gain: 0.8,
    }));
    set_render_ahead(&song, ahead);
    if let Some((start, end)) = looped {
        song.transport(TransportAction::SetLoopRange {
            start: start as f64 / 48_000.0,
            end: end as f64 / 48_000.0,
        });
        song.transport(TransportAction::SetLooping { on: true });
    }
    song
}

fn set_render_ahead(song: &Song, on: bool) {
    let mut value: Value = json!({"on": on});
    value["action"] = json!("render_ahead.set_render_ahead");
    let body: Body = serde_json::from_value(value).expect("an object");
    let action = Action::from_value(body).expect("render_ahead.set_render_ahead");
    song.engine()
        .run(Request {
            by: session::Author::LOCAL,
            action,
        })
        .expect("the setting");
}

/// What a play played: the master (interleaved), Kick's meter after each
/// block, and the render ahead's counters.
struct Played {
    out: Vec<f32>,
    meter: Vec<f32>,
    health: performance_meter::AudioHealth,
}

/// What a test does before each block: the song, and the block's number.
type Edit<'a> = &'a mut dyn FnMut(&Song, usize);

/// `blocks` blocks of [`BLOCK`] played from the start (old `play`), the
/// render ahead on or off; `edit` before each block.
fn play(name: &str, ahead: bool, looped: Option<(i64, i64)>, blocks: usize, edit: Edit<'_>) -> Played {
    let song = split_song(name, ahead, looped);
    song.play_from(0.0);
    let (mut out, mut meter) = (Vec::new(), Vec::new());
    for b in 0..blocks {
        edit(&song, b);
        out.extend(song.render(u64::from(BLOCK)));
        meter.push(song.engine().levels().track(TrackId(KICK)).map_or(-1.0, |levels| levels.peak_left));
    }
    let health = song.engine().audio_health().unwrap_or_default();
    Played { out, meter, health }
}

fn no_edit(_: &Song, _: usize) {}

fn set_volume(song: &Song, track: u64, gain: f64) {
    song.act(ProjectAction::Mixer(MixerAction::SetVolume { id: strip(track), gain }));
}

fn assert_same_from(a: &[f32], b: &[f32], from_block: usize) {
    let from = from_block * BLOCK as usize * 2;
    let worst = a[from..].iter().zip(&b[from..]).map(|(x, y)| (x - y).abs()).fold(0.0_f32, f32::max);
    let heard = a[from..].iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
    assert!(heard > 0.01, "the song is heard");
    let first = a
        .iter()
        .zip(b)
        .skip(from)
        .position(|(x, y)| (x - y).abs() > 1e-6)
        .map(|i| i + from)
        .map(|i| (i / 256, (i % 256) / 2, a[i], b[i]));
    assert!(
        worst < 1e-6,
        "the dual render plays the song: worst {worst}, first (block, frame, whole, dual) {first:?}"
    );
}

/// The first block from `from` where `a` and `b` part.
fn first_difference(a: &[f32], b: &[f32], from: usize) -> Option<usize> {
    (from..a.len() / 256).find(|blk| {
        a[blk * 256..(blk + 1) * 256]
            .iter()
            .zip(&b[blk * 256..(blk + 1) * 256])
            .any(|(x, y)| (x - y).abs() > 1e-4)
    })
}

/// The blocks from `from` to `to` that are silent.
fn silent_blocks(out: &[f32], from: usize, to: usize) -> Vec<usize> {
    (from..to)
        .filter(|b| out[b * 256..(b + 1) * 256].iter().all(|s| s.abs() < 1e-3))
        .collect()
}

// ── the parts (no API) ─────────────────────────────────────────────────

/// Old `without_a_loop_the_course_runs_straight`: a course at 1,000 with
/// blocks of 128, asked for 1,024 with no loop, takes 1,024 and runs on to
/// 2,024, between blocks; from 0, 100 leaves it 100 into a block.
#[test]
#[ignore = "not built: render-ahead (no course of the transport foreseen ahead: old `Course`)"]
fn without_a_loop_the_course_runs_straight() {
    unimplemented!("{NOT_BUILT}: Course {{ at, block, into_block }}::next(frames, wrap)");
}

/// Old `a_loop_wraps_at_the_end_of_the_block_that_reaches_it`: looping
/// 1,000 to 2,000, a course from 1,000 in blocks of 128 asked for 4,096
/// takes 1,024 (the block from 1,896 plays to 2,024, past the loop) and
/// goes on from 1,024 (2,024 wrapped), between blocks; asked for 512 it
/// stops short at 1,512, unwrapped.
#[test]
#[ignore = "not built: render-ahead (no course of the transport foreseen ahead: old `Course`)"]
fn a_loop_wraps_at_the_end_of_the_block_that_reaches_it() {
    unimplemented!("{NOT_BUILT}: Course::next over a loop of 1,000 to 2,000");
}

/// Old `past_the_loop_the_next_block_end_wraps`: looping 0 to 500, a
/// course at 600, 28 into a block of 128, takes 100 and wraps to 200, as
/// the transport does.
#[test]
#[ignore = "not built: render-ahead (no course of the transport foreseen ahead: old `Course`)"]
fn past_the_loop_the_next_block_end_wraps() {
    unimplemented!("{NOT_BUILT}: Course::next past a loop's end");
}

/// Old `a_place_rewinds_to_any_frame_still_ahead`: looping 0 to 1,000, a
/// place from 512 advanced four chunks of 256 (1,024 produced), rewound
/// to 600 produced, is at 112 (the block ending 1,024 wrapped to 24, 88
/// on), and skipping 424 brings it back to where it was.
#[test]
#[ignore = "not built: render-ahead (no place of the render ahead to rewind: old `Place`)"]
fn a_place_rewinds_to_any_frame_still_ahead() {
    unimplemented!("{NOT_BUILT}: Place::advance, rewind(600, wrap), course.skip(424, wrap)");
}

/// Old `the_aim_follows_the_machine`: an aim from 2,000 (floor) to 9,600
/// (depth) starts deep; after calm windows (filled to 9,000 at 0.2 load)
/// it steps down to 7,200; busy windows (0.8) keep it; a dip (1,000 seen)
/// takes it deep at once; long calm takes it to its floor and no lower; a
/// window unseen changes nothing.
#[test]
#[ignore = "not built: render-ahead (no aim of how far ahead to be: old `Aim`)"]
fn the_aim_follows_the_machine() {
    unimplemented!("{NOT_BUILT}: Aim::new(2_000, 9_600), saw(fill), settle(load)");
}

/// Old `chunks_start_small_and_grow`: `chunk_size(ahead, block 128, most
/// 1,024, aim 9,600)`: 128 at 0 ahead, 512 at 300, 1,024 at 5,000, 128 at
/// 9,500 (near the aim).
#[test]
#[ignore = "not built: render-ahead (no chunks: old `chunk_size`)"]
fn chunks_start_small_and_grow() {
    unimplemented!("{NOT_BUILT}: chunk_size(0|300|5000|9500, 128, 1024, 9600) == 128, 512, 1024, 128");
}

/// Old `a_block_plays_the_chunks_for_where_it_is`: a player's first block
/// of a run, nothing ready, is silent and no underrun; chunks of 6 at
/// frames 4 (all 1.0) and 10 (all 2.0) play across blocks of 4: frames
/// 4..8 all 1.0, 8..12 two of 1.0 then two of 2.0; the first chunk,
/// passed, is given back.
#[test]
#[ignore = "not built: render-ahead (no player of chunks rendered ahead: old `Player`)"]
fn a_block_plays_the_chunks_for_where_it_is() {
    unimplemented!("{NOT_BUILT}: Player::window(at, frames) over pushed chunks");
}

/// Old `a_chunk_for_elsewhere_starts_a_new_run`: a chunk of an older run
/// is passed over; one for another place on the timeline from the block's
/// start says `Elsewhere` and takes nothing; one from within the block
/// plays what came before it and starts a new run from its frame (the
/// rest of the block silent, the run's start rendered in the callback).
#[test]
#[ignore = "not built: render-ahead (no runs or generations: old `Player`)"]
fn a_chunk_for_elsewhere_starts_a_new_run() {
    unimplemented!("{NOT_BUILT}: Player::window with chunks of another generation and another place");
}

/// Old `an_edition_takes_over_at_its_cut_with_a_fade`: edition 0 of 1,024
/// frames at 1.0, then a cut at 512 and edition 1 from there at 3.0: up
/// to 512 it is 1.0, then a linear fade of 4 frames (1.4, 1.8, 2.2, 2.6,
/// 3.0), then 3.0; no stale frames counted.
#[test]
#[ignore = "not built: render-ahead (no editions: old `Player`, `Control::cut`)"]
fn an_edition_takes_over_at_its_cut_with_a_fade() {
    unimplemented!("{NOT_BUILT}: Control::cut(1, 512) and the fade from edition 0 to 1");
}

/// Old `a_late_edition_plays_the_old_one_meanwhile`: a cut at 256 whose
/// new frames haven't come: the old ones play on (no gap; 128 stale frames
/// counted), and the new one fades in where it arrives (1.4 on its first
/// frame); no underrun.
#[test]
#[ignore = "not built: render-ahead (no editions: old `Player`)"]
fn a_late_edition_plays_the_old_one_meanwhile() {
    unimplemented!("{NOT_BUILT}: a cut whose edition comes two blocks late");
}

/// Old `replaced_and_passed_chunks_are_given_back`: three chunks of 256,
/// a cut at 256 and an edition of 512 from there: the chunk it replaces
/// (at 512) is given back, and after six blocks every chunk passed is.
#[test]
#[ignore = "not built: render-ahead (no chunks given back: old `Player::pending`)"]
fn replaced_and_passed_chunks_are_given_back() {
    unimplemented!("{NOT_BUILT}: Player::pending after a cut and after the playhead passes");
}

// ── the song played ahead ──────────────────────────────────────────────

/// Once the render ahead has caught up, the dual render plays exactly
/// what the whole render plays: nothing played short, one run.
#[test]
#[ignore = "not built: render-ahead (features/engine/render-ahead holds the setting; nothing renders ahead)"]
fn played_ahead_the_song_is_the_same_song() {
    let whole = play("same-whole", false, None, 160, &mut no_edit);
    let dual = play("same-dual", true, None, 160, &mut no_edit);
    assert_eq!(dual.health.ahead_underruns, 0, "nothing played short");
    assert_eq!(dual.health.ahead_restarts, 1, "one run, from the first block");
    assert_same_from(&whole.out, &dual.out, 60);
}

/// A meter on a track rendered ahead moves with what is heard, block by
/// block, as it does when everything renders in the callback.
#[test]
#[ignore = "not built: render-ahead (features/engine/render-ahead holds the setting; nothing renders ahead)"]
fn a_meter_ahead_moves_with_what_is_heard() {
    let whole = play("meter-whole", false, None, 160, &mut no_edit);
    let dual = play("meter-dual", true, None, 160, &mut no_edit);
    assert!(whole.meter[60..].iter().any(|m| *m > 0.01), "Kick is metered");
    let worst = whole.meter[20..]
        .iter()
        .zip(&dual.meter[20..])
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    assert!(worst < 1e-6, "the meters part by {worst}");
    assert_eq!(dual.health.ahead_restarts, 1, "rendered ahead");
}

/// The same over a loop (1,000 to 6,000): the render ahead wraps where the
/// transport does, so the loop plays on without starting again.
#[test]
#[ignore = "not built: render-ahead (features/engine/render-ahead holds the setting; nothing renders ahead)"]
fn played_ahead_a_loop_wraps_where_the_transport_does() {
    let whole = play("loop-whole", false, Some((1_000, 6_000)), 220, &mut no_edit);
    let dual = play("loop-dual", true, Some((1_000, 6_000)), 220, &mut no_edit);
    assert_eq!(dual.health.ahead_restarts, 1, "the loop was foreseen");
    assert_same_from(&whole.out, &dual.out, 120);
}

/// A fader moved on a track rendered ahead (Kick to 0.25 at block 120) is
/// heard within the guard and a block, not the depth later: about as soon
/// as rendering everything in the callback hears it.
#[test]
#[ignore = "not built: render-ahead (features/engine/render-ahead holds the setting; nothing renders ahead)"]
fn an_edit_ahead_is_heard_at_once() {
    const AT: usize = 120;
    let mut turn_down = |s: &Song, b: usize| {
        if b == AT {
            set_volume(s, KICK, 0.25);
        }
    };
    let before = play("edit-before", true, None, 220, &mut no_edit);
    let after = play("edit-after", true, None, 220, &mut turn_down);
    let heard = first_difference(&before.out, &after.out, 60).expect("the edit is heard");
    assert!(heard >= AT, "not before it was made: block {heard}");
    let whole_before = play("edit-whole-before", false, None, 220, &mut no_edit);
    let whole_after = play("edit-whole-after", false, None, 220, &mut turn_down);
    let whole = first_difference(&whole_before.out, &whole_after.out, 60).expect("heard whole");
    let late_ms = |b: usize| (b - AT) as f64 * 128.0 / 48.0;
    // The guard (3 ms) and the device's block past what the whole render
    // needs: a long way short of the 200 ms depth.
    assert!(
        late_ms(heard) <= late_ms(whole) + 12.0,
        "heard {} ms after the edit; rendered whole, {} ms",
        late_ms(heard),
        late_ms(whole)
    );
    assert!(after.health.ahead_rewinds >= 1, "the render ahead went back");
    assert_eq!(after.health.ahead_underruns, 0);
}

/// A change nothing ahead hears (a live track's fader, a track's name)
/// throws nothing away.
#[test]
#[ignore = "not built: render-ahead (features/engine/render-ahead holds the setting; nothing renders ahead)"]
fn a_change_nothing_ahead_hears_throws_nothing_away() {
    let mut edit = |s: &Song, b: usize| {
        if b == 80 {
            set_volume(s, LEAD, 0.5);
        }
        if b == 100 {
            s.act(TrackAction::RenameTrack {
                id: TrackId(KICK),
                name: "Kick In".into(),
            });
        }
    };
    let played = play("nothing", true, None, 160, &mut edit);
    assert_eq!(played.health.ahead_restarts, 1, "rendered ahead");
    assert_eq!(played.health.ahead_rewinds, 0);
}

/// A fader dragged as fast as a control surface sends (old: a thread
/// moving Kick and Loop every millisecond from block 40, 1 kHz; here
/// eight moves before every block, 128 frames at 48 kHz being 2.7 ms):
/// every block plays, nothing short, the render ahead never runs dry.
#[test]
#[ignore = "not built: render-ahead (features/engine/render-ahead holds the setting; nothing renders ahead)"]
fn a_storm_of_edits_never_plays_short() {
    let mut moves = 0u32;
    let mut edit = |s: &Song, b: usize| {
        if b < 40 {
            return;
        }
        for _ in 0..8 {
            let v = 0.3 + 0.6 * f64::from(moves % 100) / 100.0;
            set_volume(s, KICK, v);
            set_volume(s, LOOP, 1.0 - v / 2.0);
            moves += 1;
        }
    };
    let played = play("storm", true, None, 400, &mut edit);
    assert!(moves > 300, "the storm ran: {moves} moves");
    assert_eq!(played.health.ahead_underruns, 0, "never short");
    // (The items are a second long: 370 blocks.)
    let silent = silent_blocks(&played.out, 40, 370);
    assert!(
        silent.is_empty(),
        "every block heard: silent {silent:?}, restarts {}, stale {} ms, rewinds {}",
        played.health.ahead_restarts,
        played.health.ahead_stale_ms,
        played.health.ahead_rewinds
    );
    assert!(played.health.ahead_rewinds > 10, "edits were heard as they came");
}

/// Play from stop: the song is the same song from its very first block,
/// not one frame of silence.
#[test]
#[ignore = "not built: render-ahead (features/engine/render-ahead holds the setting; nothing renders ahead)"]
fn a_run_starts_without_a_gap() {
    let whole = play("start-whole", false, None, 100, &mut no_edit);
    let dual = play("start-dual", true, None, 100, &mut no_edit);
    assert_same_from(&whole.out, &dual.out, 0);
    assert_eq!(dual.health.ahead_underruns, 0);
    assert_eq!(dual.health.ahead_restarts, 1);
}

/// A locate while playing (to frame 30,000 at block 100): the next block
/// plays the new place with every track, and the song is the same song
/// once the plug-ins ahead (which had heard past the locate) have settled.
#[test]
#[ignore = "not built: render-ahead (features/engine/render-ahead holds the setting; nothing renders ahead)"]
fn a_locate_starts_again_without_a_gap() {
    const AT: usize = 100;
    let mut locate = |s: &Song, b: usize| {
        if b == AT {
            s.transport(TransportAction::Seek {
                seconds: 30_000.0 / 48_000.0,
            });
        }
    };
    let whole = play("locate-whole", false, None, 160, &mut locate);
    let dual = play("locate-dual", true, None, 160, &mut locate);
    assert_eq!(silent_blocks(&dual.out, 0, 160), Vec::<usize>::new());
    assert_eq!(dual.health.ahead_underruns, 0);
    assert_eq!(dual.health.ahead_restarts, 2, "play, and the locate");
    assert_same_from(&whole.out[..AT * 256], &dual.out[..AT * 256], 0);
    assert_same_from(&whole.out, &dual.out, AT + 10);
}

/// Disarming the live track and arming it again (blocks 80 and 160): the
/// tracks ahead play on through both, each new live set's run started in
/// the callback.
#[test]
#[ignore = "not built: render-ahead (features/engine/render-ahead holds the setting; nothing renders ahead)"]
fn arming_and_disarming_play_on_without_a_gap() {
    let mut arm = |s: &Song, b: usize| match b {
        80 => s.act(ProjectAction::Mixer(MixerAction::SetRecordArm {
            id: TrackId(LEAD),
            armed: false,
        })),
        160 => s.act(ProjectAction::Mixer(MixerAction::SetRecordArm {
            id: TrackId(LEAD),
            armed: true,
        })),
        _ => {}
    };
    let whole = play("arm-whole", false, None, 260, &mut arm);
    let dual = play("arm-dual", true, None, 260, &mut arm);
    assert_eq!(silent_blocks(&dual.out, 0, 260), Vec::<usize>::new());
    assert_eq!(dual.health.ahead_underruns, 0);
    assert_eq!(dual.health.ahead_restarts, 3, "play, and each change");
    assert_same_from(&whole.out[..150 * 256], &dual.out[..150 * 256], 110);
    assert_same_from(&whole.out, &dual.out, 200);
}
