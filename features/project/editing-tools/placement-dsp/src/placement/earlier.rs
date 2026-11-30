//! The tests of the earlier placement (`editing/src/placement.rs`, restored
//! from `b79cf3475^`), run against today's: the rules it still keeps pass
//! as they were; any the gap fill (`daw.edit` 0.3) changed on purpose is
//! ignored with why, never deleted.

use super::*;

const CUT: Cut = Cut {
    lead: 0.005,
    guard: 0.015,
};

/// A hit every `gap` seconds from 1 s, each shifted as given.
fn every(gap: f64, shifts: &[f64]) -> Vec<Hit> {
    shifts
        .iter()
        .enumerate()
        .map(|(i, &shift)| Hit {
            at: 1.0 + gap * i as f64,
            shift,
        })
        .collect()
}

/// Eighth notes at 120 bpm: a hit every 0.25 s.
fn eighths(shifts: &[f64]) -> Vec<Hit> {
    every(0.25, shifts)
}

fn natural(pieces: &[Piece]) -> bool {
    pieces.iter().all(|p| p.drawn_to.is_none())
}

#[test]
fn nothing_moved_is_the_recording_uncut() {
    let pieces = place(&eighths(&[0.0; 8]), (0.0, 4.0), CUT);
    assert_eq!(
        pieces,
        [Piece {
            start: 0.0,
            end: 4.0,
            shift: 0.0,
            drawn_to: None,
            drawn_from: None,
            crossfade: None,
        }]
    );
}

#[test]
fn a_hit_moved_and_moved_back_is_the_recording_again() {
    let mut shifts = [0.0; 8];
    shifts[3] = 0.25;
    let moved = place(&eighths(&shifts), (0.0, 4.0), CUT);
    assert!(moved.len() > 1, "a moved hit is cut out: {moved:?}");
    shifts[3] = 0.0;
    let back = place(&eighths(&shifts), (0.0, 4.0), CUT);
    assert_eq!(back, place(&eighths(&[0.0; 8]), (0.0, 4.0), CUT));
}

#[test]
#[ignore = "superseded by daw.edit 0.3 (daw-edit/src/lib.rs VERSION doc, 6985ad98f): pieces now overlap by their seam crossfade (Piece::crossfade, 4-10 ms) instead of butting end to start, so this exact-butt check (assert_gapless) no longer holds; the no-silence rule is checked by tests.rs `sound`"]
fn a_hit_moved_later_by_less_than_its_gap_needs_no_stretch() {
    let mut shifts = [0.0; 8];
    shifts[3] = 0.2;
    let pieces = place(&eighths(&shifts), (0.0, 4.0), CUT);
    assert!(natural(&pieces), "{pieces:?}");
    assert_gapless(&pieces);
}

#[test]
#[ignore = "superseded by daw.edit 0.3 (daw-edit/src/lib.rs VERSION doc, 6985ad98f): pieces now overlap by their seam crossfade (Piece::crossfade, 4-10 ms) instead of butting end to start, so this exact-butt check (assert_gapless) no longer holds; the no-silence rule is checked by tests.rs `sound`"]
fn a_snare_moved_an_eighth_later_between_quarter_notes_plays_natural_audio() {
    // Quarter notes; the snare on the fourth sent an eighth later.
    // The piece before runs on through its decay, the snare's reaches
    // back into its own lead-in, and between them they cover the gap.
    let mut shifts = [0.0; 8];
    shifts[3] = 0.25;
    let pieces = place(&every(0.5, &shifts), (0.0, 6.0), CUT);
    assert!(natural(&pieces), "{pieces:?}");
    assert_eq!(pieces.len(), 3, "cut out, nothing else: {pieces:?}");
    assert_gapless(&pieces);
}

#[test]
#[ignore = "superseded by daw.edit 0.3 (daw-edit/src/lib.rs VERSION doc, 6985ad98f): pieces now overlap by their seam crossfade (Piece::crossfade, 4-10 ms) instead of butting end to start, so this exact-butt check (assert_gapless) no longer holds; the no-silence rule is checked by tests.rs `sound`"]
fn a_hit_moved_almost_onto_the_next_is_drawn_out_only_over_what_is_left() {
    // Sent later by nearly all of its gap to the next hit: more than
    // the recording either side of the hole it leaves can cover.
    let mut shifts = [0.0; 8];
    shifts[3] = 0.49;
    let pieces = place(&every(0.5, &shifts), (0.0, 6.0), CUT);
    let drawn: Vec<&Piece> = pieces.iter().filter(|p| p.drawn_to.is_some()).collect();
    assert_eq!(drawn.len(), 1, "one decay drawn out: {pieces:?}");
    let drawn_over = drawn[0].reach() - drawn[0].end;
    assert!(
        drawn_over < 0.02,
        "drawn out over the leftover only, {drawn_over} s: {pieces:?}"
    );
    assert_gapless(&pieces);
}

