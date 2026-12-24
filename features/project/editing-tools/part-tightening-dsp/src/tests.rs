use super::*;

const RATE: f64 = 48_000.0;

fn note(at: f64) -> Note {
    Note { at, strength: 0.8 }
}

fn notes(at: &[f64]) -> Vec<Note> {
    at.iter().copied().map(note).collect()
}

fn to(moves: &[Move]) -> Vec<f64> {
    moves.iter().map(|m| (m.to * 1e4).round() / 1e4).collect()
}

fn hit_plan(played: &[f64], hits: &[f64]) -> Vec<Move> {
    against_hits(&notes(played), &notes(hits), None, &Settings::default())
}

fn moved(pairs: &[(f64, f64)]) -> Vec<Move> {
    pairs
        .iter()
        .map(|&(from, to)| Move {
            from,
            to,
            against: Some(to),
            sure: 1.0,
        })
        .collect()
}

/// The cut 3 ms before, whatever the sound.
fn sliced(pairs: &[(f64, f64)], span: (f64, f64)) -> Vec<Piece> {
    pieces(&moved(pairs), span, &|_, to| to - 0.001, &Settings::default())
}

#[track_caller]
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} is not {b}");
}

// Against the drums.

#[test]
fn a_note_follows_the_hit_near_it() {
    let moves = hit_plan(&[1.02, 1.47], &[1.0, 1.5]);
    assert_eq!(to(&moves), [1.0, 1.5]);
    assert_eq!(moves[0].against, Some(1.0));
    assert!(moves.iter().all(|m| m.sure > 0.5));
}

#[test]
fn a_hit_past_the_window_is_not_followed() {
    let moves = hit_plan(&[1.0], &[1.09]);
    assert_eq!((moves[0].to, moves[0].against), (1.0, None));
}

#[test]
fn a_note_that_is_close_enough_stays() {
    let moves = hit_plan(&[1.003], &[1.0]);
    assert_eq!((moves[0].to, moves[0].against), (1.003, Some(1.0)));
}

#[test]
fn half_the_strength_is_half_the_way() {
    let half = Settings {
        strength: 0.5,
        ..Settings::default()
    };
    let moves = against_hits(&notes(&[1.02]), &notes(&[1.0]), None, &half);
    assert_eq!(to(&moves), [1.01]);
}

#[test]
fn a_note_without_a_hit_keeps_its_place_between_its_neighbours() {
    // The outer two go 20 ms and 40 ms earlier; the one half way, 30.
    let moves = hit_plan(&[1.02, 1.23, 1.44], &[1.0, 1.4]);
    assert_eq!(to(&moves), [1.0, 1.2, 1.4]);
    assert_eq!(moves[1].against, None);
    // One outside moves as its neighbour does.
    assert_eq!(to(&hit_plan(&[1.02, 1.32], &[1.0])), [1.0, 1.3]);
}

#[test]
fn another_phrase_teaches_a_note_nothing() {
    assert_eq!(to(&hit_plan(&[1.02, 4.0], &[1.0])), [1.0, 4.0]);
}

#[test]
fn a_note_without_a_hit_follows_the_grid_if_there_is_one() {
    let grid = [1.0, 1.125, 1.25];
    let moves = against_hits(&notes(&[1.02, 1.14, 1.27]), &notes(&[1.005]), Some(&grid), &Settings::default());
    assert_eq!(to(&moves), [1.005, 1.125, 1.25]);
    assert_eq!(moves[1].against, Some(1.125));
}

#[test]
fn a_hit_on_another_grid_line_is_not_the_notes() {
    // An off-beat 70 ms before a kick, on its own line but for 5 ms.
    let grid = [1.0, 1.075, 1.15];
    let moves = against_hits(&notes(&[1.08]), &notes(&[1.15]), Some(&grid), &Settings::default());
    assert_eq!(to(&moves), [1.075]);
}

#[test]
fn no_two_notes_take_the_same_hit() {
    let moves = hit_plan(&[1.0, 1.06], &[1.02]);
    let followed = moves.iter().filter(|m| m.against.is_some()).count();
    assert_eq!(followed, 1);
    assert_eq!(moves[0].against, Some(1.02));
    assert!(moves[1].to - moves[0].to >= 0.04 - 1e-9);
}

