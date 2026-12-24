extern crate std;

use alloc::{vec, vec::Vec};

use super::*;

const MODES: [Mode; 7] = [
    Mode::TrimRead,
    Mode::Read,
    Mode::Touch,
    Mode::Latch,
    Mode::LatchPreview,
    Mode::Write,
    Mode::Off,
];
const EVENTS: [Event; 9] = [
    Event::Begin,
    Event::Value(0.25),
    Event::End,
    Event::Play,
    Event::Stop,
    Event::Locate,
    Event::Wrap,
    Event::Punch,
    Event::ModeChanged,
];

fn phases() -> Vec<Phase> {
    vec![
        Phase::Idle,
        Phase::Touched {
            writing: false,
            last: None,
        },
        Phase::Touched {
            writing: false,
            last: Some(0.5),
        },
        Phase::Touched { writing: true, last: None },
        Phase::Touched {
            writing: true,
            last: Some(0.5),
        },
        Phase::Latched { last: 0.5 },
        Phase::Writing,
        Phase::Previewing { value: 0.5 },
    ]
}

fn contexts() -> Vec<Context> {
    let mut out = Vec::new();
    for mode in MODES {
        for armed in [false, true] {
            for playing in [false, true] {
                out.push(Context { mode, armed, playing });
            }
        }
    }
    out
}

/// Whether a pass is open in `phase` (the writer records into it).
fn open(phase: Phase) -> bool {
    matches!(phase, Phase::Touched { writing: true, .. } | Phase::Latched { .. } | Phase::Writing)
}

/// Every mode × every phase × every event × armed × playing: the effects
/// keep the pass's books straight. A pass starts only where none is open
/// and is ended only where one is; nothing is recorded outside a pass; a
/// phase with a pass open has one after, unless the pass ended; a mode
/// that doesn't write (read, trim-read, off, latch-preview) never starts
/// one; nothing written after a stop.
#[test]
fn every_mode_and_event_keeps_the_pass_books_straight() {
    let mut cases = 0;
    for phase in phases() {
        for context in contexts() {
            for event in EVENTS {
                let (after, effects) = next(phase, event, context);
                cases += 1;
                let mut pass = open(phase);
                for effect in &effects {
                    match effect {
                        Effect::StartPass => {
                            assert!(!pass, "{phase:?} {event:?} {context:?}: started over an open pass");
                            pass = true;
                        }
                        Effect::EndPass { .. } => {
                            assert!(pass, "{phase:?} {event:?} {context:?}: ended no pass");
                            pass = false;
                        }
                        Effect::Record(_) | Effect::RecordHeld | Effect::RecordReturn => {
                            assert!(pass, "{phase:?} {event:?} {context:?}: recorded outside a pass");
                        }
                        Effect::Hold(_) | Effect::Trim(_) | Effect::Release | Effect::SetControl(_) | Effect::Punch(_) => {}
                    }
                }
                assert_eq!(
                    pass,
                    open(after),
                    "{phase:?} {event:?} {context:?} -> {after:?}: the books and the phase disagree"
                );
                if effects.contains(&Effect::StartPass) {
                    assert!(
                        matches!(context.mode, Mode::Touch | Mode::Latch | Mode::Write) && context.armed,
                        "{phase:?} {event:?} {context:?}: a pass in a mode that doesn't write, or unarmed"
                    );
                }
                if event == Event::Stop {
                    assert!(
                        !open(after) || effects.is_empty() && open(phase),
                        "{phase:?} {context:?}: still writing after a stop"
                    );
                }
            }
        }
    }
    assert_eq!(cases, 8 * 28 * 9);
}

fn run(context: Context, events: &[Event]) -> (Phase, Vec<Effect>) {
    let mut phase = Phase::Idle;
    let mut all = Vec::new();
    for event in events {
        let (after, effects) = next(phase, *event, context);
        phase = after;
        all.extend(effects);
    }
    (phase, all)
}

fn ctx(mode: Mode) -> Context {
    Context {
        mode,
        armed: true,
        playing: true,
    }
}

#[test]
fn touch_writes_only_while_held_and_glides_back() {
    let (phase, effects) = run(ctx(Mode::Touch), &[Event::Begin, Event::Value(0.3), Event::Value(0.4), Event::End]);
    assert_eq!(phase, Phase::Idle);
    assert_eq!(
        effects,
        [
            Effect::StartPass,
            Effect::Hold(0.3),
            Effect::Record(0.3),
            Effect::Hold(0.4),
            Effect::Record(0.4),
            Effect::RecordReturn,
            Effect::Release,
            Effect::EndPass { on_stop: false }
        ]
    );
}

#[test]
fn latch_holds_the_last_value_until_stop() {
    let (phase, effects) = run(ctx(Mode::Latch), &[Event::Begin, Event::Value(0.7), Event::End]);
    assert_eq!(phase, Phase::Latched { last: 0.7 });
    assert!(!effects.contains(&Effect::Release), "still writing after release");
    let (phase, effects) = next(phase, Event::Stop, ctx(Mode::Latch));
    assert_eq!(phase, Phase::Idle);
    assert_eq!(effects, [Effect::RecordHeld, Effect::Release, Effect::EndPass { on_stop: true }]);
}

