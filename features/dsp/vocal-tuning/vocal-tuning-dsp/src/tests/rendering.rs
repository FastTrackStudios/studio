//! Rendering edits of a voice whose pitch and formants are known.

use vocal_tuning::{Note, NoteEdit, Tuning};

use super::voice::{FORMANTS, Part, RATE, Sung, hold, sing, sing_with};
use crate::measure::landed;
use crate::{Heard, Plan, read_from};

const PHRASE: [Part; 7] = [
    Part::Rest { seconds: 0.2 },
    hold_57(),
    Part::Glide { to: 59.0, seconds: 0.05 },
    Part::Sing {
        pitch: 59.0,
        vibrato: 0.3,
        drift: 0.0,
        seconds: 0.6,
    },
    Part::Hiss { seconds: 0.15 },
    Part::Sing {
        pitch: 61.8,
        vibrato: 0.0,
        drift: 0.6,
        seconds: 0.7,
    },
    Part::Rest { seconds: 0.3 },
];

const fn hold_57() -> Part {
    Part::Sing {
        pitch: 57.3,
        vibrato: 0.0,
        drift: 0.0,
        seconds: 0.5,
    }
}

struct Take {
    sung: Sung,
    heard: Heard,
    notes: Vec<Note>,
}

fn take(parts: &[Part]) -> Take {
    let sung = sing(parts);
    let heard = Heard::listen(&sung.samples, RATE);
    let notes = heard.notes();
    Take { sung, heard, notes }
}

impl Take {
    fn tuned(&self, edit: impl Fn(usize, &Note) -> NoteEdit) -> (Tuning, Vec<f32>) {
        let notes = self
            .notes
            .iter()
            .enumerate()
            .map(|(n, note)| Note {
                edit: edit(n, note),
                ..*note
            })
            .collect();
        let tuning = Tuning { notes, bypass: false };
        let out = render(&Plan::new(&self.heard, &tuning), &self.sung.samples);
        (tuning, out)
    }

    fn at(&self, seconds: f64) -> usize {
        (seconds * RATE) as usize
    }
}

fn render(plan: &Plan, recording: &[f32]) -> Vec<f32> {
    plan.render_whole(recording)
}

#[test]
fn nothing_asked_is_the_recording_bit_for_bit() {
    let take = take(&PHRASE);
    assert_eq!(take.notes.len(), 3, "{:#?}", take.notes);
    let (_, out) = take.tuned(|_, _| NoteEdit::NONE);
    assert!(out == take.sung.samples);
    let moved = Tuning {
        notes: take
            .notes
            .iter()
            .map(|note| Note {
                edit: NoteEdit {
                    shift: 1.0,
                    ..NoteEdit::NONE
                },
                ..*note
            })
            .collect(),
        bypass: true,
    };
    assert!(
        render(&Plan::new(&take.heard, &moved), &take.sung.samples) == take.sung.samples,
        "bypassed"
    );
}

#[test]
fn laid_out_where_it_was_the_voice_is_as_it_was() {
    // A formant shift too small to hear lays every period out again at the
    // pace it had: all that's left is what the grains themselves do.
    let take = take(&PHRASE);
    let (_, out) = take.tuned(|_, _| NoteEdit {
        formant: 0.0011,
        ..NoteEdit::NONE
    });
    let plan = Plan::new(
        &take.heard,
        &Tuning {
            notes: take
                .notes
                .iter()
                .map(|n| Note {
                    edit: NoteEdit {
                        formant: 0.0011,
                        ..NoteEdit::NONE
                    },
                    ..*n
                })
                .collect(),
            bypass: false,
        },
    );
    assert!(plan.grains() > 300);
    let power = |of: &mut dyn Iterator<Item = f32>| of.map(|x| f64::from(x * x)).sum::<f64>();
    let error = power(&mut out.iter().zip(&take.sung.samples).map(|(a, b)| a - b));
    let whole = power(&mut take.sung.samples.iter().copied());
    let floor = 10.0 * (error / whole).log10();
    assert!(floor < -45.0, "{floor:.1} dB");
}