#[test]
fn the_nearest_hits_win_over_more_matches() {
    let moves = hit_plan(&[1.0, 1.07], &[0.93, 1.0]);
    assert_eq!(moves[0].against, Some(1.0));
    assert_eq!(moves[1].against, None);
}

#[test]
fn a_grace_note_stays_with_its_note() {
    let played = [Note { at: 0.99, strength: 0.2 }, note(1.02)];
    let moves = against_hits(&played, &notes(&[1.0]), None, &Settings::default());
    assert_eq!(to(&moves), [0.97, 1.0]);
}

#[test]
fn a_flam_on_the_drum_is_one_hit_at_its_loud_stroke() {
    let hits = [Note { at: 0.975, strength: 0.3 }, Note { at: 1.0, strength: 1.0 }];
    let moves = against_hits(&notes(&[0.98]), &hits, None, &Settings::default());
    assert_eq!(moves[0].against, Some(1.0));
}

#[test]
fn order_is_kept_and_notes_never_meet_whatever_is_played() {
    // Pseudo-random parts, some much denser than the drums.
    let mut seed = 7_u64;
    let mut random = || {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 40) as f64 / (1_u64 << 24) as f64
    };
    for round in 0..200 {
        let mut line = |step: f64| {
            let mut at = 0.0;
            (0..60)
                .map(|_| {
                    at += 0.004 + step * random();
                    Note { at, strength: random() }
                })
                .collect::<Vec<_>>()
        };
        let (played, hits) = (line(0.15), line(0.25));
        let strength = if round % 2 == 0 { 1.0 } else { 0.6 };
        let settings = Settings {
            strength,
            ..Settings::default()
        };
        let grid: Vec<f64> = (0..100).map(|i| f64::from(i) * 0.1).collect();
        let moves = against_hits(&played, &hits, (round % 3 == 0).then_some(&grid[..]), &settings);
        assert_eq!(moves.len(), played.len());
        for (a, b) in moves.iter().zip(&moves[1..]) {
            assert!(b.to - a.to >= (b.from - a.from).min(0.04) - 1e-9, "{a:?} {b:?}");
        }
        assert!(
            moves
                .iter()
                .all(|m| m.shift().abs() <= settings.window + 1e-9 && (0.0..=1.0).contains(&m.sure))
        );

        // And whatever the moves are, the slices and the markers keep their promises.
        let span = (0.0, 12.0);
        let cut = pieces(&moves, span, &|a, b| (a + b) / 2.0, &settings);
        for p in &cut {
            assert!(p.from.1 > p.from.0, "{p:?}");
            near(p.from.1 - p.from.0, p.to.1 - p.to.0);
            assert!(p.fade_in + p.fade_out <= p.to.1 - p.to.0 + 1e-9, "{p:?}");
        }
        for (a, b) in cut.iter().zip(&cut[1..]) {
            assert!(b.to.0 > a.to.0 && b.to.1 > a.to.1, "{a:?} {b:?}");
        }
        speeds_hold(&markers(&moves, span, &settings), span);
    }
}

#[test]
fn nothing_played_is_nothing_to_do() {
    assert!(hit_plan(&[], &[1.0]).is_empty());
    assert_eq!(to(&hit_plan(&[1.0], &[])), [1.0]);
    assert!(against_lead(&[], &[], RATE, &[], &Settings::default()).is_empty());
    assert_eq!(against_lead(&[], &[], RATE, &notes(&[1.0]), &Settings::default())[0].to, 1.0);
}

// Against the lead.

/// Words: a burst of breath, then a sung vowel of another height each, `long`
/// seconds. `voice` makes two takes different sounds.
fn sung(starts: &[f64], long: f64, voice: f64, length: f64) -> Vec<f32> {
    let mut out = vec![0.0_f32; (length * RATE) as usize];
    let mut noise = 1_u32;
    for (k, &start) in starts.iter().enumerate() {
        let first = (start * RATE) as usize;
        let hertz = [180.0, 240.0, 210.0, 270.0][k % 4] * voice;
        for i in 0..(long * RATE) as usize {
            let t = i as f64 / RATE;
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let hiss = (f64::from(noise) / f64::from(u32::MAX) - 0.5) * 0.3 * (-t / 0.02).exp();
            let swell = (t / 0.015).min(1.0) * ((long - t) / 0.02).min(1.0);
            let vowel: f64 = (1..6)
                .map(|h| (std::f64::consts::TAU * hertz * f64::from(h) * t).sin() / f64::from(h))
                .sum();
            if let Some(s) = out.get_mut(first + i) {
                *s += (hiss + 0.25 * swell * vowel) as f32;
            }
        }
    }
    out
}

