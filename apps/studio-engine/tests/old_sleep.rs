//! Old Studio's plug-in sleep suites, ported: `6985ad98f`
//! `crates/studio-engine/daw/standalone/src/audio_engine/render/sleep_tests.rs`
//! (4: plug-ins asleep while they hear silence, end to end on the
//! renderer, nulled against one always running) and the 6 unit tests of
//! `crates/studio-engine/daw/standalone/src/plugin_sleep.rs` (the rule:
//! CLAP's process status and tail, silence and quiet, waking).
//!
//! A plug-in sleeps through its slot (`effect-slot`, `processor::sleep`:
//! the old rule, ported): it says what it needs after each block
//! (`Processor::status`; a hosted CLAP plug-in's is its process status),
//! and its slot leaves it asleep while its input is silent and nothing
//! wakes it.
//!
//! What changed in the meaning, said once:
//! - The old echo was a CLAP plug-in built into the test binary whose
//!   process status was its mode; here it is a processor hosted by an
//!   in-process plug-in host (`old_support::InProcess`), one plug-in per
//!   mode, saying its status as the old one did.
//! - Old `ProjectRenderer::new` rendering blocks from any frame is the
//!   engine played from 0; old `Offline` with its `offline_stats.slept` is
//!   the render service, whose sleep has no figure yet.

#[allow(dead_code)] // each old suite's port uses part of it
mod old_support;

use std::sync::atomic::Ordering;

use audio::Audio;
use effect_chains::Owner;
use item::{ItemAction, ItemId};
use midi::Midi;
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use old_support::{InProcess, Making, Plug, RATE, Song, left_of_file, worst};
use processor::sleep::{Heard, SleepState, Status, Tail, falls_asleep, silence};
use processor::{Inputs, Outputs, Port, Processor};
use time::Block;
use track::TrackId;

const BLOCK: usize = 1024;
/// The echo's spacing and feedback: 25 repeats take a full line under
/// -150 dBFS.
const ECHO: usize = 4_800;
const FEEDBACK: f32 = 0.5;
/// Its tail: 26 repeats, and a note's burst.
const TAIL: u32 = 26 * ECHO as u32 + 20_000;
/// A note's burst: 0.5, decaying by this each frame (under -150 dBFS in
/// about 16 600 frames).
const BURST_DECAY: f32 = 0.999;
/// -150 dBFS: the loudest a sample may be and still be "quiet" (old
/// `plugin_sleep::SILENCE`).
const SILENCE: f32 = 3.162_277_7e-8;
/// Four seconds.
const BLOCKS: usize = 4 * RATE as usize / BLOCK;

const PORTS: &[Port] = &[
    Port::input::<Audio>("in"),
    Port::input::<Midi>("midi"),
    Port::output::<Audio>("out"),
];

/// What the echo would say of a block (CLAP's process status).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Tail,
    Sleep,
    Continue,
}

/// A stereo echo (one line, both channels the same) whose process status
/// would be its mode: `Tail` (with [`TAIL`]), `Sleep` once its line and
/// burst are under -150 dBFS, `Continue`. A note adds a decaying burst;
/// value 0 a constant tone; it counts the blocks it ran.
struct Echo {
    mode: Mode,
    making: Making,
    line: Vec<f32>,
    pos: usize,
    burst: f32,
    /// What it says of its last block.
    said: Status,
}

impl Processor for Echo {
    fn status(&self) -> Status {
        self.said
    }

    fn name(&self) -> &'static str {
        "echo"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        self.making.ran.fetch_add(1, Ordering::Relaxed);
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let frames = (block.frames as usize).min(out.frames());
        let mut notes = inputs
            .get::<Midi>(1)
            .into_iter()
            .flat_map(|midi| midi.iter())
            .filter(|event| event.started_note().is_some())
            .peekable();
        let tone = self.making.values.get(0) as f32;
        for f in 0..frames {
            if notes.next_if(|event| event.offset as usize <= f).is_some() {
                self.burst = 0.5;
            }
            let x = input.channel(0)[f] + self.burst;
            self.burst *= BURST_DECAY;
            let echo = self.line[self.pos];
            self.line[self.pos] = x + FEEDBACK * echo;
            self.pos = (self.pos + 1) % ECHO;
            let y = input.channel(0)[f] + echo + tone;
            for channel in out.channels_mut() {
                channel[f] = y;
            }
        }
        // What it says: the old echo's process status.
        let decayed = self.line.iter().all(|s| s.abs() <= SILENCE / 4.0) && self.burst <= SILENCE / 4.0 && tone == 0.0;
        self.said = match self.mode {
            Mode::Tail => Status::Tail(Tail::Finite(TAIL)),
            Mode::Sleep if decayed => Status::Sleep,
            Mode::Sleep | Mode::Continue => Status::Continue,
        };
    }
}

