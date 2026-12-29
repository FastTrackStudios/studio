//! What each setting does to a strike, against the same strike without it.

use note_range::{Span, Strength};
use sound_layers::{LayerChange, Length, MicRoute, PartChange};

use super::support::{DRUM, FIRST, HEAD, LONG, Packs, SECOND, drum_of, off_by, peak, set, set_part, strike, struck};

const NEAR: f32 = 1e-5;

/// One layer as it was recorded is its pack's own sampler, to the bit.
#[test]
fn a_layer_left_alone_is_the_pack_to_the_bit() {
    let packs = Packs::new();
    let played = struck(&packs, &drum_of(&["thud"]), 100);
    let mut block = sampler_bank::SamplerBlock::from_pack(&packs.path("thud.signalpack"), super::support::RATE).expect("the pack");
    block.preload_samples();
    let mut mics = vec![vec![0.0; (LONG - 10) * 2]; 2];
    let _reads = sampler_bank::offline_reads();
    block.note_on(HEAD, 100);
    block.render_multi(&mut mics);
    assert!(peak(&played) > 0.05);
    assert!(played[..10].iter().all(|sample| *sample == 0.0));
    let both = mics[0]
        .iter()
        .step_by(2)
        .zip(mics[1].iter().step_by(2))
        .map(|(top, under)| top + under);
    for (frame, (played, wanted)) in played[10..].iter().zip(both).enumerate() {
        assert_eq!(played.to_bits(), wanted.to_bits(), "frame {frame}");
    }
}

#[test]
fn layers_add_up() {
    let packs = Packs::new();
    let [thud, crack, both] = [&["thud"][..], &["crack"], &["thud", "crack"]].map(|names| struck(&packs, &drum_of(names), 100));
    assert!(off_by(&both, thud.iter().zip(&crack).map(|(a, b)| a + b)) < NEAR);
}

#[test]
fn level_side_and_polarity_are_the_layers_own() {
    let packs = Packs::new();
    let plain = struck(&packs, &drum_of(&["thud"]), 100);
    let with = |change| struck(&packs, &set(&drum_of(&["thud"]), FIRST, change), 100);
    assert!(off_by(&with(LayerChange::LevelDb(-6.0206)), plain.iter().map(|s| s * 0.5)) < NEAR);
    assert!(off_by(&with(LayerChange::Inverted(true)), plain.iter().map(|s| -s)) < NEAR);
    assert!(off_by(&with(LayerChange::Pan(0.25)), plain.iter().map(|s| s * 0.75)) < NEAR);
    assert_eq!(peak(&with(LayerChange::LevelDb(-60.0))), 0.0);
    assert_eq!(peak(&with(LayerChange::On(false))), 0.0);
    let mut player = packs.player();
    player.play(&set(&drum_of(&["thud"]), FIRST, LayerChange::Pan(0.25)));
    let [left, right] = player.output(0, LONG, &[strike(10, HEAD, 100)]);
    assert!(peak(&left) < peak(&right) && off_by(&right, plain) < NEAR);
}

#[test]
fn solo_mute_and_the_drums_own_level_and_side() {
    let packs = Packs::new();
    let both = drum_of(&["thud", "crack"]);
    let crack = struck(&packs, &drum_of(&["crack"]), 100);
    assert!(
        off_by(
            &struck(&packs, &set(&both, SECOND, LayerChange::Soloed(true)), 100),
            crack.iter().copied()
        ) < NEAR
    );
    let plain = struck(&packs, &both, 100);
    let with = |change| struck(&packs, &set_part(&both, change), 100);
    assert!(off_by(&with(PartChange::LevelDb(6.0206)), plain.iter().map(|s| s * 2.0)) < NEAR);
    assert!(off_by(&with(PartChange::Pan(1.0)), plain.iter().map(|_| 0.0)) < NEAR);
    assert_eq!(peak(&with(PartChange::Muted(true))), 0.0);
}