const LEAD: [f64; 6] = [0.5, 1.0, 1.4, 2.1, 2.6, 3.1];
const DOUBLE: [f64; 6] = [0.53, 0.98, 1.44, 2.12, 2.56, 3.13];

#[test]
fn a_double_lands_on_its_lead_at_every_word() {
    let (lead, double) = (sung(&LEAD, 0.25, 1.0, 4.0), sung(&DOUBLE, 0.25, 1.03, 4.0));
    let moves = against_lead(&double, &lead, RATE, &notes(&DOUBLE), &Settings::default());
    for (from, wanted) in DOUBLE.iter().zip(LEAD) {
        let m = moves.iter().find(|m| m.from == *from).unwrap();
        assert!((m.to - wanted).abs() < 0.005, "{m:?} wanted {wanted}");
        assert!(m.sure > 0.5, "{m:?}");
    }
}

#[test]
fn a_word_that_is_held_too_long_ends_with_the_lead() {
    let (lead, double) = (sung(&LEAD, 0.25, 1.0, 4.0), sung(&DOUBLE, 0.29, 1.0, 4.0));
    let moves = against_lead(&double, &lead, RATE, &notes(&DOUBLE), &Settings::default());
    assert_eq!(moves.len(), 12);
    for (pair, start) in moves.chunks(2).zip(LEAD) {
        assert!((pair[1].from - pair[0].from - 0.29).abs() < 0.015, "{pair:?}");
        assert!((pair[1].to - start - 0.25).abs() < 0.015, "{pair:?}");
    }
}

#[test]
fn a_word_the_lead_does_not_sing_follows_nothing() {
    let mut without = LEAD.to_vec();
    without.remove(3);
    let (lead, double) = (sung(&without, 0.25, 1.0, 4.0), sung(&DOUBLE, 0.25, 1.0, 4.0));
    let moves = against_lead(&double, &lead, RATE, &notes(&DOUBLE), &Settings::default());
    let alone = moves.iter().find(|m| m.from == DOUBLE[3]).unwrap();
    assert_eq!(alone.against, None);
}

// Slices.

#[test]
fn notes_that_stay_are_one_untouched_piece() {
    let cut = sliced(&[(1.0, 1.0), (2.0, 2.0)], (0.0, 3.0));
    assert_eq!(
        cut,
        [Piece {
            from: (0.0, 3.0),
            to: (0.0, 3.0),
            fade_in: 0.0,
            fade_out: 0.0
        }]
    );
}

#[test]
fn notes_that_move_alike_are_one_piece() {
    assert_eq!(sliced(&[(1.0, 0.98), (1.5, 1.48), (2.0, 2.0)], (0.0, 3.0)).len(), 3);
}

#[test]
fn the_cut_is_just_before_the_attack_and_the_fade_before_the_cut() {
    let cut = sliced(&[(1.0, 0.98)], (0.0, 2.0));
    let (a, b) = (cut[0], cut[1]);
    // The note is 20 ms earlier, the end of what is before it trimmed.
    near(a.to.1, 0.977);
    near(a.from.1, 0.977);
    near(b.from.0, 0.997 - b.fade_in);
    near(b.to.0 - b.from.0, -0.02);
    near(a.to.1 - b.to.0, b.fade_in);
    near(a.fade_out, b.fade_in);
    assert!((0.002..=0.010).contains(&b.fade_in));
}

#[test]
fn a_hole_is_filled_with_the_tail_of_the_note_before() {
    let cut = sliced(&[(1.0, 1.0), (1.5, 1.53)], (0.0, 2.0));
    let (a, b) = (cut[0], cut[1]);
    // They overlap, so nothing is silent, and the first never reaches the second's attack.
    near(a.to.1 - b.to.0, a.fade_out);
    assert!(a.from.1 <= 1.498);
    // What is heard twice is tail, not the first note's attack.
    assert!(b.from.0 > 1.01 && b.from.0 < 1.47);
    near(b.to.0 - b.from.0, 0.03);
}