fn echo(id: &'static str, mode: Mode) -> Plug {
    Plug::new(id, 0, move |making| {
        Box::new(Echo {
            mode,
            making,
            line: vec![0.0; ECHO],
            pos: 0,
            burst: 0.0,
            said: Status::Continue,
        })
    })
    .with_values(1)
    .with_notes()
    .with_tail(TAIL)
}

/// The echo in each mode, by its old name.
fn host() -> std::sync::Arc<InProcess> {
    InProcess::new(vec![
        echo("echo.tail", Mode::Tail),
        echo("echo.sleep", Mode::Sleep),
        echo("echo.continue", Mode::Continue),
    ])
}

/// A track playing 0.5 for its first quarter second, through the echo in
/// `mode` (`tail`, `sleep`, `continue`), and, with `note`, a MIDI note
/// that many seconds in (old `song`).
fn song(mode: &str, note: Option<f64>) -> (Song, std::sync::Arc<InProcess>, &'static str) {
    let id: &'static str = Box::leak(format!("echo.{mode}").into_boxed_str());
    let host = host();
    // A folder of its own: two tests make the same song, side by side.
    static MADE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let made = MADE.fetch_add(1, Ordering::Relaxed);
    let song = Song::new(
        &format!("sleep-{mode}-{}-{made}", note.map_or(0, |n| (n * 10.0) as u32)),
        BLOCK as u32,
        Some(&host),
    );
    song.track(1, "Bass", None);
    song.audio(1, 1, 0.0, &vec![0.5; RATE as usize / 4]);
    if let Some(at) = note {
        let mut content = MidiItem::new();
        content.notes.insert(NoteId(1), Note::new(0, Q / 4, 60, 100));
        song.act(ItemAction::AddItem {
            item: content.item(ItemId(2), TrackId(1), at, 0.5),
        });
    }
    song.effect(Owner::Track(TrackId(1)), 10, &format!("clap:{id}"), &[]);
    (song, host, id)
}

/// Blocks `from..to` of [`BLOCK`], played on from where it is (from 0 when
/// `from` is): the master's left channel.
fn render(song: &Song, from: usize, to: usize) -> Vec<f32> {
    if from == 0 {
        song.play_from(0.0);
    }
    song.render_left(((to - from) * BLOCK) as u64)
}

fn blocks_run(host: &InProcess, id: &str) -> usize {
    host.ran(id)[0] as usize
}

/// The block after the last frame louder than -150 dBFS.
fn quiet_from(out: &[f32]) -> usize {
    out.iter().rposition(|s| s.abs() > SILENCE).map_or(0, |f| f / BLOCK + 1)
}

#[test]
fn a_tail_rings_out_before_its_plugin_sleeps_and_the_render_nulls_against_one_always_running() {
    let (always, always_host, always_id) = song("continue", None);
    let want = render(&always, 0, BLOCKS);
    assert_eq!(blocks_run(&always_host, always_id), BLOCKS);
    let ring_out = quiet_from(&want);
    assert!(ring_out > 100 && ring_out < BLOCKS - 20, "rings out at block {ring_out}");

    let (song, host, id) = song("tail", None);
    let out = render(&song, 0, BLOCKS);
    let ran = blocks_run(&host, id);
    assert!(worst(&out, &want) <= SILENCE, "off by {}", worst(&out, &want));
    // Its input stops at 0.25 s; it runs its tail past that, then sleeps.
    let tail_end = (12_000 + TAIL as usize).div_ceil(BLOCK);
    assert!(ran >= ring_out, "it slept at block {ran}, before its tail rang out at {ring_out}");
    assert!(
        (tail_end..=tail_end + 1).contains(&ran),
        "ran {ran} blocks, its tail ends at {tail_end}"
    );
}