#[test]
fn latch_keeps_writing_across_a_loop_wrap() {
    let (phase, _) = run(ctx(Mode::Latch), &[Event::Begin, Event::Value(0.7), Event::End]);
    let (after, effects) = next(phase, Event::Wrap, ctx(Mode::Latch));
    assert_eq!(after, Phase::Latched { last: 0.7 });
    assert_eq!(effects, [Effect::RecordHeld, Effect::EndPass { on_stop: false }, Effect::StartPass]);
}

#[test]
fn write_writes_from_play_to_stop_touched_or_not() {
    let (phase, effects) = run(
        ctx(Mode::Write),
        &[
            Event::Play,
            Event::Value(0.2),
            Event::Begin,
            Event::Value(0.6),
            Event::End,
            Event::Stop,
        ],
    );
    assert_eq!(phase, Phase::Idle);
    assert_eq!(effects.first(), Some(&Effect::StartPass));
    assert!(effects.contains(&Effect::Record(0.2)) && effects.contains(&Effect::Record(0.6)));
    assert_eq!(effects.last(), Some(&Effect::EndPass { on_stop: false }));
}

#[test]
fn latch_preview_writes_nothing_until_punch() {
    let (phase, effects) = run(ctx(Mode::LatchPreview), &[Event::Begin, Event::Value(0.9), Event::End]);
    assert_eq!(phase, Phase::Previewing { value: 0.9 });
    assert!(effects.iter().all(|effect| matches!(effect, Effect::Hold(_))), "{effects:?}");
    let (phase, effects) = next(phase, Event::Punch, ctx(Mode::LatchPreview));
    assert_eq!((phase, effects), (Phase::Idle, vec![Effect::Punch(0.9), Effect::Release]));
}

#[test]
fn trim_read_offsets_and_writes_nothing() {
    let (phase, effects) = run(ctx(Mode::TrimRead), &[Event::Begin, Event::Value(0.1), Event::End]);
    assert_eq!((phase, effects), (Phase::Idle, vec![Effect::Trim(0.1), Effect::Release]));
}

#[test]
fn an_unarmed_envelope_is_never_written() {
    for mode in [Mode::Touch, Mode::Latch, Mode::Write] {
        let unarmed = Context {
            mode,
            armed: false,
            playing: true,
        };
        let (_, effects) = run(unarmed, &[Event::Play, Event::Begin, Event::Value(0.5), Event::End, Event::Stop]);
        assert!(
            effects
                .iter()
                .all(|effect| !matches!(effect, Effect::StartPass | Effect::Record(_))),
            "{mode:?}: {effects:?}"
        );
    }
}

#[test]
fn a_touch_while_stopped_sets_the_control() {
    let stopped = Context {
        mode: Mode::Touch,
        armed: true,
        playing: false,
    };
    let (phase, effects) = run(stopped, &[Event::Begin, Event::Value(0.4), Event::End]);
    assert_eq!((phase, effects), (Phase::Idle, vec![Effect::SetControl(0.4)]));
}

#[test]
fn a_locate_ends_the_pass_and_a_mode_change_mid_pass_ends_it() {
    let (phase, _) = run(ctx(Mode::Touch), &[Event::Begin, Event::Value(0.4)]);
    let (_, effects) = next(phase, Event::Locate, ctx(Mode::Touch));
    assert_eq!(effects, [Effect::RecordHeld, Effect::EndPass { on_stop: false }, Effect::StartPass]);
    let (after, effects) = next(phase, Event::ModeChanged, ctx(Mode::Read));
    assert_eq!(
        after,
        Phase::Touched {
            writing: false,
            last: Some(0.4)
        }
    );
    assert_eq!(effects, [Effect::RecordHeld, Effect::EndPass { on_stop: false }]);
}

/// The hand still on the fader when the song stops: what it held is let go
/// of, or the engine plays the hand's last value over the envelope from then on.
#[test]
fn a_stop_lets_go_of_what_is_held_in_every_mode_that_holds() {
    for (mode, events) in [
        (Mode::Touch, vec![Event::Begin, Event::Value(0.4), Event::Stop]),
        (Mode::Latch, vec![Event::Begin, Event::Value(0.4), Event::Stop]),
        (Mode::Read, vec![Event::Begin, Event::Value(0.4), Event::Stop]),
        (
            Mode::Write,
            vec![Event::Play, Event::Begin, Event::Value(0.4), Event::End, Event::Stop],
        ),
    ] {
        let (_, effects) = run(ctx(mode), &events);
        let held = effects.iter().rposition(|effect| matches!(effect, Effect::Hold(_))).expect("held");
        assert!(effects[held..].contains(&Effect::Release), "{mode:?}: {effects:?}");
    }
    // Played again with the hand still there: held again, and written.
    let (phase, _) = run(ctx(Mode::Touch), &[Event::Begin, Event::Value(0.4), Event::Stop]);
    let (_, effects) = next(phase, Event::Play, ctx(Mode::Touch));
    assert_eq!(effects, [Effect::StartPass, Effect::Hold(0.4), Effect::Record(0.4)]);
}