#[test]
fn a_hole_is_joined_where_the_tail_is_quietest() {
    let quiet = |from: f64, to: f64| 1.3_f64.clamp(from, to);
    let cut = pieces(&moved(&[(1.0, 1.0), (1.5, 1.53)]), (0.0, 2.0), &quiet, &Settings::default());
    near(cut[0].from.1, 1.3);
}

#[test]
fn a_last_note_that_goes_later_does_not_run_past_the_span() {
    let cut = sliced(&[(1.0, 1.03)], (0.0, 2.0));
    near(cut.last().unwrap().to.1, 2.0);
}

#[test]
fn a_note_at_the_very_start_moves_with_no_fade_over_it() {
    let cut = sliced(&[(1.0, 0.98)], (1.0, 2.0));
    assert_eq!(cut.len(), 1);
    near(cut[0].to.0, 0.98);
    near(cut[0].fade_in, 0.0);
}

#[test]
fn no_fade_lies_over_an_attack() {
    let pairs = [(1.0, 0.99), (1.06, 1.08), (1.12, 1.11), (1.2, 1.24), (1.3, 1.28)];
    let cut = sliced(&pairs, (0.0, 2.0));
    assert_eq!(cut.len(), 6);
    for p in &cut {
        for &(from, _) in &pairs {
            let attack = (from, from + 0.010);
            for fade in [(p.from.0, p.from.0 + p.fade_in), (p.from.1 - p.fade_out, p.from.1)] {
                assert!(fade.1 <= attack.0 + 1e-9 || fade.0 >= attack.1 - 1e-9, "{p:?} over {attack:?}");
            }
        }
    }
}

// Stretch markers.

fn speeds_hold(found: &[Marker], span: (f64, f64)) {
    assert_eq!((found[0].position, found[0].source), (span.0, span.0));
    let last = found[found.len() - 1];
    assert_eq!((last.position, last.source), (span.1, span.1));
    for (a, b) in found.iter().zip(&found[1..]) {
        assert!(b.source > a.source && b.position > a.position);
        let speed = (b.source - a.source) / (b.position - a.position);
        assert!((0.7 - 1e-6..=1.4 + 1e-6).contains(&speed), "{speed} between {a:?} and {b:?}");
    }
}

#[test]
fn markers_put_each_note_where_it_goes() {
    let found = markers(&moved(&[(1.0, 1.03), (2.0, 1.96)]), (0.0, 3.0), &Settings::default());
    speeds_hold(&found, (0.0, 3.0));
    near(found[1].position, 1.03);
    near(found[2].position, 1.96);
}

#[test]
fn too_fast_a_stretch_is_shared_by_the_notes_on_both_sides() {
    // 100 ms squeezed into 40.
    let found = markers(&moved(&[(1.0, 1.03), (1.1, 1.07)]), (0.0, 3.0), &Settings::default());
    speeds_hold(&found, (0.0, 3.0));
    near(found[2].position - found[1].position, 0.1 / 1.4);
    near((found[1].position + found[2].position) / 2.0, 1.05);
}

#[test]
fn of_two_notes_too_close_the_surest_has_the_marker() {
    let mut moves = moved(&[(1.0, 1.02), (1.02, 1.04)]);
    moves[0].sure = 0.3;
    let found = markers(&moves, (0.0, 2.0), &Settings::default());
    assert_eq!(found.len(), 3);
    assert_eq!(found[1].source, 1.02);
}

// The preview.

#[test]
fn tightness_is_the_distance_before_and_after() {
    let moves = [
        Move {
            from: 1.02,
            to: 1.0,
            against: Some(1.0),
            sure: 0.9,
        },
        Move {
            from: 1.51,
            to: 1.505,
            against: Some(1.5),
            sure: 0.4,
        },
        Move {
            from: 2.0,
            to: 2.0,
            against: None,
            sure: 0.8,
        },
    ];
    let t = tightness(&moves);
    assert_eq!((t.notes, t.moved), (3, 2));
    near(t.before_ms, 15.0);
    near(t.after_ms, 2.5);
    near(t.worst_ms, 5.0);
    assert_eq!(t.unsure, [moves[1]]);
    assert_eq!(tightness(&[]), Tightness::default());
}
