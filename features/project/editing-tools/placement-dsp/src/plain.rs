//! Nothing here knows a drum: two tracks of a plain click, named for
//! nothing, labelled `Click A`, edited and rendered as a phase group.

use crate::{HitMove, HybridPolicy, RecordedHit, plan_hybrid, render::render_group};

const RATE: u32 = 48_000;

/// A click every 0.25 s from 0.25 s, on two tracks (interleaved), the
/// second at half level: one sample of 1.0 (0.5), silence between.
fn clicks(seconds: f64) -> Vec<f32> {
    let frames = (seconds * f64::from(RATE)) as usize;
    let mut out = vec![0.0_f32; frames * 2];
    let every = RATE as usize / 4;
    for frame in (every..frames).step_by(every) {
        out[frame * 2] = 1.0;
        out[frame * 2 + 1] = 0.5;
    }
    out
}

fn events(label: &str) -> Vec<RecordedHit> {
    (1..=7)
        .map(|n| RecordedHit {
            id: format!("e{n}"),
            class: label.to_owned(),
            at: 0.25 * f64::from(n),
            peak_db: 0.0,
            ghost: false,
        })
        .collect()
}

#[test]
fn two_plain_click_tracks_move_together_and_their_labels_mean_nothing() {
    let moves = [HitMove {
        id: "e4".into(),
        target_time: 0.98,
        mode: crate::HitEditMode::Auto,
    }];
    let plan = plan_hybrid(&events("Click A"), &moves, (0.0, 2.0), HybridPolicy::default());
    // The same plan whatever the events are called.
    assert_eq!(plan, plan_hybrid(&events("Kick"), &moves, (0.0, 2.0), HybridPolicy::default()));
    assert_eq!(plan.audit.unclosed_gaps, 0, "{plan:?}");

    let rendered = render_group(&plan, &clicks(2.0), 2, RATE).expect("renders");
    let peak = |channel: usize, from: f64, to: f64| {
        let (a, b) = ((from * f64::from(RATE)) as usize, (to * f64::from(RATE)) as usize);
        (a..b)
            .max_by(|x, y| rendered[x * 2 + channel].abs().total_cmp(&rendered[y * 2 + channel].abs()))
            .expect("frames")
    };
    // The moved click plays 20 ms early on both tracks, in phase.
    let (left, right) = (peak(0, 0.9, 1.1), peak(1, 0.9, 1.1));
    assert_eq!(left, right, "the two tracks moved as one");
    assert!(((left as f64 / f64::from(RATE)) - 0.98).abs() < 0.001, "at {left}");
}