/// 39 samples at 48 kHz: what lining up a second snare may ask for.
#[test]
fn a_shift_is_exact_to_the_sample_and_an_earlier_layer_makes_the_rest_wait() {
    let packs = Packs::new();
    let shifted = |samples: i32| {
        let two = drum_of(&["thud", "crack"]);
        set(&two, SECOND, LayerChange::ShiftMs(samples as f32 / 48.0))
    };
    let [thud, crack] = [&["thud"][..], &["crack"]].map(|names| struck(&packs, &drum_of(names), 100));
    let at = |sound: &[f32], frame: usize, by: usize| frame.checked_sub(by).map_or(0.0, |frame| sound[frame]);
    let later = struck(&packs, &shifted(39), 100);
    assert!(off_by(&later, (0..LONG).map(|n| at(&thud, n, 0) + at(&crack, n, 39))) < NEAR);
    let mut player = packs.player();
    player.play(&shifted(-39));
    assert_eq!(player.controller.latency(), 39);
    let earlier = player.main(LONG, &[strike(10, HEAD, 100)]);
    assert!(off_by(&earlier, (0..LONG).map(|n| at(&thud, n, 39) + at(&crack, n, 0))) < NEAR);
}

/// The graph says from which block on it compensates a new latency.
#[test]
fn a_new_latency_is_taken_when_the_graph_grants_it() {
    use processor::Processor;
    let packs = Packs::new();
    let kit = set(&drum_of(&["thud", "crack"]), SECOND, LayerChange::ShiftMs(-1.0));
    let first = |granted: Option<u32>| {
        let mut player = packs.player();
        if let Some(frames) = granted {
            player.processor.compensate(frames);
        }
        player.play(&set(&kit, SECOND, LayerChange::On(false)));
        let sound = player.main(1_024, &[strike(10, HEAD, 100)]);
        (
            sound.iter().position(|sample| *sample != 0.0).expect("a sound"),
            player.processor.latency(),
        )
    };
    let (at_once, _) = first(Some(0));
    assert_eq!(first(Some(0)), (at_once, 0), "not granted yet");
    assert_eq!(first(Some(48)), (at_once + 48, 48));
    assert_eq!(first(None), (at_once + 48, 48));
}

#[test]
fn it_starts_further_in_and_ends_sooner() {
    let packs = Packs::new();
    let kit = drum_of(&["thud"]);
    let plain = struck(&packs, &kit, 100);
    let trimmed = struck(&packs, &set(&kit, FIRST, LayerChange::StartMs(5.0)), 100);
    assert!(off_by(&trimmed[40..20_000], plain[40 + 240..].iter().copied()) < NEAR);
    let length = Length {
        full_ms: 50.0,
        fade_ms: 10.0,
    };
    let short = struck(&packs, &set(&kit, FIRST, LayerChange::Length(Some(length))), 100);
    assert!(off_by(&short[..10 + 2_399], plain.iter().copied()) < NEAR);
    assert!(peak(&short[10 + 2_880 + 2..]) == 0.0 && peak(&short[10 + 2_400..10 + 2_600]) > 0.001);
}

/// How often it crosses zero in a tenth of a second: twice its pitch.
fn crossings(sound: &[f32]) -> usize {
    sound[100..4_900]
        .windows(2)
        .filter(|pair| (pair[0] < 0.0) != (pair[1] < 0.0))
        .count()
}

#[test]
fn it_is_tuned_apart_from_the_others() {
    let packs = Packs::new();
    let kit = drum_of(&["crack"]);
    let [plain, up, down] =
        [0.0, 12.0, -12.0].map(|tune| crossings(&struck(&packs, &set(&kit, FIRST, LayerChange::TuneSemitones(tune)), 100)));
    assert_eq!((plain, up, down), (82, 164, 41));
}

/// The loudness of `sound` around its middle.
fn level(sound: &[f32]) -> f32 {
    peak(&sound[2_000..6_000])
}

