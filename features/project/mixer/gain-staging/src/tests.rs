use alloc::vec;

use super::*;

fn heard(track: u64, integrated_lufs: f64, true_peak_dbtp: f64, set_db: f64) -> Heard {
    Heard {
        track: TrackId(track),
        integrated_lufs,
        short_term_max_lufs: integrated_lufs,
        true_peak_dbtp,
        set_db,
        received: false,
        nested: false,
    }
}

fn by(moves: &[Move]) -> Vec<(f64, Option<Held>)> {
    moves.iter().map(|each| (each.by_db, each.held)).collect()
}

#[test]
fn each_track_goes_to_the_target_from_where_its_control_stands() {
    let staged = moves(
        &[heard(1, -30.0, -20.0, 1.0), heard(2, -15.0, -2.0, 0.0)],
        Target::default(),
        Where::Trim,
        false,
    );
    assert_eq!(by(&staged), [(7.0, None), (-8.0, None)]);
    assert_eq!((staged[0].to_db, staged[1].to_db), (8.0, -8.0));
}

#[test]
fn a_peak_the_range_or_silence_holds_a_track_back() {
    let staged = moves(
        &[
            heard(1, -30.0, -10.0, 0.0),
            heard(2, -60.0, -50.0, 0.0),
            heard(3, -144.0, -144.0, 3.0),
            heard(4, -30.0, -1.0, 0.0),
        ],
        Target::default(),
        Where::Trim,
        false,
    );
    assert_eq!(
        by(&staged),
        [
            (4.0, Some(Held::Peak)),
            (24.0, Some(Held::Range)),
            (0.0, Some(Held::Silent)),
            (0.0, Some(Held::Peak))
        ]
    );
}

#[test]
fn together_they_keep_their_balance() {
    let staged = moves(
        &[
            heard(1, -30.0, -20.0, 0.0),
            heard(2, -26.0, -20.0, 0.0),
            heard(3, -144.0, -144.0, 0.0),
        ],
        Target::default(),
        Where::Fader,
        true,
    );
    assert_eq!(
        by(&staged),
        [(3.0, None), (3.0, None), (0.0, Some(Held::Silent))],
        "the loudest reaches it"
    );
}

/// A drum bus under a trim: its trim is on none of what it plays. Its fader is.
#[test]
fn a_track_that_plays_what_it_is_sent_is_staged_by_its_fader_alone() {
    let bus = Heard {
        received: true,
        ..heard(1, -30.0, -20.0, 0.0)
    };
    let own = heard(2, -26.0, -20.0, 0.0);
    let staged = |heard: &[Heard], control, together| moves(heard, Target::default(), control, together);
    assert_eq!(
        by(&staged(&[bus, own], Where::Trim, false)),
        [(0.0, Some(Held::Received)), (3.0, None)]
    );
    assert_eq!(
        by(&staged(&[bus, own], Where::Trim, true)),
        [(0.0, Some(Held::Received)), (3.0, None)],
        "it holds no other back"
    );
    assert_eq!(by(&staged(&[bus], Where::Fader, false)), [(7.0, None)]);
    let of = |moves| Staged {
        control: Where::Trim,
        target: Target::default(),
        moves,
        done: true,
    };
    assert!(of(staged(&[bus], Where::Trim, false)).none_in_reach());
    assert!(!of(staged(&[bus, own], Where::Trim, false)).none_in_reach());
}

/// A folder asked for with its tracks: moved once, not by both faders.
#[test]
fn what_another_asked_for_moves_isnt_moved_twice() {
    let inside = Heard {
        nested: true,
        ..heard(1, -20.0, -10.0, 0.0)
    };
    let staged = moves(&[inside, heard(2, -26.0, -20.0, 0.0)], Target::default(), Where::Fader, true);
    assert_eq!(
        by(&staged),
        [(0.0, Some(Held::Nested)), (3.0, None)],
        "nor does it hold the folder back"
    );
}

#[test]
fn what_cannot_be_staged_is_refused_first() {
    let ask = MatchLoudness {
        tracks: [TrackId(1)].into(),
        span: None,
        target: Target::default(),
        control: Where::Trim,
        together: false,
        dry_run: false,
    };
    assert_eq!(ask.check(), Ok(()));
    assert_eq!(
        MatchLoudness {
            tracks: BTreeSet::new(),
            ..ask.clone()
        }
        .check(),
        Err(Refused::NoTracks)
    );
    assert_eq!(
        MatchLoudness {
            span: Some(Span { from: 4.0, to: 4.0 }),
            ..ask.clone()
        }
        .check(),
        Err(Refused::EmptySpan)
    );
    assert_eq!(
        MatchLoudness {
            target: Target {
                lufs: 3.0,
                ..Target::default()
            },
            ..ask
        }
        .check(),
        Err(Refused::NoSuchLevel)
    );
}

#[test]
fn a_staging_that_moved_nothing_says_the_peak_that_held_it() {
    let moved = |by_db, held, true_peak_dbtp| Move {
        track: TrackId(1),
        integrated_lufs: -23.8,
        short_term_max_lufs: -23.8,
        true_peak_dbtp,
        to_db: by_db,
        by_db,
        held,
    };
    let staged = |moves| Staged {
        control: Where::Trim,
        target: Target::default(),
        moves,
        done: false,
    };
    let held = |peak| moved(0.0, Some(Held::Peak), peak);
    assert_eq!(staged(vec![held(-2.8), held(-4.0)]).peak_that_held_all(), Some(-2.8));
    assert_eq!(staged(vec![held(-2.8), moved(1.3, None, -9.0)]).peak_that_held_all(), None);
    assert_eq!(staged(vec![]).peak_that_held_all(), None);
}
