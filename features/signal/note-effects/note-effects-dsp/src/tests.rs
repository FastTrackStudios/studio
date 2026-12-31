//! Each effect with plain values: which notes go in, which come out, and on
//! which frame. 48 kHz; 120 bpm unless said, so a sixteenth is 6,000 frames.

use midi::{Midi, MidiEvent};
use note_effects::{NoteEffect, Pattern, Rate};
use processor::{Events, Format, Media};

use crate::print::{Note, print};
use crate::{Core, Span, Values};

architect::rt::count_allocations!();

const HZ: f64 = 48_000.0;
/// Quarters a frame at 120 bpm.
const AT_120: f64 = 2.0 / HZ;

fn values(effect: NoteEffect, set: &[(&str, f64)]) -> Values {
    let mut values = Values::of(effect);
    for (id, value) in set {
        values.set(effect.position(id).expect("a parameter it has"), *value);
    }
    values
}

fn core(effect: NoteEffect, set: &[(&str, f64)]) -> Core {
    Core::new(effect, values(effect, set), HZ)
}

fn events() -> Events<MidiEvent> {
    Midi::buffer(&Format {
        max_frames: 4096,
        channels: 0,
        events: 1024,
    })
}

/// A core fed blocks: what it puts out, by frame.
struct Played {
    core: Core,
    at: u64,
    block: u32,
    playing: bool,
    out: Vec<(u64, [u8; 3])>,
}

impl Played {
    fn new(core: Core, block: u32) -> Played {
        Played {
            core,
            at: 0,
            block,
            playing: true,
            out: Vec::new(),
        }
    }

    /// Blocks up to frame `to`, `notes` on their frames.
    fn until(&mut self, to: u64, notes: &[(u64, [u8; 3])]) -> &mut Played {
        while self.at < to {
            let frames = u64::from(self.block).min(to - self.at) as u32;
            let mut input = events();
            for (frame, bytes) in notes
                .iter()
                .filter(|(frame, _)| (self.at..self.at + u64::from(frames)).contains(frame))
            {
                input.push(MidiEvent {
                    offset: (frame - self.at) as u32,
                    bytes: *bytes,
                    turn: None,
                });
            }
            let span = Span {
                offset: 0,
                frames,
                quarter: self.at as f64 * AT_120,
                per_frame: AT_120,
                playing: self.playing,
            };
            self.run(&input, &[span], frames);
        }
        self
    }

    fn run(&mut self, input: &Events<MidiEvent>, spans: &[Span], frames: u32) {
        let mut out = events();
        self.core.process(input, spans, frames, &mut out);
        self.keep(&out);
        self.at += u64::from(frames);
    }

    fn keep(&mut self, out: &Events<MidiEvent>) {
        self.out
            .extend(out.iter().map(|event| (self.at + u64::from(event.offset), event.bytes)));
    }

    /// The notes started: frame and key.
    fn starts(&self) -> Vec<(u64, u8)> {
        let starts = self.out.iter().filter(|(_, bytes)| bytes[0] & 0xf0 == 0x90 && bytes[2] > 0);
        starts.map(|(frame, bytes)| (*frame, bytes[1])).collect()
    }

    fn sounding(&self) -> Vec<u8> {
        let mut down = Vec::new();
        for (_, bytes) in &self.out {
            match bytes[0] & 0xf0 {
                0x90 if bytes[2] > 0 => down.push(bytes[1]),
                0x80 | 0x90 => {
                    if let Some(n) = down.iter().position(|key| *key == bytes[1]) {
                        down.remove(n);
                    }
                }
                _ => {}
            }
        }
        down
    }
}

const fn on(key: u8) -> [u8; 3] {
    [0x90, key, 100]
}

const fn off(key: u8) -> [u8; 3] {
    [0x80, key, 0]
}

/// One note through an effect, held 1,000 frames: what comes out.
fn one(effect: NoteEffect, set: &[(&str, f64)]) -> Vec<(u64, [u8; 3])> {
    let mut played = Played::new(core(effect, set), 256);
    played.until(200_000, &[(100, on(60)), (1_100, off(60))]);
    assert!(played.sounding().is_empty(), "{effect:?}");
    played.out
}

