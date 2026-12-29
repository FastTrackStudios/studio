//! The same player under a keyboard: held notes, splits, the pedal.

use midi::MidiEvent;
use note_range::Span;
use sound_layers::{Action, Hit, Instrument, LayerChange, LayerSettings, Part};

use super::support::{DRUM, FIRST, LONG, Packs, SECOND, done, hit, off_by, pack_named, peak, set, strike};

fn keyboard(packs: &[&str]) -> Instrument {
    let part = Part {
        name: "Keys".into(),
        hits: vec![Hit {
            low_key: 0,
            high_key: 127,
            ..hit("Keys", 0)
        }],
        ..Part::default()
    };
    let keys = done(&Instrument::default(), &Action::AddPart { at: 0, part });
    packs.iter().fold(keys, |keys, name| {
        let add = Action::AddLayer {
            part: DRUM,
            at: usize::MAX,
            source: pack_named(name),
            settings: LayerSettings::default(),
        };
        done(&keys, &add)
    })
}

fn played(packs: &Packs, keys: &Instrument, events: &[MidiEvent]) -> Vec<f32> {
    let mut player = packs.player();
    player.play(keys);
    player.main(LONG, events)
}

#[test]
fn a_key_plays_its_own_pitch_for_as_long_as_it_is_held() {
    let packs = Packs::new();
    let keys = keyboard(&["tone"]);
    let crossings = |key| {
        let sound = played(&packs, &keys, &[strike(0, key, 100)]);
        sound[480..4_800 + 480]
            .windows(2)
            .filter(|pair| (pair[0] < 0.0) != (pair[1] < 0.0))
            .count()
    };
    let (middle, octave) = (crossings(60), crossings(72));
    assert!((51..=53).contains(&middle) && (103..=106).contains(&octave), "{middle} {octave}");
    let held = played(&packs, &keys, &[strike(0, 60, 100)]);
    let let_go = played(&packs, &keys, &[strike(0, 60, 100), MidiEvent::note_off(4_000, 0, 60)]);
    assert!(off_by(&let_go[..4_000], held.iter().copied()) < 1e-6);
    assert!(peak(&held[20_000..]) > 0.05 && peak(&let_go[20_000..]) == 0.0);
}

/// Its one recording is under every key: chosen by name it still plays the
/// key that was struck, once.
#[test]
fn a_keyboards_sound_chosen_by_name_follows_the_keys() {
    let packs = Packs::new();
    let source = sound_layers::Source {
        articulation: Some("Sus".into()),
        ..pack_named("tone")
    };
    let named = done(&keyboard(&["tone"]), &Action::SwapSource { layer: FIRST, source });
    let note = [strike(0, 67, 100)];
    assert_eq!(played(&packs, &named, &note), played(&packs, &keyboard(&["tone"]), &note));
}

/// Two layers fading into each other between C3 and C4.
#[test]
fn layers_split_and_fade_across_the_keys() {
    let packs = Packs::new();
    let both = keyboard(&["tone", "tone"]);
    let below = Span {
        low: 0,
        full_low: 0,
        full_high: 48,
        high: 60,
    };
    let above = Span {
        low: 48,
        full_low: 60,
        full_high: 127,
        high: 127,
    };
    let split = set(&set(&both, FIRST, LayerChange::Keys(below)), SECOND, LayerChange::Keys(above));
    let split = set(&split, SECOND, LayerChange::Pan(1.0));
    let left_side =
        |key| peak(&played(&packs, &split, &[strike(0, key, 100)])) / peak(&played(&packs, &keyboard(&["tone"]), &[strike(0, key, 100)]));
    assert!((left_side(40) - 1.0).abs() < 1e-3 && left_side(72) == 0.0);
    assert!((left_side(54) - 0.5f32.sqrt()).abs() < 1e-3, "as loud together as either alone");
}

#[test]
fn a_release_never_overtakes_its_strike_when_the_layer_is_moved_earlier() {
    let packs = Packs::new();
    let keys = keyboard(&["tone"]);
    let late = set(&keys, FIRST, LayerChange::ShiftMs(50.0));
    let mut player = packs.player();
    player.play(&late);
    player.main(256, &[strike(200, 60, 100)]);
    player.play(&keys);
    let sound = player.main(LONG, &[MidiEvent::note_off(10, 0, 60)]);
    assert_eq!(peak(&sound[20_000..]), 0.0, "the note hangs");
}

#[test]
fn a_layer_that_comes_in_later_knows_the_pedal_and_the_wheel() {
    let packs = Packs::new();
    let pedal = MidiEvent {
        offset: 0,
        bytes: [0xb0, 64, 127],
        turn: None,
    };
    let wheel = MidiEvent {
        offset: 0,
        bytes: [0xe0, 0, 127],
        turn: None,
    };
    let note = [strike(0, 60, 100), MidiEvent::note_off(500, 0, 60)];
    let after = |before: &[MidiEvent]| {
        let mut player = packs.player();
        player.play(&keyboard(&[]));
        player.block(before);
        player.play(&keyboard(&["tone"]));
        player.main(LONG, &note)
    };
    let (dry, held, bent) = (after(&[]), after(&[pedal]), after(&[wheel]));
    assert!(peak(&dry[20_000..]) == 0.0 && peak(&held[20_000..]) > 0.05);
    assert!(off_by(&bent[..400], dry.iter().copied()) > 0.01, "it is bent");
}

/// A layer set late has everything waiting, and a wheel sends hundreds of
/// messages in that time.
#[test]
fn a_flood_from_the_wheel_never_leaves_a_key_sounding() {
    let packs = Packs::new();
    let late = set(&keyboard(&["tone"]), FIRST, LayerChange::ShiftMs(50.0));
    let mut player = packs.player();
    player.play(&late);
    player.block(&[strike(0, 60, 100)]);
    // Before the strike itself plays: nothing that waits has gone yet.
    for step in 0..6u8 {
        let wheel = (0..60u8).map(|n| MidiEvent {
            offset: u32::from(n),
            bytes: [0xe0, n, 64 + step % 2],
            turn: None,
        });
        let last = (step == 5).then_some(MidiEvent::note_off(100, 0, 60));
        player.block(&wheel.chain(last).collect::<Vec<_>>());
    }
    player.main(9_600, &[]);
    assert_eq!(peak(&player.main(4_800, &[])), 0.0);
}
