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
/// knobs by them. The positions are those of a real song's vocal effects.
#[test]
fn an_older_reverb_and_delay_say_their_type_and_times() {
    use reverb::id;
    let near = |value: f64, wanted: f64| assert!((value - wanted).abs() < 1e-3, "{value}, not {wanted}");
    let room = older(
        "reverb",
        &[(0, 7.0 / 22.0), (2, 0.25), (9, 1.0), (77, 0.5), (78, 0.223_653_406_777_575_23)],
    );
    let types = |held: &Held| reverb::profiles::PROFILES[held[id::PROFILE] as usize].name;
    assert_eq!(types(&room), "Room");
    assert_eq!((room[id::SIZE], room[id::MIX]), (0.25, 1.0), "all reverb: it's on a send");
    assert_eq!(room[id::DECAY_MODE], 1.0, "in seconds");
    near(room[id::DECAY_TIME], 0.4);

    let throw = older("reverb", &[(0, 2.0 / 22.0), (9, 1.0), (77, 0.5), (78, 0.506_642_918_829_256)]);
    assert_eq!(types(&throw), "Cathedral");
    near(throw[id::DECAY_TIME], 8.0);
    assert_eq!(throw[id::SIZE], 0.5, "never set: where it starts");

    let short = older("reverb", &[(0, 4.0 / 22.0), (9, 1.0), (77, 1.0), (79, 0.15)]);
    assert_eq!((short[id::DECAY_MODE], short[id::DECAY_NOTE]), (2.0, 3.0), "as a note, the fourth");

    let slap = older(
        "delay",
        &[(1, 0.304_718_802_132_620_2), (3, 0.0), (4, 0.5), (5, 0.5), (6, 1.0), (13, 1.0)],
    );
    assert_eq!(slap[delay::id::TIME_SYNC], 0.0, "in ms");
    near(slap[delay::id::TIME_LEFT], 110.0);
    let throw = older("delay", &[(3, 1.0), (4, 0.15), (5, 0.5), (6, 1.0), (13, 1.0)]);
    assert_eq!(
        (throw[delay::id::TIME_SYNC], throw[delay::id::NOTE_LEFT]),
        (1.0, 3.0),
        "as a note, the fourth"
    );
}

/// A knob turned in such a song writes the parameter's name beside its
/// number; the engine plays the name's, and it's the one shown.
#[test]
fn a_knob_turned_in_an_older_song_is_the_only_one_that_moves() {
    let set = [("0".to_owned(), 0.25), ("1".to_owned(), 0.8), ("13".to_owned(), 0.35)];
    let before = shown("reverb", set.clone());
    let after = shown("reverb", set.into_iter().chain([(reverb::id::DECAY.to_owned(), 0.81)]));
    let moved: Vec<_> = (before.parameters.iter().zip(before.values.iter().zip(&after.values)))
        .filter(|(_, (was, is))| was != is)
        .map(|(parameter, (was, is))| (parameter.name.as_str(), *was, *is))
        .collect();
    assert_eq!(moved, [("Decay", 0.8, 0.81)]);
}