#[test]
fn transpose_moves_a_note_and_its_end() {
    assert_eq!(one(NoteEffect::Transpose, &[("semitones", 7.0)]), [(100, on(67)), (1_100, off(67))]);
}

#[test]
fn a_note_keeps_its_end_when_a_setting_changes_under_it() {
    let mut played = Played::new(core(NoteEffect::Transpose, &[("semitones", 7.0)]), 256);
    played.until(512, &[(100, on(60))]);
    played.core.set(values(NoteEffect::Transpose, &[("semitones", -5.0)]));
    played.until(2_000, &[(1_100, off(60)), (1_200, on(60)), (1_300, off(60))]);
    assert_eq!(played.out, [(100, on(67)), (1_100, off(67)), (1_200, on(55)), (1_300, off(55))]);
}

#[test]
fn velocity_is_held_between_its_softest_and_hardest() {
    let out = one(NoteEffect::Velocity, &[("softest", 20.0), ("hardest", 60.0)]);
    let velocity = out[0].1[2];
    assert!((20..=60).contains(&velocity), "{velocity}");
    assert_eq!(one(NoteEffect::Velocity, &[])[0], (100, on(60)), "straight, it changes nothing");
}

#[test]
fn a_note_outside_the_scale_goes_where_it_says() {
    let into = |outside: f64| {
        let mut played = Played::new(core(NoteEffect::Scale, &[("outside", outside)]), 256);
        played.until(2_000, &[(0, on(61)), (500, off(61)), (1_000, on(64)), (1_500, off(64))]);
        assert!(played.sounding().is_empty());
        played.starts()
    };
    // C major: a C♯ is as near C as D.
    assert_eq!(into(0.0), [(0, 60), (1_000, 64)]);
    assert_eq!(into(1.0), [(0, 60), (1_000, 64)]);
    assert_eq!(into(2.0), [(0, 62), (1_000, 64)]);
    assert_eq!(into(3.0), [(1_000, 64)]);
}

#[test]
fn a_chord_is_strummed_and_ends_with_its_key() {
    let out = one(NoteEffect::Chord, &[("strum", 5.0)]);
    let starts: Vec<_> = out
        .iter()
        .filter(|(_, bytes)| bytes[0] == 0x90)
        .map(|(at, bytes)| (*at, bytes[1]))
        .collect();
    assert_eq!(starts, [(100, 60), (340, 64), (580, 67)]);
    assert!(out[3..].iter().all(|(at, bytes)| *at == 1_100 && bytes[0] == 0x80));
    // Let go of before the strum is over: what hadn't started never does.
    let mut played = Played::new(core(NoteEffect::Chord, &[("strum", 5.0)]), 256);
    played.until(5_000, &[(100, on(60)), (400, off(60))]);
    assert_eq!(played.starts(), [(100, 60), (340, 64)]);
    assert!(played.sounding().is_empty());
}

#[test]
fn length_is_what_it_says_however_long_the_key_is_held() {
    assert_eq!(
        one(NoteEffect::Length, &[("milliseconds", 100.0)]),
        [(100, on(60)), (4_900, off(60))]
    );
    let eighth = Rate::ALL.iter().position(|rate| *rate == Rate::Eighth).expect("listed") as f64;
    assert_eq!(
        one(NoteEffect::Length, &[("by", 1.0), ("rate", eighth)]),
        [(100, on(60)), (12_100, off(60))]
    );
}

#[test]
fn an_arp_at_sixteenths_emits_on_the_exact_frames_across_a_block_boundary() {
    // Blocks no sixteenth is a multiple of, and one frame alone.
    for block in [512, 480, 777, 4_096, 1] {
        let mut played = Played::new(core(NoteEffect::Arpeggiator, &[]), block);
        played.until(
            30_000,
            &[
                (0, on(60)),
                (0, on(64)),
                (0, on(67)),
                (29_000, off(60)),
                (29_000, off(64)),
                (29_000, off(67)),
            ],
        );
        assert_eq!(
            played.starts(),
            [(0, 60), (6_000, 64), (12_000, 67), (18_000, 60), (24_000, 64)],
            "blocks of {block}"
        );
        assert!(played.sounding().is_empty());
    }
}