#[test]
fn a_note_lands_where_its_asked_to() {
    let take = take(&PHRASE);
    for cents in [-300.0, -100.0, -30.0, 30.0, 100.0, 300.0] {
        let (tuning, out) = take.tuned(|_, _| NoteEdit {
            shift: cents / 100.0,
            ..NoteEdit::NONE
        });
        let heard = Heard::listen(&out, RATE);
        let landed = landed(&tuning, &heard);
        assert_eq!(landed.len(), 3);
        for note in landed {
            assert!(note.off().abs() < 5.0, "asked {cents:+}: {note:?} is {:.1} cents off", note.off());
        }
    }
}

#[test]
fn only_the_note_asked_for_changes() {
    let take = take(&PHRASE);
    let (_, out) = take.tuned(|n, _| {
        if n == 0 {
            NoteEdit {
                shift: -0.3,
                ..NoteEdit::NONE
            }
        } else {
            NoteEdit::NONE
        }
    });
    let differs: Vec<f64> = out
        .iter()
        .zip(&take.sung.samples)
        .enumerate()
        .filter(|(_, (a, b))| a != b)
        .map(|(n, _)| n as f64 / RATE)
        .collect();
    let (first, last) = (differs[0], differs[differs.len() - 1]);
    assert!(first > take.notes[0].start - 0.03, "from {first}: {:?}", take.notes[0]);
    // Up to a period late or early after it, until the next quiet moment.
    let rest = take.notes[2].end;
    assert!(
        last < rest + 0.3 && out[take.at(rest + 0.25)..] == take.sung.samples[take.at(rest + 0.25)..],
        "to {last}, and it's quiet from {rest}"
    );
}

#[test]
fn consonants_and_breaths_are_left_alone() {
    let take = take(&PHRASE);
    let (_, out) = take.tuned(|_, _| NoteEdit {
        shift: 1.0,
        ..NoteEdit::NONE
    });
    let hiss = take.at(1.39)..take.at(1.47);
    let from = &take.sung.samples[hiss.clone()];
    // As it was, up to the few samples the voice before it ended early or
    // late by.
    let best = (-300i64..=300)
        .map(|by| {
            let there = &out[(hiss.start as i64 + by) as usize..(hiss.end as i64 + by) as usize];
            there.iter().zip(from).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max)
        })
        .fold(f32::MAX, f32::min);
    assert!(best == 0.0, "differs by {best}");
}

/// The frequencies of the peaks of the spectrum's envelope nearest the
/// formants, as a voice at a steady pitch: its harmonics' levels, joined.
fn formants(samples: &[f32], pitch: f64, size: f64) -> [f64; 3] {
    let hz = crate::to_hz(pitch);
    let level = |frequency: f64| {
        let (mut re, mut im) = (0.0, 0.0);
        for (n, x) in samples.iter().enumerate() {
            let window = 0.5 - 0.5 * (std::f64::consts::TAU * n as f64 / samples.len() as f64).cos();
            let turn = std::f64::consts::TAU * frequency * n as f64 / RATE;
            re += f64::from(*x) * window * turn.cos();
            im += f64::from(*x) * window * turn.sin();
        }
        (re * re + im * im).sqrt()
    };
    FORMANTS.map(|(formant, width)| {
        let near: Vec<f64> = (1..60)
            .map(|k| f64::from(k) * hz)
            .filter(|f| (f - formant * size).abs() < 2.5 * width.max(hz))
            .collect();
        let (sum, weight) = near
            .iter()
            .map(|f| (f, level(*f).powi(2)))
            .fold((0.0, 0.0), |(sum, weight), (f, power)| (sum + f * power, weight + power));
        sum / weight
    })
}