#[test]
fn its_cuts_take_away_what_is_beyond_them_and_leave_the_rest() {
    let packs = Packs::new();
    let kit = drum_of(&["crack"]);
    let plain = level(&struck(&packs, &kit, 100));
    let with = |change| level(&struck(&packs, &set(&kit, FIRST, change), 100)) / plain;
    // 410 Hz, two octaves beyond a 12 dB an octave cut: a sixteenth.
    let (low, high) = (
        with(LayerChange::LowCutHz(Some(1_640.0))),
        with(LayerChange::HighCutHz(Some(102.5))),
    );
    assert!((0.04..0.08).contains(&low) && (0.04..0.08).contains(&high), "{low} {high}");
    let (low, high) = (with(LayerChange::LowCutHz(Some(40.0))), with(LayerChange::HighCutHz(Some(4_100.0))));
    assert!((0.98..1.02).contains(&low) && (0.98..1.02).contains(&high), "{low} {high}");
    assert!((0.98..1.02).contains(&with(LayerChange::HighCutHz(Some(22_000.0)))));
}

#[test]
fn a_mic_goes_where_its_line_says_as_loud_as_it_says() {
    let packs = Packs::new();
    let kit = drum_of(&["thud"]);
    let route = |mic: &str, level_db, on, output| {
        PartChange::Mic(MicRoute {
            mic: mic.into(),
            level_db,
            on,
            output,
        })
    };
    let play = |kit| {
        let mut player = packs.player();
        player.play(&kit);
        let block = player.block(&[strike(10, HEAD, 100)]);
        block.into_iter().map(|[left, _]| peak(&left)).collect::<Vec<_>>()
    };
    let plain = play(kit.clone())[0];
    let apart = play(set_part(&kit, route("under", 6.0206, true, 3)));
    assert!((apart[3] / apart[0] - 2.0 * 0.15 / 0.4).abs() < 0.01, "{apart:?}");
    assert_eq!(peak(&[&apart[1..3], &apart[4..]].concat()), 0.0);
    let top_only = play(set_part(&kit, route("Under", 0.0, false, 0)))[0];
    assert!((top_only / plain - 0.4 / 0.55).abs() < 0.01);
}

/// Two layers over the same strengths, one fading out and one in.
#[test]
fn layers_share_a_strike_in_their_fade_and_have_it_alone_beyond() {
    let packs = Packs::new();
    let soft = Span {
        low: 0,
        full_low: 0,
        full_high: 40,
        high: 80,
    };
    let hard = Span {
        low: 40,
        full_low: 80,
        full_high: 127,
        high: 127,
    };
    let kit = set(&drum_of(&["thud", "crack"]), FIRST, LayerChange::Strengths(soft));
    let kit = set(&kit, SECOND, LayerChange::Strengths(hard));
    let alone = |name, velocity| struck(&packs, &drum_of(&[name]), velocity);
    assert!(off_by(&struck(&packs, &kit, 40), alone("thud", 40)) < NEAR);
    assert!(off_by(&struck(&packs, &kit, 81), alone("crack", 81)) < NEAR);
    let half = 0.5f32.sqrt();
    let both = alone("thud", 60).into_iter().zip(alone("crack", 60)).map(|(a, b)| (a + b) * half);
    assert!(off_by(&struck(&packs, &kit, 60), both.collect::<Vec<_>>()) < NEAR);
}

#[test]
fn a_drums_curve_decides_what_strength_its_layers_see() {
    let packs = Packs::new();
    let fixed = Strength {
        bend: 0.0,
        softest: 90,
        hardest: 90,
    };
    let kit = set_part(&drum_of(&["thud"]), PartChange::Strength(fixed));
    let wanted = struck(&packs, &drum_of(&["thud"]), 90);
    for velocity in [1, 60, 127] {
        assert!(off_by(&struck(&packs, &kit, velocity), wanted.iter().copied()) < NEAR);
    }
    assert_eq!(kit.parts[0].id, DRUM);
}