#[test]
fn an_arp_starts_on_the_grid_or_on_the_note() {
    let starts = |start: f64| {
        let mut played = Played::new(core(NoteEffect::Arpeggiator, &[("start", start)]), 512);
        played.until(16_000, &[(1_000, on(60)), (15_000, off(60))]);
        played.starts().into_iter().map(|(at, _)| at).collect::<Vec<_>>()
    };
    assert_eq!(starts(0.0), [6_000, 12_000]);
    assert_eq!(starts(1.0), [1_000, 7_000, 13_000]);
}

#[test]
fn each_order_plays_its_own() {
    let order = |pattern: Pattern, octaves: f64| {
        let at = Pattern::ALL.iter().position(|each| *each == pattern).expect("listed") as f64;
        let mut played = Played::new(core(NoteEffect::Arpeggiator, &[("pattern", at), ("octaves", octaves)]), 512);
        played.until(6_000 * 7, &[(0, on(67)), (0, on(60)), (0, on(64))]);
        played.starts().into_iter().map(|(_, key)| key).collect::<Vec<_>>()
    };
    assert_eq!(order(Pattern::Up, 1.0), [60, 64, 67, 60, 64, 67, 60]);
    assert_eq!(order(Pattern::Down, 1.0), [67, 64, 60, 67, 64, 60, 67]);
    assert_eq!(order(Pattern::UpDown, 1.0), [60, 64, 67, 64, 60, 64, 67]);
    assert_eq!(order(Pattern::AsPlayed, 1.0), [67, 60, 64, 67, 60, 64, 67]);
    assert_eq!(order(Pattern::Up, 2.0), [60, 64, 67, 72, 76, 79, 60]);
    assert_eq!(order(Pattern::Chord, 1.0)[..3], [67, 60, 64]);
    let random = order(Pattern::Random, 1.0);
    assert_eq!(random, order(Pattern::Random, 1.0), "the same every time");
    assert!(random.iter().all(|key| [60, 64, 67].contains(key)));
}

#[test]
fn a_step_at_nothing_is_a_rest_and_swing_is_late() {
    let mut played = Played::new(
        core(NoteEffect::Arpeggiator, &[("steps", 4.0), ("step_2", 0.0), ("swing", 1.0)]),
        512,
    );
    played.until(30_000, &[(0, on(60))]);
    // Every second sixteenth is a third of one late; the second is silent.
    assert_eq!(played.starts(), [(0, 60), (12_000, 60), (20_000, 60), (24_000, 60)]);
}

#[test]
fn a_latch_holds_a_chord_until_another_or_until_the_song_stops() {
    let mut played = Played::new(core(NoteEffect::Arpeggiator, &[("latch", 1.0)]), 512);
    played.until(18_000, &[(0, on(60)), (100, off(60)), (11_000, on(64)), (11_100, off(64))]);
    assert_eq!(played.starts(), [(0, 60), (6_000, 60), (12_000, 64)]);
    played.playing = false;
    played.until(40_000, &[]);
    assert_eq!(played.starts().len(), 3, "stopped, it lets go");
    assert!(played.sounding().is_empty());
    assert!(played.core.is_quiet());
}

#[test]
fn an_arp_plays_under_live_keys_with_the_song_stopped() {
    let mut played = Played::new(core(NoteEffect::Arpeggiator, &[]), 512);
    played.playing = false;
    played.until(20_000, &[(1_000, on(60)), (19_500, off(60))]);
    assert_eq!(played.starts(), [(1_000, 60), (7_000, 60), (13_000, 60), (19_000, 60)]);
    assert!(played.sounding().is_empty());
}