#[test]
fn formants_stay_put_when_the_pitch_moves_and_move_when_asked() {
    let parts = [Part::Rest { seconds: 0.2 }, hold(45.0, 1.0), Part::Rest { seconds: 0.2 }];
    let take = take(&parts);
    let steady = |samples: &[f32]| samples[take.at(0.5)..take.at(0.9)].to_vec();
    let truth = |pitch: f64, size: f64| {
        formants(
            &steady(&sing_with(&[parts[0], hold(pitch, 1.0), parts[2]], size).samples),
            pitch,
            size,
        )
    };
    for (shift, formant) in [(3.0, 0.0), (-3.0, 0.0), (0.0, 2.0), (0.0, -2.0), (2.0, -2.0)] {
        let (_, out) = take.tuned(|_, _| NoteEdit {
            shift,
            formant,
            ..NoteEdit::NONE
        });
        let size = 2f64.powf(formant / 12.0);
        let (got, want) = (formants(&steady(&out), 45.0 + shift, size), truth(45.0 + shift, size));
        for (got, want) in got.iter().zip(want) {
            assert!(
                (got / want - 1.0).abs() < 0.05,
                "pitch {shift:+}, formants {formant:+}: {got:.0} Hz, not {want:.0}"
            );
        }
    }
}

#[test]
fn drift_and_vibrato_flatten() {
    let take = take(&[
        PHRASE[0],
        Part::Sing {
            pitch: 60.2,
            vibrato: 0.5,
            drift: 0.8,
            seconds: 1.6,
        },
        PHRASE[0],
    ]);
    let (tuning, out) = take.tuned(|_, _| NoteEdit {
        shift: -0.2,
        drift: 0.0,
        vibrato: 0.0,
        ..NoteEdit::NONE
    });
    assert_eq!(tuning.notes.len(), 1);
    let heard = Heard::listen(&out, RATE);
    let steady: Vec<f64> = (60..320).map(|n| heard.pitch_at(f64::from(n) * 0.005).unwrap()).collect();
    let most = steady.iter().map(|pitch| (pitch - 60.0).abs()).fold(0.0, f64::max);
    assert!(most < 0.12, "{:.1} cents from flat", most * 100.0);
}

#[test]
fn a_note_starts_and_ends_where_its_put() {
    let take = take(&PHRASE);
    let last = take.notes[2];
    let (_, out) = take.tuned(|n, _| {
        if n == 2 {
            NoteEdit {
                start: 0.1,
                end: 0.2,
                ..NoteEdit::NONE
            }
        } else {
            NoteEdit::NONE
        }
    });
    let notes = Heard::listen(&out, RATE).notes();
    assert_eq!(notes.len(), 3, "{notes:#?}");
    assert!(
        (notes[2].start - last.start - 0.1).abs() < 0.012 && (notes[2].end - last.end - 0.2).abs() < 0.012,
        "{:?} from {last:?}",
        notes[2]
    );
    assert!((notes[2].sung - last.sung).abs() < 0.05);
    let (_, early) = take.tuned(|n, _| {
        if n == 2 {
            NoteEdit {
                start: -0.08,
                end: -0.2,
                ..NoteEdit::NONE
            }
        } else {
            NoteEdit::NONE
        }
    });
    let notes = Heard::listen(&early, RATE).notes();
    assert!(
        (notes[2].start - last.start + 0.08).abs() < 0.012 && (notes[2].end - last.end + 0.2).abs() < 0.012,
        "{:?} from {last:?}",
        notes[2]
    );
}

#[test]
fn a_notes_gain_is_its_own() {
    let take = take(&PHRASE);
    let (_, out) = take.tuned(|n, _| {
        if n == 0 {
            NoteEdit {
                gain: -6.0,
                ..NoteEdit::NONE
            }
        } else {
            NoteEdit::NONE
        }
    });
    let (a, b) = (take.at(0.4), take.at(0.6));
    assert!(
        out[a..b]
            .iter()
            .zip(&take.sung.samples[a..b])
            .all(|(out, was)| (out - was * 0.501_187).abs() < 1e-4)
    );
    assert!(out[take.at(1.6)..] == take.sung.samples[take.at(1.6)..]);
}