#[test]
fn a_plugin_that_asks_to_sleep_sleeps_once_quiet_and_a_note_wakes_it() {
    let (always, _, _) = song("continue", Some(3.5));
    let want = render(&always, 0, BLOCKS);
    let (song, host, id) = song("sleep", Some(3.5));
    let note = (3.5 * f64::from(RATE)) as usize / BLOCK;
    let before = render(&song, 0, note);
    let slept_at = blocks_run(&host, id);
    assert!(slept_at < note - 10, "still running at the note: {slept_at} blocks");
    let after = render(&song, note, BLOCKS);
    let woke = blocks_run(&host, id) - slept_at;
    assert!(
        woke >= BLOCKS - note - 2,
        "ran {woke} of the {} blocks after the note",
        BLOCKS - note
    );
    let out: Vec<f32> = before.into_iter().chain(after).collect();
    assert!(worst(&out, &want) <= SILENCE, "off by {}", worst(&out, &want));
    assert!(out[note * BLOCK..].iter().any(|s| s.abs() > 0.1), "the note's burst plays");
}

#[test]
fn a_parameter_set_wakes_a_sleeping_plugin() {
    let (song, host, id) = song("sleep", None);
    let quiet = render(&song, 0, BLOCKS);
    assert!(quiet[(BLOCKS - 1) * BLOCK..].iter().all(|s| *s == 0.0));
    let ran = blocks_run(&host, id);
    assert!(ran < BLOCKS - 20, "asleep: {ran} blocks run");
    // The tone on: the plug-in plays it from the next block.
    song.set_value(Owner::Track(TrackId(1)), 10, 0, 0.25);
    let toned = render(&song, BLOCKS, BLOCKS + 4);
    assert!(blocks_run(&host, id) >= ran + 4, "woken");
    assert!(toned.iter().all(|s| (s - 0.25).abs() < 1e-6), "the tone plays: {:?}", &toned[..4]);
}

#[test]
fn an_offline_render_sleeps_as_the_live_one_does_and_says_how_much() {
    use render::Listening as _;
    let (song, _, _) = song("sleep", Some(3.5));
    let live = render(&song, 0, BLOCKS);
    let before = song.engine().rendered_asleep();
    let files = song
        .engine()
        .listening
        .render_mix(render::RenderMix {
            request: render::RenderRequest {
                range: render::Range::Span {
                    from: 0.0,
                    to: (BLOCKS * BLOCK) as f64 / f64::from(RATE),
                },
                ..render::RenderRequest::default()
            },
            bypass_signal: false,
            exact: true,
            full: false,
        })
        .expect("a render");
    let offline = left_of_file(&song.folder.join("Song").join(&files[0].path));
    // Past the live play's fade in (`bba10fa4a`: play fades in each strip
    // over `transport::DECLICK_FRAMES`; the offline render begins whole, and
    // the song's 0.5 begins on frame 0). Old Studio compared from frame 0.
    let faded = transport::DECLICK_FRAMES as usize;
    let off = worst(&live[faded..], &offline[faded..]);
    assert!(off <= SILENCE, "off by {off}");
    // Old `offline_stats.slept` > 10: the engine's figure for its renders.
    let slept = song.engine().rendered_asleep() - before;
    assert!(slept > 10, "the render's plug-ins slept {slept} blocks");
}

// ── plugin_sleep.rs: the rule ───────────────────────────────────────────

fn heard(input_silent: bool, events: bool, output_quiet: bool) -> Heard {
    Heard {
        input_silent,
        events,
        output_quiet,
        frames: 512,
    }
}

/// Old `continue_never_sleeps_and_sleep_sleeps_only_on_silence_in_and_quiet_out`
/// (`falls_asleep`): `Continue` never sleeps, whatever it has heard;
/// `Sleep` sleeps at once on a block of exact-zero input and quiet output
/// with no note; not with input, nor loud output, nor a note.
#[test]
fn continue_never_sleeps_and_sleep_sleeps_only_on_silence_in_and_quiet_out() {
    let quiet = heard(true, false, true);
    assert!(!falls_asleep(Status::Continue, quiet, u64::MAX, u64::MAX, 0));
    assert!(falls_asleep(Status::Sleep, quiet, 0, 0, 0));
    for not in [heard(false, false, true), heard(true, false, false), heard(true, true, true)] {
        assert!(!falls_asleep(Status::Sleep, not, u64::MAX, u64::MAX, 0), "{not:?}");
    }
}

