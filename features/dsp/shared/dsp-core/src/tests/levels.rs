use crate::levels::{Levels, SILENT_DB, Shown, Side, WATCH_FRAMES};

#[test]
fn an_effect_is_measured_only_while_someone_reads() {
    let levels = Levels::default();
    assert!(!levels.watched());
    let _ = levels.take();
    assert!(levels.watched());
    levels.passed(WATCH_FRAMES as usize - 1);
    assert!(levels.watched());
    levels.passed(512);
    assert!(!levels.watched());
}

#[test]
fn a_read_has_the_loudest_sample_since_the_last() {
    let levels = Levels::default();
    levels.hear(Side::In, 0, &[0.1, -0.5, 0.2]);
    levels.hear(Side::In, 0, &[0.3, f32::NAN]);
    levels.hear(Side::Out, 1, &[0.25]);
    // A channel past the pair is nobody's.
    levels.hear(Side::Out, 2, &[1.0]);
    assert_eq!(levels.take(), [[0.5, 0.0], [0.0, 0.25]]);
    assert_eq!(levels.take(), [[0.0; 2]; 2]);
}

#[test]
fn a_shown_peak_rises_at_once_and_falls_steadily_to_silence() {
    let loud = Shown::default().then(0.0, [[1.0, 0.0], [0.5, 0.5]]);
    assert_eq!(loud.0[0], [0.0, SILENT_DB]);
    assert!((loud.0[1][0] + 6.02).abs() < 0.01);
    let later = loud.then(0.1, [[0.0; 2]; 2]);
    assert!((later.0[0][0] + 4.0).abs() < 1e-3);
    assert_eq!(later.then(10.0, [[0.0; 2]; 2]), Shown::default());
}
