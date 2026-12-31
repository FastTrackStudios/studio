mod automation;
mod conformance;

#[test]
fn a_fade_out_is_nothing_by_its_frame_silent_a_second_then_back() {
    let fade = crate::FadeOut {
        at: 1_000,
        frames: 400,
        second: 100,
    };
    let gains: Vec<f32> = [0, 600, 800, 999, 1_000, 1_100, 1_112, 1_125, 9_000].map(|at| fade.gain(at)).into();
    assert_eq!(gains, [1.0, 1.0, 0.5, 1.0 / 400.0, 0.0, 0.0, 12.0 / 25.0, 1.0, 1.0]);
}
