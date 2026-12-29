//! A song from before effects kept names (the FTS suite's, from REAPER)
//! holds their settings under numbers: a parameter's place in its effect's
//! list, its value a position from 0 to 1. The engine plays them so, and a
//! window shows the same.

use effect_chains::Owner;
use effect_face::Held;
use face_form::FormFactor;
use signal::{Block, Chain};
use signal_view_model::{BlockView, chain_view};

use crate::{builtin, panel_held};

/// Block `kind` with `params`, as its window sees it.
fn shown(kind: &str, params: impl IntoIterator<Item = (String, f64)>) -> BlockView {
    let mut block = Block::signal("7", kind);
    block.params.extend(params);
    let chain = Chain::serial("Main", vec![block]);
    let view = chain_view(
        &chain,
        Owner::Master,
        &|_, _, _| false,
        &builtin::for_panel(kind),
        FormFactor::Panel,
    );
    let layer = &view.layers[0].name;
    view.block(layer, "7").expect("the block").clone()
}

fn older(kind: &str, params: &[(usize, f64)]) -> Held {
    panel_held(&shown(kind, params.iter().map(|(at, position)| (at.to_string(), *position))))
}

/// Every built-in effect, every one of its parameters.
#[test]
fn every_window_shows_what_an_older_song_set() {
    for effect in builtin::built_in() {
        let position = |at: usize| f64::from((at as u32 * 37 + 11) % 101) / 100.0;
        let view = shown(&effect.name, (0..effect.parameters.len()).map(|at| (at.to_string(), position(at))));
        assert_eq!(view.parameters, effect.parameters);
        for (at, (parameter, value)) in effect.parameters.iter().zip(&view.values).enumerate() {
            let plays = parameter.plain(parameters::Normalized::new(position(at)));
            assert_eq!(*value, plays, "{} {}", effect.name, parameter.name);
        }
    }
}

/// Their type, their times and what those are in (a reverb's decay in
/// seconds or as a note, a delay's time as a note): the window picks its
/// knobs by them.
#[test]
fn an_older_reverb_and_delay_say_their_type_and_times() {
    use reverb::id;
    let last = (reverb::profiles::PROFILES.len() - 1) as f64;
    let room = older("reverb", &[(0, 4.0 / last), (9, 1.0), (77, 0.5), (78, 0.2)]);
    assert!((room[id::PROFILE] - 4.0).abs() < 1e-9, "the fifth type");
    assert_eq!(room[id::MIX], 1.0, "all reverb: it's on a send");
    assert_eq!(room[id::DECAY_MODE], 1.0, "in seconds");
    assert!(
        (room[id::DECAY_TIME] - 0.1 * 1_200.0_f64.powf(0.2)).abs() < 1e-6,
        "{}",
        room[id::DECAY_TIME]
    );
    let throw = older("reverb", &[(0, 1.0), (9, 1.0), (77, 1.0), (79, 0.3)]);
    assert_eq!((throw[id::PROFILE], throw[id::DECAY_MODE]), (last, 2.0), "as a note");
    assert_eq!(
        throw[id::DECAY_NOTE],
        (0.3 * f64::from(reverb::NOTE_VALUES - 1)).round(),
        "which one"
    );
    assert_eq!(throw[id::SIZE], 0.5, "never set: where it starts");

    let slap = older("delay", &[(1, 0.3), (3, 0.0), (4, 0.5), (5, 0.5), (6, 1.0), (7, 0.1), (13, 1.0)]);
    assert_eq!(slap[delay::id::TIME_SYNC], 0.0, "in ms");
    let ms = delay::MIN_TIME_MS * (delay::MAX_TIME_MS / delay::MIN_TIME_MS).powf(0.3);
    assert!(
        (slap[delay::id::TIME_LEFT] - ms).abs() < 1e-6,
        "{} is {ms}",
        slap[delay::id::TIME_LEFT]
    );
    let throw = older("delay", &[(3, 1.0), (4, 0.35), (13, 1.0)]);
    assert_eq!(throw[delay::id::TIME_SYNC], 1.0, "as a note");
    assert_eq!(throw[delay::id::NOTE_LEFT], (0.35 * f64::from(delay::NOTE_VALUES - 1)).round());
}

/// A knob turned in such a song writes the parameter's name beside its
/// number; the engine plays the name's, and it's the one shown.
#[test]
fn a_knob_turned_in_an_older_song_is_the_only_one_that_moves() {
    let set = [("0".to_owned(), 0.25), ("2".to_owned(), 0.8), ("13".to_owned(), 0.35)];
    let before = shown("reverb", set.clone());
    let after = shown("reverb", set.into_iter().chain([(reverb::id::DECAY.to_owned(), 0.81)]));
    let moved: Vec<_> = (before.parameters.iter().zip(before.values.iter().zip(&after.values)))
        .filter(|(_, (was, is))| was != is)
        .map(|(parameter, (was, is))| (parameter.name.as_str(), *was, *is))
        .collect();
    assert_eq!(moved, [("Decay", 0.8, 0.81)]);
}