#[test]
fn a_tempo_change_in_the_middle_of_a_block_moves_the_steps_after_it() {
    let mut played = Played::new(core(NoteEffect::Arpeggiator, &[]), 512);
    // 120 bpm to frame 3,000 (an eighth of a quarter), then 60.
    let mut input = events();
    input.push(MidiEvent::note_on(0, 0, 60, 100));
    let spans = [
        Span {
            offset: 0,
            frames: 3_000,
            quarter: 0.0,
            per_frame: AT_120,
            playing: true,
        },
        Span {
            offset: 3_000,
            frames: 1_000,
            quarter: 0.125,
            per_frame: AT_120 / 2.0,
            playing: true,
        },
    ];
    played.run(&input, &spans, 4_000);
    let mut quarter = 0.125 + 1_000.0 * AT_120 / 2.0;
    for _ in 0..30 {
        let span = Span {
            offset: 0,
            frames: 1_000,
            quarter,
            per_frame: AT_120 / 2.0,
            playing: true,
        };
        played.run(&events(), &[span], 1_000);
        quarter += 1_000.0 * AT_120 / 2.0;
    }
    // Half a sixteenth is left at half the speed; then whole ones.
    assert_eq!(played.starts(), [(0, 60), (9_000, 60), (21_000, 60), (33_000, 60)]);
}

#[test]
fn repeat_strikes_the_held_keys_again_and_fades() {
    let mut played = Played::new(core(NoteEffect::Repeat, &[("fade", 0.5)]), 512);
    played.until(20_000, &[(0, on(60)), (19_000, off(60))]);
    let struck: Vec<_> = played
        .out
        .iter()
        .filter(|(_, bytes)| bytes[0] == 0x90)
        .map(|(at, bytes)| (*at, bytes[2]))
        .collect();
    assert_eq!(struck, [(0, 100), (6_000, 50), (12_000, 25), (18_000, 13)]);
    assert!(played.sounding().is_empty());
}

#[test]
fn an_echo_is_later_softer_and_as_long() {
    let out = one(NoteEffect::Echo, &[("repeats", 2.0), ("fade", 0.5), ("pitch", 12.0)]);
    let expected = [
        (100, on(60)),
        (1_100, off(60)),
        (12_100, [0x90, 72, 50]),
        (13_100, off(72)),
        (24_100, [0x90, 84, 25]),
        (25_100, off(84)),
    ];
    assert_eq!(out, expected);
}

#[test]
fn random_is_the_same_every_time_and_stays_within_what_it_says() {
    let set = [("late", 10.0), ("velocity", 20.0), ("chance", 0.5)];
    let notes: Vec<_> = (0..64u64).flat_map(|n| [(n * 1_000, on(60)), (n * 1_000 + 300, off(60))]).collect();
    let play = |block| {
        let mut played = Played::new(core(NoteEffect::Random, &set), block);
        played.until(70_000, &notes);
        assert!(played.sounding().is_empty());
        played.out
    };
    let out = play(512);
    assert_eq!(out, play(300), "whatever the block");
    let starts: Vec<_> = out.iter().filter(|(_, bytes)| bytes[0] == 0x90).collect();
    assert!((16..=48).contains(&starts.len()), "about half: {}", starts.len());
    assert!(starts.iter().all(|(at, bytes)| at % 1_000 <= 480 && (80..=120).contains(&bytes[2])));
}

#[test]
fn the_filter_lets_some_through_onto_a_channel() {
    let set = [("low_key", 60.0), ("softest", 50.0), ("to_channel", 3.0)];
    let mut played = Played::new(core(NoteEffect::Filter, &set), 256);
    let notes = [
        (0, on(59)),
        (1, [0x90, 60, 20]),
        (2, off(60)),
        (3, on(60)),
        (4, off(60)),
        (5, off(59)),
        (6, [0xb0, 64, 127]),
    ];
    played.until(256, &notes);
    assert_eq!(played.out, [(3, [0x92, 60, 100]), (4, [0x82, 60, 0]), (6, [0xb2, 64, 127])]);
}

#[test]
fn turned_off_everything_ends_and_notes_pass_as_they_are() {
    for effect in NoteEffect::ALL {
        let latch: &[(&str, f64)] = if effect == NoteEffect::Arpeggiator {
            &[("latch", 1.0)]
        } else {
            &[]
        };
        let mut played = Played::new(core(effect, latch), 512);
        played.until(7_000, &[(0, on(60)), (0, on(64)), (6_900, on(67))]);
        let mut out = events();
        played.core.bypass(true, &mut out);
        played.keep(&out);
        assert!(played.sounding().is_empty(), "{effect:?}");
        let before = played.out.len();
        // The keys still down come up, and a new one goes through.
        played.until(
            9_000,
            &[
                (8_000, off(60)),
                (8_000, off(64)),
                (8_000, off(67)),
                (8_500, on(50)),
                (8_600, off(50)),
            ],
        );
        assert_eq!(played.out[before..], [(8_500, on(50)), (8_600, off(50))], "{effect:?}");
    }
}