#[test]
fn any_block_and_any_part_of_the_recording_play_the_same() {
    let take = take(&PHRASE);
    let (tuning, whole) = take.tuned(|n, _| NoteEdit {
        shift: 0.4,
        formant: 1.0,
        start: 0.02 * n as f64,
        end: 0.03 * n as f64,
        gain: 2.0,
        ..NoteEdit::NONE
    });
    let plan = Plan::new(&take.heard, &tuning);
    for block in [1usize, 64, 511, 4096] {
        for from in [(0.2 * RATE) as usize, 40_001, 70_000] {
            let mut out = vec![0.0f32; block];
            let mut lowest = i64::MAX;
            plan.render(from as i64, &mut out, &mut [0.0; 9000], |at, into| {
                lowest = lowest.min(at);
                read_from(&take.sung.samples, at, into);
            });
            assert!(
                plan.first_read(from as i64) - lowest <= 1200,
                "says it reads from {}, and does from {lowest}",
                plan.first_read(from as i64)
            );
            assert!(out == whole[from..from + block], "{block} from {from}");
        }
    }
}

/// A player starting just before a note moved in time reads on from where the
/// note was sung, if that's not far; and one playing backwards the same.
#[test]
fn whats_read_first_is_enough_for_a_moved_note_just_ahead() {
    let take = take(&PHRASE);
    for (moved, far) in [(0.05, false), (-0.05, false), (0.3, true), (-0.3, true)] {
        let (tuning, whole) = take.tuned(|_, _| NoteEdit {
            start: moved,
            end: moved,
            ..NoteEdit::NONE
        });
        let plan = Plan::new(&take.heard, &tuning);
        let (mut reads_back, mut reads_on) = (0, 0);
        for at in (6_000..whole.len() as i64 - 6_000).step_by(500) {
            let (mut lowest, mut highest) = (i64::MAX, i64::MIN);
            plan.render(at, &mut [0.0; 5_900], &mut [0.0; 9000], |at, _| lowest = lowest.min(at));
            plan.render(at - 5_899, &mut [0.0; 5_900], &mut [0.0; 9000], |at, into| {
                highest = highest.max(at + into.len() as i64 - 1);
            });
            let (first, last) = (plan.first_read(at), plan.last_read(at));
            let mut now = None;
            plan.render(at, &mut [0.0], &mut [0.0; 9000], |at, _| {
                now = Some(now.map_or(at, |now: i64| now.min(at)))
            });
            let now = now.expect("something plays");
            assert!(
                now.min(at) - first <= 7_500 && last - now.max(at) <= 7_500,
                "{moved}: {first} to {last} for {at}, which reads {now}"
            );
            if !far {
                assert!(first <= lowest, "{moved}: from {at} it reads {lowest}, not {first}");
                assert!(last >= highest, "{moved}: down from {at} it reads {highest}, not {last}");
            }
            reads_back = reads_back.max(at - first);
            reads_on = reads_on.max(last - at);
        }
        if !far {
            let (most, other) = if moved > 0.0 {
                (reads_back, reads_on)
            } else {
                (reads_on, reads_back)
            };
            assert!(most >= 2_000 && other < 2_000, "{moved}: {reads_back} back, {reads_on} on");
        }
    }
}

#[test]
fn two_notes_meet_without_a_click() {
    let take = take(&PHRASE);
    let (_, out) = take.tuned(|n, _| NoteEdit {
        shift: [0.7, -0.5, 0.2][n],
        ..NoteEdit::NONE
    });
    let steepest = |samples: &[f32]| samples.windows(2).map(|pair| (pair[1] - pair[0]).abs()).fold(0.0f32, f32::max);
    assert!(
        steepest(&out) < steepest(&take.sung.samples) * 1.25,
        "{} from {}",
        steepest(&out),
        steepest(&take.sung.samples)
    );
}