#[test]
#[ignore = "superseded by daw.edit 0.3 (daw-edit/src/lib.rs VERSION doc, 6985ad98f): pieces now overlap by their seam crossfade (Piece::crossfade, 4-10 ms) instead of butting end to start, so this exact-butt check (assert_gapless) no longer holds; the no-silence rule is checked by tests.rs `sound`"]
fn a_snare_moved_past_the_hits_after_it_plays_there_and_back_is_uncut() {
    // Eighths; the snare on the fourth sent 0.55 s later, past two
    // hits: it plays there, every other hit plays where it did, and
    // the hole it left is filled by the decay before and the reach
    // back after, drawn out over no more than what is left.
    let mut shifts = [0.0; 10];
    shifts[3] = 0.55;
    let hits = eighths(&shifts);
    let pieces = place(&hits, (0.0, 5.0), CUT);
    assert_gapless(&pieces);
    for hit in &hits {
        let plays = hit.at + hit.shift;
        let piece = pieces
            .iter()
            .find(|p| p.start <= plays && plays < p.end)
            .unwrap_or_else(|| panic!("{hit:?} plays nowhere: {pieces:?}"));
        assert!(
            (piece.shift - hit.shift).abs() < 1e-9,
            "{hit:?} played by {piece:?}"
        );
    }
    let drawn: f64 = pieces.iter().map(|p| p.reach() - p.end).sum();
    assert!(drawn < 0.03, "drawn out over {drawn} s: {pieces:?}");
    shifts[3] = 0.0;
    assert_eq!(
        place(&eighths(&shifts), (0.0, 5.0), CUT).len(),
        1,
        "moved back: the recording, uncut"
    );
}

#[test]
fn a_span_never_plays_the_attack_just_outside_it() {
    // A span re-placed inside a longer edit, its last hit sent earlier:
    // the last piece would run on to the span's end over the next
    // recorded attack (outside the span); it stops before it.
    let hits = [
        Hit {
            at: 1.0,
            shift: 0.0,
        },
        Hit {
            at: 1.25,
            shift: -0.06,
        },
    ];
    let next = 1.5;
    let pieces = place_within(&hits, (0.9, 1.5), CUT, (None, Some(next)));
    let last = pieces.last().expect("a piece");
    let plays_to = last.end - last.shift;
    assert!(plays_to <= next - CUT.lead + 1e-9, "{pieces:?}");
    assert_eq!(last.reach(), 1.5, "drawn out to the span's end: {pieces:?}");
}

#[test]
#[ignore = "superseded by daw.edit 0.3 (daw-edit/src/lib.rs VERSION doc, 6985ad98f): the piece after a seam reaches back by the crossfade (Piece::crossfade, 4 ms) before its lead, so it starts 4 ms before `at + shift - lead`; tests.rs checks the lead and crossfade together"]
fn a_hit_moved_earlier_starts_at_its_lead() {
    let mut shifts = [0.0; 8];
    shifts[3] = -0.02;
    let pieces = place(&eighths(&shifts), (0.0, 4.0), CUT);
    let snare = pieces
        .iter()
        .find(|p| (p.shift + 0.02).abs() < 1e-9)
        .expect("the moved hit's piece");
    assert!(
        (snare.start - (1.75 - 0.02 - CUT.lead)).abs() < 1e-9,
        "{pieces:?}"
    );
    assert!(natural(&pieces));
    assert_gapless(&pieces);
}

#[test]
fn a_piece_never_plays_the_hit_before_it_twice() {
    let mut shifts = [0.0; 8];
    shifts[3] = 0.2;
    for piece in place(&eighths(&shifts), (0.0, 4.0), CUT) {
        let from = piece.start - piece.shift;
        for hit in eighths(&[0.0; 8]) {
            let played_at = hit.at + piece.shift;
            let in_piece = played_at > piece.start && played_at < piece.end;
            // A hit inside a piece is that piece's own (its shift is
            // the hit's); a reach-back stops past the hit before.
            assert!(
                !in_piece || hit.at - from >= -1e-9,
                "{piece:?} replays {hit:?}"
            );
        }
    }
}

fn assert_gapless(pieces: &[Piece]) {
    for pair in pieces.windows(2) {
        assert!(
            (pair[0].reach() - pair[1].start).abs() < 1e-9,
            "a gap or overlap: {pieces:?}"
        );
    }
}
