//! Old Studio's render-ahead suite, ported: `6985ad98f`
//! `crates/studio-engine/daw/standalone/src/audio_engine/ahead.rs` (20:
//! the dual-buffer engine, its plan and its player unit by unit, then the
//! song played whole and played ahead, nulled).
//!
//! The player crate tests the scheduling primitives. Here a single graph
//! runs split or whole, and we compare the audio and meters at the output.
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

use super::old_support;
use sync::SharedDocument as _;

use crate::{BufferGuard, Config, Output};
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
    // Buffer Guard there to turn on: blocks of 512 ahead against the
    // device's 128 (the dual buffer), a 200 ms window.
    let song = Song::configured(
        &format!("ahead-{name}-{ahead}"),
        Some(&host),
        Config {
            output: Output::Offline,
            block_frames: BLOCK,
            buffer_guard: Some(BufferGuard {
                block: 512,
                window_ms: 200,
            }),
            ..Config::default()
        },
    );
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
        port: None,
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

pub(super) fn set_render_ahead(song: &Song, on: bool) {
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

// ── the parts ───────────────────────────────────────────────────────────
//
// The old machinery's 11 unit tests (`without_a_loop_the_course_runs_straight`,
// `a_loop_wraps_at_the_end_of_the_block_that_reaches_it`,
// `past_the_loop_the_next_block_end_wraps`,
// `a_place_rewinds_to_any_frame_still_ahead`, `the_aim_follows_the_machine`,
// `chunks_start_small_and_grow`, `a_block_plays_the_chunks_for_where_it_is`,
// `a_chunk_for_elsewhere_starts_a_new_run`,
// `an_edition_takes_over_at_its_cut_with_a_fade`,
// `a_late_edition_plays_the_old_one_meanwhile`,
// `replaced_and_passed_chunks_are_given_back`) are the plan's and the
// player's own now, ported with them: `features/engine/render-ahead/
// render-ahead-player/src/tests.rs` (and `a_block_allocates_nothing`).

// ── the song played ahead ──────────────────────────────────────────────

/// Once the render ahead has caught up, the dual render plays exactly
/// what the whole render plays: nothing played short, one run.
#[test]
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

// ── Buffer Guard's own ─────────────────────────────────────────────────

/// The largest step from one sample to the next on either channel of
/// interleaved stereo `out`, from frame `from`: where a click would show.
fn largest_step(out: &[f32], from: usize) -> (usize, f32) {
    (from.max(1)..out.len() / 2)
        .flat_map(|f| (0..2).map(move |c| (f, c)))
        .map(|(f, c)| (f, (out[f * 2 + c] - out[(f - 1) * 2 + c]).abs()))
        .fold((0, 0.0), |a, b| if b.1 > a.1 { b } else { a })
}

/// Lead leaves the live set while playing (monitoring off and disarmed,
/// block 80: it and its Vocals folder go ahead) and comes back (block
/// 160). Each switch holds the render ahead, plays what it rendered to its
/// end and runs whole from that very frame, so what is heard is the whole
/// render's, through both switches: no click, no gap, no frame doubled.
#[test]
fn a_track_leaving_and_joining_the_live_set_while_playing_plays_on_without_a_click() {
    let mut switch = |s: &Song, b: usize| {
        let live = match b {
            80 => false,
            160 => true,
            _ => return,
        };
        s.act(ProjectAction::Mixer(MixerAction::SetMonitoring {
            id: TrackId(LEAD),
            monitoring: if live { Monitoring::On } else { Monitoring::Off },
        }));
        s.act(ProjectAction::Mixer(MixerAction::SetRecordArm {
            id: TrackId(LEAD),
            armed: live,
        }));
    };
    let whole = play("switch-whole", false, None, 260, &mut switch);
    let dual = play("switch-dual", true, None, 260, &mut switch);
    assert_eq!(silent_blocks(&dual.out, 0, 260), Vec::<usize>::new());
    assert_eq!(dual.health.ahead_underruns, 0);
    assert!(
        dual.health.ahead_restarts >= 3,
        "play, and a new split after each switch: {}",
        dual.health.ahead_restarts
    );
    let (at_whole, step_whole) = largest_step(&whole.out, 1);
    let (at, step) = largest_step(&dual.out, 1);
    assert!(
        step <= step_whole + 1e-5,
        "a step of {step} at frame {at}; the whole render's largest is {step_whole} at {at_whole}"
    );
    // The same song as the whole render, every block, through both
    // switches (a bus sums what comes from ahead first: the last bit may
    // differ).
    let parted: Vec<usize> = (0..260)
        .filter(|b| (b * 256..(b + 1) * 256).any(|i| (whole.out[i] - dual.out[i]).abs() >= 1e-5))
        .collect();
    assert_eq!(parted, Vec::<usize>::new(), "blocks where Buffer Guard parts from the whole render");
}

/// Buffer Guard on, through the engine: a song of
/// built-in effects (four tracks with an EQ and a compressor, track 1 kept live),
/// played rendered ahead: the device's block (the player's window, the
/// live steps from the lanes) never touches the allocator, edits to a
/// track ahead between renders included.
#[test]
fn played_ahead_the_device_block_allocates_nothing() {
    let song = Song::configured(
        "alloc",
        None,
        Config {
            output: Output::Offline,
            block_frames: BLOCK,
            buffer_guard: Some(BufferGuard {
                block: 512,
                window_ms: 200,
            }),
            ..Config::default()
        },
    );
    for id in 1..=4u64 {
        song.track(id, &format!("T{id}"), None);
        let sine: Vec<f32> = (0..96_000).map(|i| ((i as f32) * 0.002 * id as f32).sin() * 0.2).collect();
        song.audio(id, id, 0.0, &sine);
        song.effect(Owner::Track(TrackId(id)), 100 + id, "fts:eq", &[]);
        song.effect(Owner::Track(TrackId(id)), 200 + id, "fts:comp", &[]);
    }
    // Track 1 kept live by the song (its input would be the device's).
    song.act(ProjectAction::LiveTracks(render_ahead::LiveTrackAction::SetTrackRenderLive {
        track: TrackId(1),
        live: true,
    }));
    set_render_ahead(&song, true);
    song.play_from(0.0);
    for _ in 0..40 {
        let _ = song.render(u64::from(BLOCK));
    }
    let mut samples = Vec::with_capacity(2 * 200 * BLOCK as usize);
    for n in 0..4 {
        // The song's actions applied before the count, not inside it.
        let engine = song.engine();
        architect::rt::assert_no_alloc(|| engine.render_into(50 * u64::from(BLOCK), &mut samples).unwrap());
        // An edit to a track ahead between renders (off the count): a new
        // edition, faded in on the device's block.
        set_volume(&song, 3, 0.5 + 0.1 * f64::from(n));
    }
    let health = song.engine().audio_health().unwrap_or_default();
    assert_eq!(health.ahead_restarts, 1, "played ahead throughout");
    assert!(health.ahead_rewinds >= 1, "the edits were heard as editions");
}

#[test]
fn the_performance_meter_reports_guard_work_only_while_enabled() {
    let song = split_song("ahead-meter", true, None);
    song.play_from(0.0);
    for _ in 0..60 {
        let _ = song.render(u64::from(BLOCK));
    }
    let engine = song.engine();
    let meter = engine.performance();
    assert!(meter.ahead_cpu_pct > 0.0);
    assert_eq!(meter.ahead_short, engine.audio_health().unwrap().ahead_underruns);
    set_render_ahead(&song, false);
    // Health intervals are consumed on read. Play the next device block.
    let _ = song.render(u64::from(BLOCK));
    let health = engine.audio_health().unwrap();
    assert_eq!((health.ahead_ms, health.ahead_aim_ms), (0.0, 0.0));
    assert_eq!(engine.performance().ahead_cpu_pct, 0.0);
}

#[test]
fn an_edition_follows_only_items_heard_ahead_and_survives_undo() {
    let kick = TrackId(KICK);
    let lead = TrackId(LEAD);
    let mut project = project::ProjectState::default();
    for id in [kick, lead] {
        project
            .apply_mut(
                &TrackAction::AddTrack {
                    track: track::Track::new(id, "Track"),
                }
                .into(),
            )
            .unwrap();
    }
    let live = [lead].into_iter().collect();
    let mut editions = crate::guard::Editions::default();
    let first = editions.observe(&project, &live);
    let add = |id, track| {
        ProjectAction::from(item::ItemAction::AddItem {
            item: audio_item::AudioItem::new("tone.wav".to_string()).item(item::ItemId(id), track, 0., 1.),
        })
    };
    project.apply_mut(&add(1, lead)).unwrap();
    assert_eq!(editions.observe(&project, &live), first);
    let edited = project.apply(&add(2, kick)).unwrap();
    let next = editions.observe(&edited, &live);
    assert_ne!(next, first);
    assert_eq!(editions.observe(&edited, &live), next);
    let undone = editions.observe(&project, &live);
    assert_ne!(undone, next);
    assert_ne!(undone, first);
    editions.clear();
    assert_ne!(editions.observe(&project, &live), undone);
}

#[test]
fn enabling_a_retired_lookahead_moves_both_tracks_together_under_guard() {
    let song = Song::configured(
        "retired-lookahead",
        None,
        Config {
            output: Output::Offline,
            block_frames: BLOCK,
            buffer_guard: Some(BufferGuard {
                block: 512,
                window_ms: 200,
            }),
            ..Config::default()
        },
    );
    // A quiet tone above zero exposes both a discontinuity and an empty
    // delay line. The isolated pulse afterwards must arrive on one sample.
    let mut audio = vec![0.; 48000];
    for (i, x) in audio[..30000].iter_mut().enumerate() {
        *x = 0.02 + 0.01 * (i as f32 * 0.04).sin();
    }
    audio[36000] = 0.01;
    for id in [KICK, SNARE] {
        song.track(id, "Tone", None);
        song.audio(id, id, 0., &audio);
    }
    let owner = Owner::Track(TrackId(KICK));
    let at = comp::position(comp::id::LOOKAHEAD).unwrap();
    song.effect(owner, 10, "fts:comp", &[(at as u32, comp::parameters()[at].normalize(2.).get())]);
    let bypass = |bypass| {
        song.act(ProjectAction::Effects(effect_chains::EffectsAction {
            owner,
            action: signal::ChainAction::BypassBlock {
                layer: signal::MAIN.into(),
                block: "10".into(),
                bypass,
            },
        }))
    };
    bypass(true);
    set_render_ahead(&song, true);
    song.play_from(0.);
    assert_eq!(song.engine().latency().unwrap(), 0);
    let mut out = song.render(12800);
    bypass(false);
    assert_eq!(song.engine().latency().unwrap(), 96);
    out.extend(song.render(12800));
    let health = song.engine().audio_health().unwrap();
    assert!(health.ahead_aim_ms > 0.);
    assert_eq!(health.ahead_underruns, 0);
    let (frame, step) = largest_step(&out, 12000);
    assert!(
        step < 0.002,
        "step {step} at {frame}, {:?}, before and after",
        &out[frame * 2 - 2..frame * 2 + 2]
    );
    assert!(out[24000..].iter().all(|x| *x > 0.001), "gap during enable");
    let rest = song.render_left(16000);
    let pulse: Vec<_> = rest
        .iter()
        .enumerate()
        .skip(31000 - 25600)
        .filter(|(_, x)| x.abs() > 1e-5)
        .map(|(i, _)| i + 25600)
        .collect();
    assert_eq!(pulse, [36096]);
}

#[test]
fn a_local_step_reverses_in_playback_across_loop_wraps() {
    use project::Project as _;
    for ahead in [false, true] {
        let mut pair = None;
        let mut change = |song: &Song, block: usize| {
            if ![120, 160, 200, 240].contains(&block) {
                return;
            }
            let engine = song.engine();
            let pair = pair.get_or_insert_with(|| {
                let before = engine.project.state();
                let after = before
                    .apply(
                        &item::ItemAction::MoveItem {
                            id: item::ItemId(KICK),
                            track: TrackId(KICK),
                            position: 2.0,
                        }
                        .into(),
                    )
                    .unwrap();
                project::StepView {
                    before: before.into(),
                    after: after.into(),
                    undone: false,
                    writing: true,
                }
            });
            pair.undone = block == 160 || block == 240;
            assert!(engine.hear_step(pair.clone()));
            assert_eq!(engine.project.state(), *pair.before, "the writer still owns the document");
        };
        let looped = Some((1000, 6000));
        let base = play(&format!("step-base-{ahead}"), ahead, looped, 300, &mut no_edit);
        let heard = play(&format!("step-flip-{ahead}"), ahead, looped, 300, &mut change);
        for at in [120, 200] {
            let first = first_difference(&base.out, &heard.out, at).expect("Kick moved out of the loop");
            assert!(first <= at + 18, "heard at {first}");
        }
        assert_same_from(&base.out[..200 * 256], &heard.out[..200 * 256], 180);
        assert_same_from(&base.out, &heard.out, 260);
    }
}

/// A device has already processed the stopped seek when Play arrives.
/// The fade on the first block must not recall processors that have
/// started to fill the compensation lines with future sound.
#[test]
fn a_cold_play_with_compensation_matches_from_frame_zero() {
    let audio: Vec<_> = (0..48000).map(|i| (i as f32 * 0.057).sin() * 0.01).collect();
    for block in [32, 128, 1024] {
        let play = |ahead| {
            let song = Song::configured(
                "cold-pdc",
                None,
                Config {
                    output: Output::Offline,
                    block_frames: block,
                    buffer_guard: Some(BufferGuard {
                        block: 1024,
                        window_ms: 200,
                    }),
                    ..Config::default()
                },
            );
            for id in [KICK, SNARE] {
                song.track(id, "Tone", None);
                song.audio(id, id, 8., &audio);
            }
            let at = comp::position(comp::id::LOOKAHEAD).unwrap();
            song.effect(
                Owner::Track(TrackId(KICK)),
                10,
                "fts:comp",
                &[(at as u32, comp::parameters()[at].normalize(8.).get())],
            );
            set_render_ahead(&song, ahead);
            song.transport(TransportAction::Seek { seconds: 8. });
            song.render(u64::from(block));
            song.transport(TransportAction::Play);
            let out = song.render(16384);
            assert_eq!(song.engine().latency().unwrap(), 384);
            if ahead {
                assert_eq!(song.engine().audio_health().unwrap().ahead_restarts, 1);
            }
            out
        };
        let whole = play(false);
        let split = play(true);
        assert!(whole.iter().any(|s| s.abs() > 0.001));
        assert_eq!(
            whole.iter().zip(&split).position(|(a, b)| a.to_bits() != b.to_bits()),
            None,
            "block {block}"
        );
    }
}

#[test]
fn four_direct_inputs_arrive_once_before_the_unrelated_lookahead() {
    for frames in [32, 64] {
        for guard in [false, true] {
            let song = Song::configured(
                "direct-inputs",
                None,
                Config {
                    output: Output::Offline,
                    block_frames: frames,
                    loopback: Some(audio_device::Latency {
                        input_frames: 200,
                        output_frames: 400,
                    }),
                    buffer_guard: Some(BufferGuard {
                        block: 1024,
                        window_ms: 200,
                    }),
                    ..Default::default()
                },
            );
            set_render_ahead(&song, guard);
            song.track(1, "Playback", None);
            let mut signal = vec![0.; 16384];
            signal[8192] = 0.25;
            song.audio(1, 1, 0., &signal);
            song.track(2, "Unrelated", None);
            let at = comp::position(comp::id::LOOKAHEAD).unwrap();
            song.effect(
                Owner::Track(TrackId(2)),
                10,
                "fts:comp",
                &[(at as u32, comp::parameters()[at].normalize(5.).get())],
            );
            song.track(3, "Bus", None);
            song.act(MixerAction::SetVolume { id: strip(3), gain: 0.5 });
            let engine = song.engine();
            // Automatic is the default above three milliseconds.
            for number in 4..8 {
                let id = TrackId(number);
                song.track(number, "Input", Some(3));
                song.act(MixerAction::SetVolume {
                    id: strip(number),
                    gain: 0.25,
                });
                song.act(MixerAction::SetInput {
                    id,
                    input: Some(Input::Audio { channel: 0 }),
                    port: None,
                });
                song.act(MixerAction::SetMonitoring {
                    id,
                    monitoring: Monitoring::On,
                });
                song.act(MixerAction::SetRecordArm { id, armed: true });
            }
            for number in 4..8 {
                let route = song.engine().monitor_route(TrackId(number));
                assert!(route.direct && route.frames == 0, "{route:?}");
            }
            let latency = engine.latency().unwrap() as usize;
            assert!(latency > 144);
            song.play_from(0.);
            let audio = song.render_left(10240);
            let hits = old_support::hits(&audio);
            let first = 8192 + latency;
            assert_eq!(
                hits.iter().map(|h| h.0).collect::<Vec<_>>(),
                [first, first + 600, first + 1200, first + 1800]
                    .into_iter()
                    .filter(|&frame| frame < audio.len())
                    .collect::<Vec<_>>(),
                "{guard} {frames}"
            );
            for pair in hits.windows(2) {
                assert!((pair[1].1 - pair[0].1 * 0.5).abs() < 1e-6, "{hits:?}");
            }
        }
    }
}

#[test]
fn direct_reverb_branches_at_the_send_and_a_hosted_insert_falls_back() {
    let host = InProcess::new(vec![Plug::new("smear", 0, |making| {
        Box::new(Smear {
            state: [0.; 2],
            _making: making,
        })
    })]);
    let song = Song::configured(
        "direct-send",
        Some(&host),
        Config {
            output: Output::Offline,
            block_frames: 64,
            loopback: Some(audio_device::Latency {
                input_frames: 200,
                output_frames: 400,
            }),
            ..Default::default()
        },
    );
    song.track(1, "Pulse", None);
    let mut audio = vec![0.; 16384];
    audio[4096] = 0.25;
    song.audio(1, 1, 0., &audio);
    song.track(2, "Input", None);
    song.track(3, "Return", None);
    let id = TrackId(2);
    song.effect(Owner::Track(TrackId(3)), 11, "fts:reverb", &[(9, 1.)]);
    song.act(RoutingAction::AddSend {
        send: Send::to_track(SendId(1), id, TrackId(3)),
    });
    song.act(MixerAction::SetInput {
        id,
        input: Some(Input::Audio { channel: 0 }),
        port: None,
    });
    song.act(MixerAction::SetMonitoring {
        id,
        monitoring: Monitoring::On,
    });
    song.act(MixerAction::SetRecordArm { id, armed: true });
    song.act(MixerAction::SetVolume { id: strip(2), gain: 0.25 });
    let engine = song.engine();
    assert!(engine.set_low_latency(crate::LowLatency::Always));
    let route = song.engine().monitor_route(id);
    assert!(route.direct, "{route:?}");
    song.play_from(0.);
    let played = song.render_left(15000);
    assert_eq!(played[4696], played[4096] * 0.25);
    assert!(
        played
            .iter()
            .enumerate()
            .any(|(i, v)| i > 4696 && (i - 4096) % 600 != 0 && v.abs() > 1e-6),
        "a wet return between repeats"
    );
    song.transport(TransportAction::Stop);
    song.effect(Owner::Track(id), 12, "clap:smear", &[]);
    let route = song.engine().monitor_route(id);
    assert!(!route.direct && route.reason.is_some(), "{route:?}");
    assert_eq!(engine.graph_fault(), None);
}

#[test]
fn a_constant_monitor_survives_loop_punch_and_bypass_and_fades_at_the_edges() {
    for guard in [false, true] {
        let song = Song::configured(
            "direct-edges",
            None,
            Config {
                output: Output::Offline,
                block_frames: 32,
                loopback: Some(audio_device::Latency {
                    input_frames: 32,
                    output_frames: 32,
                }),
                buffer_guard: Some(BufferGuard {
                    block: 1024,
                    window_ms: 200,
                }),
                ..Default::default()
            },
        );
        set_render_ahead(&song, guard);
        let id = TrackId(1);
        song.track(1, "Input", None);
        song.act(MixerAction::SetInput {
            id,
            input: Some(Input::Audio { channel: 0 }),
            port: None,
        });
        song.act(MixerAction::SetMonitoring {
            id,
            monitoring: Monitoring::On,
        });
        song.effect(Owner::Track(id), 10, "fts:eq", &[]);
        let engine = song.engine();
        engine.set_low_latency(crate::LowLatency::Always);
        engine.play_at_inputs(vec![vec![0.125; 128]]).unwrap();
        song.transport(TransportAction::SetLoopRange { start: 0., end: 0.25 });
        song.transport(TransportAction::SetLooping { on: true });
        song.play_from(0.);
        let mut tape = song.render_left(1024);
        song.act(MixerAction::SetRecordArm { id, armed: true });
        tape.extend(song.render_left(24000));
        assert!(engine.monitor_route(id).direct);
        for bypass in [true, false] {
            song.act(ProjectAction::Effects(effect_chains::EffectsAction {
                owner: Owner::Track(id),
                action: signal::ChainAction::BypassBlock {
                    layer: signal::MAIN.into(),
                    block: "10".into(),
                    bypass,
                },
            }));
            tape.extend(song.render_left(1024));
        }
        for action in [recording::RecorderAction::StartRecording, recording::RecorderAction::StopRecording] {
            engine.run_recorder(action, session::Author::LOCAL).unwrap();
            tape.extend(song.render_left(4096));
        }
        song.act(MixerAction::SetRecordArm { id, armed: false });
        tape.extend(song.render_left(16384));
        let start = tape.iter().position(|v| v.abs() > 0.00001).unwrap();
        let end = tape.iter().rposition(|v| v.abs() > 0.00001).unwrap();
        assert!(start < 12000 && end >= 35000 && end < tape.len() - 1, "{guard} {start} {end}");
        for (i, pair) in tape.windows(2).enumerate() {
            assert!((pair[0] - pair[1]).abs() < 0.003, "step {guard} {i} {pair:?}");
            if (start + 64..end - 64).contains(&i) {
                assert!((pair[0] - 0.125).abs() < 0.00001, "level {guard} {i} {pair:?}");
            }
        }
        song.act(MixerAction::SetRecordArm { id, armed: true });
        song.render_left(16384);
        assert!(engine.monitor_route(id).direct);
        let next = tempfile::tempdir().unwrap();
        engine.new_session(next.path()).unwrap();
        let switched = song.render_left(16384);
        assert!(!engine.monitor_route(id).direct);
        assert!(switched[12000..].iter().all(|v| *v == 0.));
        assert!(switched.windows(2).all(|p| (p[0] - p[1]).abs() < 0.003));
    }
}

#[test]
fn confirmation_keeps_an_empty_player_for_the_reverse_step() {
    let song = Song::new("empty-step", BLOCK, None);
    song.track(KICK, "Kick", None);
    song.audio(KICK, KICK, 0., &[0.2; 48000]);
    song.play_from(0.);
    let audible = || song.render_left(2048)[1024..].iter().any(|x| x.abs() > 0.01);
    assert!(audible());
    let engine = song.engine();
    let mut writer = engine.for_window(1234).unwrap();
    let before = writer.state();
    let bytes = writer
        .execute_all(&[item::ItemAction::RemoveItem { id: item::ItemId(KICK) }.into()])
        .unwrap();
    let mut pair = project::StepView {
        before: before.into(),
        after: writer.state().into(),
        undone: false,
        writing: true,
    };
    engine.prepare_players(pair.clone());
    assert!(audible(), "preparing must not mute the playing side");
    assert!(engine.mix.lock().unwrap().anticipated.is_some());
    assert!(engine.hear_step(pair.clone()));
    assert!(engine.mix.lock().unwrap().anticipated.is_none());
    assert!(!audible());
    pair.undone = true;
    assert!(engine.hear_step(pair.clone()));
    assert!(audible());
    // The earlier removal reaches the document while its undo is playing.
    engine.shared().receive(vec![sync::Update(bytes)]).unwrap();
    assert!(!audible());
    assert!(engine.hear_step(pair));
    assert!(audible());
}

#[test]
fn a_peer_between_preview_and_confirmation_is_heard() {
    let song = Song::new("peer-step", BLOCK, None);
    song.track(KICK, "Kick", None);
    song.audio(KICK, KICK, 0., &[0.2; 48000]);
    song.play_from(0.);
    let peak = || song.render_left(2048)[1024..].iter().copied().fold(0.0_f32, f32::max);
    let initial = peak();
    assert!(initial > 0.01);
    let engine = song.engine();
    let mut writer = engine.for_window(1234).unwrap();
    let mut peer = engine.for_window(2345).unwrap();
    let before = writer.state();
    let bytes = writer
        .execute_all(&[item::ItemAction::RemoveItem { id: item::ItemId(KICK) }.into()])
        .unwrap();
    let pair = project::StepView {
        before: before.into(),
        after: writer.state().into(),
        undone: false,
        writing: true,
    };
    assert!(engine.hear_step(pair));
    assert!(peak() < 1e-6);
    let quieter = peer
        .execute_all(&[MixerAction::SetVolume {
            id: strip(KICK),
            gain: 0.25,
        }
        .into()])
        .unwrap();
    engine.shared().receive(vec![sync::Update(quieter)]).unwrap();
    assert!((peak() / initial - 0.25).abs() < 0.01);
    engine.shared().receive(vec![sync::Update(bytes)]).unwrap();
    assert!(peak() < 1e-6);
}