#[test]
fn a_note_begun_before_the_effect_was_there_is_ended_as_it_began() {
    for effect in NoteEffect::ALL {
        let mut played = Played::new(core(effect, &[]), 512);
        played.until(1_000, &[(10, off(61))]);
        assert_eq!(played.out, [(10, off(61))], "{effect:?}");
    }
}

#[test]
fn playing_allocates_nothing() {
    for effect in NoteEffect::ALL {
        let mut core = core(effect, &[]);
        let (mut input, mut out) = (events(), events());
        for n in 0..200u64 {
            Midi::clear(&mut input, 512);
            Midi::clear(&mut out, 512);
            let key = 40 + (n % 40) as u8;
            input.push(MidiEvent::note_on(3, 0, key, 90));
            input.push(MidiEvent::note_off(400, 0, key.wrapping_sub(3)));
            let span = Span {
                offset: 0,
                frames: 512,
                quarter: n as f64 * 512.0 * AT_120,
                per_frame: AT_120,
                playing: true,
            };
            architect::rt::assert_no_alloc(|| core.process(&input, &[span], 512, &mut out));
        }
    }
}

fn note(start: u64, end: u64, key: u8) -> Note {
    Note {
        start,
        end,
        channel: 0,
        key,
        velocity: 100,
        turn: None,
    }
}

#[test]
fn printing_a_chain_gives_the_notes_the_chain_plays() {
    let written = [note(0, 20_000, 60), note(0, 20_000, 64), note(24_000, 40_000, 55)];
    let chain = || {
        [
            core(NoteEffect::Chord, &[]),
            core(NoteEffect::Arpeggiator, &[]),
            core(NoteEffect::Random, &[]),
            core(NoteEffect::Echo, &[]),
        ]
    };
    let spans = |at: u64, frames: u32, spans: &mut Vec<Span>| {
        spans.push(Span {
            offset: 0,
            frames,
            quarter: at as f64 * AT_120,
            per_frame: AT_120,
            playing: true,
        });
    };
    let printed = print(&mut chain(), &written, (0, 48_000, 96_000), spans);
    // The same chain, played by hand in blocks of another size.
    let mut events_in: Vec<(u64, [u8; 3])> = Vec::new();
    for note in &written {
        events_in.push((note.end, off(note.key)));
        events_in.push((note.start, on(note.key)));
    }
    events_in.sort_by_key(|(at, bytes)| (*at, bytes[0]));
    for core in chain() {
        let mut played = Played::new(core, 333);
        played.until(150_000, &events_in);
        assert!(played.sounding().is_empty());
        events_in = played.out;
    }
    let starts: Vec<_> = events_in
        .iter()
        .filter(|(_, bytes)| bytes[0] == 0x90)
        .map(|(at, bytes)| (*at, bytes[1], bytes[2]))
        .collect();
    let as_printed: Vec<_> = printed.iter().map(|note| (note.start, note.key, note.velocity)).collect();
    assert!(printed.len() > 20);
    assert_eq!(as_printed, starts);
}

#[test]
fn a_latch_printed_lets_go_where_the_item_ends() {
    let mut chain = [core(NoteEffect::Arpeggiator, &[("latch", 1.0)])];
    let printed = print(&mut chain, &[note(0, 100, 60)], (0, 13_000, 48_000), |at, frames, spans| {
        spans.push(Span {
            offset: 0,
            frames,
            quarter: at as f64 * AT_120,
            per_frame: AT_120,
            playing: true,
        });
    });
    assert_eq!(printed.iter().map(|note| note.start).collect::<Vec<_>>(), [0, 6_000, 12_000]);
    // No step after it, and the last one struck plays its gate out, as it
    // does when a key is let go.
    assert_eq!(printed.iter().map(|note| note.end).collect::<Vec<_>>(), [4_800, 10_800, 16_800]);
}
