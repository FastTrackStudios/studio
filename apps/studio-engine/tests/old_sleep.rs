//! Old Studio's plug-in sleep suites, ported: `6985ad98f`
//! `crates/studio-engine/daw/standalone/src/audio_engine/render/sleep_tests.rs`
//! (4: plug-ins asleep while they hear silence, end to end on the
//! renderer, nulled against one always running) and the 6 unit tests of
//! `crates/studio-engine/daw/standalone/src/plugin_sleep.rs` (the rule:
//! CLAP's process status and tail, silence and quiet, waking).
//!
//! A plug-in sleeping is not built. A processor has no way to say what it
//! needs next (`processor::Processor` has no process status), `clap-host`
//! calls `process` every block and drops the status CLAP's plug-ins give
//! (`audio.rs`: `started.process(..)` is only checked for an error), and
//! nothing in the graph skips a processor. Every test here is ignored with
//! that reason. The end-to-end ones are written whole against the engine,
//! so they run the day it lands, and fail now where the old engine slept
//! (the blocks a plug-in ran); the rule's own tests have no API at all, so
//! their scenario is in their docs and their body is `unimplemented!`.
//!
//! What changed in the meaning, said once:
//! - The old echo was a CLAP plug-in built into the test binary whose
//!   process status was its mode; here it is a processor hosted by an
//!   in-process plug-in host (`old_support::InProcess`), one plug-in per
//!   mode, its tail what its host reports. The status it would say is
//!   written in it as the old one's, for the day a processor can say it.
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
}

impl Processor for Echo {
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
        // What it would say: the status a processor can't give yet.
        let decayed = self.line.iter().all(|s| s.abs() <= SILENCE / 4.0) && self.burst <= SILENCE / 4.0 && tone == 0.0;
        let _would_sleep = match self.mode {
            Mode::Tail => true,
            Mode::Sleep => decayed,
            Mode::Continue => false,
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
    let song = Song::new(
        &format!("sleep-{mode}-{}", note.map_or(0, |n| (n * 10.0) as u32)),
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
#[ignore = "not built: a plug-in sleeping (a processor has no process status, clap-host drops CLAP's, nothing skips a processor)"]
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
#[ignore = "not built: a plug-in sleeping (a processor has no process status, clap-host drops CLAP's, nothing skips a processor)"]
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
#[ignore = "not built: a plug-in sleeping (a processor has no process status, clap-host drops CLAP's, nothing skips a processor)"]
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
#[ignore = "not built: a plug-in sleeping (a processor has no process status, clap-host drops CLAP's, nothing skips a processor), nor a figure of how much a render slept"]
fn an_offline_render_sleeps_as_the_live_one_does_and_says_how_much() {
    use render::Listening as _;
    let (song, _, _) = song("sleep", Some(3.5));
    let live = render(&song, 0, BLOCKS);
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
    assert!(worst(&live, &offline) <= SILENCE, "off by {}", worst(&live, &offline));
    unimplemented!("the render's count of plug-in blocks slept (old `offline_stats.slept` > 10)");
}

// ── plugin_sleep.rs: the rule ───────────────────────────────────────────

/// Old `continue_never_sleeps_and_sleep_sleeps_only_on_silence_in_and_quiet_out`
/// (`falls_asleep`): `Continue` never sleeps, whatever it has heard;
/// `Sleep` sleeps at once on a block of exact-zero input and quiet output
/// (at most -150 dBFS) with no note; not with input, nor loud output, nor
/// a note.
#[test]
#[ignore = "not built: a plug-in sleeping (no rule for when a plug-in falls asleep: old `plugin_sleep::falls_asleep`)"]
fn continue_never_sleeps_and_sleep_sleeps_only_on_silence_in_and_quiet_out() {
    unimplemented!("falls_asleep(status, heard {{ input_silent, events, output_quiet, frames }}, silent_in, quiet, tail, latency)");
}

/// Old `a_tail_runs_out_past_its_length_and_latency_and_an_infinite_one_never`:
/// `Tail` with a finite tail of 48,000 and latency 64 sleeps once its
/// input has been silent 48,064 frames (not 48,063); an infinite tail
/// never.
#[test]
#[ignore = "not built: a plug-in sleeping (no rule for when a plug-in falls asleep: old `plugin_sleep::falls_asleep`)"]
fn a_tail_runs_out_past_its_length_and_latency_and_an_infinite_one_never() {
    unimplemented!("falls_asleep(Tail, silent and quiet, silent_in 48_063 / 48_064, tail Finite(48_000), latency 64); Infinite never");
}

/// Old `an_honest_quiet_sleeps_once_quiet_past_its_latency`:
/// `ContinueIfNotQuiet` from a plug-in that declares its quiet honest
/// (`com.fasttrackstudio.sleep/1`) sleeps once quiet for its latency (512
/// frames of quiet at latency 512, not 511); not on a loud block.
#[test]
#[ignore = "not built: a plug-in sleeping (no rule for when a plug-in falls asleep, nor the honest-quiet extension)"]
fn an_honest_quiet_sleeps_once_quiet_past_its_latency() {
    unimplemented!("falls_asleep(ContinueIfNotQuiet, quiet 511 / 512 at latency 512); loud output never");
}

/// Old `silence_is_exact_zero_and_quiet_is_under_minus_150_dbfs_and_nan_is_neither`
/// (`silence(l, r)`): `[0, -0]` is silent and quiet; `3e-8` quiet, not
/// silent; `4e-8` neither; a NaN neither.
#[test]
#[ignore = "not built: a plug-in sleeping (no reading of a block as silent or quiet: old `plugin_sleep::silence`)"]
fn silence_is_exact_zero_and_quiet_is_under_minus_150_dbfs_and_nan_is_neither() {
    unimplemented!("silence(&[0.0, -0.0], &[0.0]) == (true, true); 3e-8 (false, true); 4e-8 (false, false); NaN (false, false)");
}

/// Old `asleep_until_input_a_note_or_the_key_moves` (`SleepState`): run
/// with `Sleep` on silence keyed 7, the next blocks keyed 7 are skipped
/// (each saving its average block, 100 µs; two counted); a new key (a
/// parameter moved) wakes it; so does a note; so does input.
#[test]
#[ignore = "not built: a plug-in sleeping (no per-instance sleep state: old `plugin_sleep::SleepState`)"]
fn asleep_until_input_a_note_or_the_key_moves() {
    unimplemented!("SleepState::skip(input_silent, events, key) and ran(status, heard, tail, latency, key, us)");
}

/// Old `a_tail_counts_from_the_last_non_silent_input`: with a tail of
/// 1,024 and blocks of 512, a block of input then two of silence: asleep
/// after the second silent block, not the first.
#[test]
#[ignore = "not built: a plug-in sleeping (no per-instance sleep state: old `plugin_sleep::SleepState`)"]
fn a_tail_counts_from_the_last_non_silent_input() {
    unimplemented!("SleepState::ran(Tail, …) over input, silence, silence with Tail::Finite(1024): asleep at the third block");
}