/// Old `a_tail_runs_out_past_its_length_and_latency_and_an_infinite_one_never`:
/// `Tail` with a tail of 48,000 and latency 64 sleeps once its input has
/// been silent 48,064 frames (not 48,063); an infinite tail never.
#[test]
fn a_tail_runs_out_past_its_length_and_latency_and_an_infinite_one_never() {
    let quiet = heard(true, false, true);
    let tail = Status::Tail(Tail::Finite(48_000));
    assert!(!falls_asleep(tail, quiet, 48_063, 0, 64));
    assert!(falls_asleep(tail, quiet, 48_064, 0, 64));
    assert!(!falls_asleep(Status::Tail(Tail::Infinite), quiet, u64::MAX, u64::MAX, 64));
}

/// Old `an_honest_quiet_sleeps_once_quiet_past_its_latency`:
/// `ContinueIfNotQuiet` (said only by one whose quiet is honest) sleeps once
/// quiet for its latency (512 frames at latency 512, not 511); not on a
/// loud block.
#[test]
fn an_honest_quiet_sleeps_once_quiet_past_its_latency() {
    let quiet = heard(true, false, true);
    assert!(!falls_asleep(Status::ContinueIfNotQuiet, quiet, 0, 511, 512));
    assert!(falls_asleep(Status::ContinueIfNotQuiet, quiet, 0, 512, 512));
    assert!(!falls_asleep(Status::ContinueIfNotQuiet, heard(true, false, false), 0, 10_000, 512));
}

/// Old `silence_is_exact_zero_and_quiet_is_under_minus_150_dbfs_and_nan_is_neither`:
/// `[0, -0]` is silent and quiet; `3e-8` quiet, not silent; `4e-8` neither;
/// a NaN neither.
#[test]
fn silence_is_exact_zero_and_quiet_is_under_minus_150_dbfs_and_nan_is_neither() {
    assert_eq!(silence(&[0.0, -0.0, 0.0]), (true, true));
    assert_eq!(silence(&[3e-8]), (false, true));
    assert_eq!(silence(&[4e-8]), (false, false));
    assert_eq!(silence(&[f32::NAN]), (false, false));
}

/// Old `asleep_until_input_a_note_or_the_key_moves` (`SleepState`): run
/// with `Sleep` on silence keyed 7, the next blocks keyed 7 are skipped
/// (two counted); a new key (a value moved) wakes it; so does a note; so
/// does input. (The old state also counted the time a skipped block saved:
/// the slot counts the blocks, `EffectSlotController::slept`.)
#[test]
fn asleep_until_input_a_note_or_the_key_moves() {
    let asleep = || {
        let mut state = SleepState::default();
        assert!(state.ran(Status::Sleep, heard(true, false, true), 0, 7));
        state
    };
    let mut state = asleep();
    assert!(state.skip(true, false, 7) && state.skip(true, false, 7));
    assert_eq!(state.skipped(), 2);
    assert!(!state.skip(true, false, 8), "a new key wakes it");
    assert!(!state.asleep());
    assert!(!asleep().skip(true, true, 7), "a note wakes it");
    assert!(!asleep().skip(false, false, 7), "input wakes it");
}

/// Old `a_tail_counts_from_the_last_non_silent_input`: with a tail of
/// 1,024 and blocks of 512, a block of input then two of silence: asleep
/// after the second silent block, not the first.
#[test]
fn a_tail_counts_from_the_last_non_silent_input() {
    let tail = Status::Tail(Tail::Finite(1_024));
    let mut state = SleepState::default();
    assert!(!state.ran(tail, heard(false, false, false), 0, 0), "input");
    assert!(!state.ran(tail, heard(true, false, true), 0, 0), "512 silent");
    assert!(state.ran(tail, heard(true, false, true), 0, 0), "1,024 silent: asleep");
}
