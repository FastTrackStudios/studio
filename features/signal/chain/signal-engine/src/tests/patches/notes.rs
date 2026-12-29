//! A layer's notes changed while it is played: splits, octaves, channels and
//! pedals, with keys held. Whatever changes, a note played is a note ended.

use audio::Audio;
use midi::{Midi, MidiEvent, Turn};
use note_range::{Span, Strength};
use processor::{Events, Format, Rig};
use signal::{Chain, Layer, Notes, Patches, PatchesError, SignalError};
use signal_dsp::layer_notes::LayerNotes;
use time::Block;

use crate::patches::{PatchesControl, PatchesProcessor, build};
use crate::tests::blocks::{make, making, sounds};

const FORMAT: Format = Format {
    max_frames: 128,
    channels: 2,
    events: 256,
};

/// A rig being played, a block at a time.
pub(super) struct Played {
    pub control: std::sync::Arc<PatchesControl>,
    rig: PatchesProcessor,
    buffers: Rig,
    block: u64,
}

impl Played {
    /// Patches of layers, each a piano: `(name, notes)`. The first plays.
    fn new(patches: &[(&str, &[(&str, Notes)])]) -> Played {
        Played::of(patches.iter().map(|(id, layers)| ((*id).to_owned(), pianos(layers))).collect())
    }

    /// These patches. The first plays.
    pub fn of(patches: Vec<(String, Chain)>) -> Played {
        let playing = patches[0].0.clone();
        let patches = Patches { patches, playing };
        let (control, rig) = build(&patches, making(), make()).expect("the rig builds");
        let buffers = Rig::new(&rig, &FORMAT);
        Played {
            control,
            rig,
            buffers,
            block: 0,
        }
    }

    /// One layer, `keys`, of patch `a`.
    fn layer(notes: Notes) -> Played {
        Played::new(&[("a", &[("keys", notes)])])
    }

    fn change(&self, notes: &Notes) {
        assert_eq!(self.control.set_notes("a", "keys", notes), Ok(()));
    }

    /// A block with these messages at its start: what sounds at its end.
    pub fn hear(&mut self, messages: &[[u8; 3]]) -> f32 {
        let midi = self.buffers.input::<Midi>(1).expect("the rig takes MIDI");
        midi.clear();
        for bytes in messages {
            assert!(midi.push(MidiEvent {
                offset: 0,
                bytes: *bytes,
                turn: None
            }));
        }
        self.buffers.run(&mut self.rig, &Block::new(self.block * 128, 128, making().rate));
        self.block += 1;
        self.buffers.output::<Audio>(0).expect("an output").channel(0)[127]
    }

    /// The sound card's input is `level` from here on.
    pub fn feed(&mut self, level: f32) {
        for channel in self.buffers.input::<Audio>(0).expect("the rig takes sound").channels_mut() {
            channel.fill(level);
        }
    }

    /// Some blocks later, with nothing played: a switch's fade is over.
    pub fn later(&mut self) -> f32 {
        (0..20).map(|_| self.hear(&[])).last().expect("blocks")
    }
}

fn pianos(layers: &[(&str, Notes)]) -> Chain {
    let plain = Chain::serial("patch", vec![signal::Block::signal("sound", "piano")]);
    let lane = |(name, notes): &(&str, Notes)| Layer {
        name: (*name).into(),
        notes: notes.clone(),
        ..plain.lanes[0].clone()
    };
    Chain {
        lanes: layers.iter().map(lane).collect(),
        ..plain.clone()
    }
}

fn keys(low: u8, high: u8) -> Notes {
    Notes {
        keys: Span::hard(low, high),
        ..Notes::default()
    }
}

pub(super) const fn down(key: u8) -> [u8; 3] {
    [0x90, key, 100]
}

pub(super) const fn up(key: u8) -> [u8; 3] {
    [0x80, key, 0]
}

pub(super) const PEDAL_DOWN: [u8; 3] = [0xb0, 64, 127];
pub(super) const PEDAL_UP: [u8; 3] = [0xb0, 64, 0];

/// A written note's turn among alternate recordings, to a layer that plays
/// softer: the hits before it are as soft to it, and those below its span
/// aren't its.
#[test]
fn a_layer_hears_a_written_notes_turn_as_it_plays_it() {
    let soft = Notes {
        strengths: Span::hard(50, 127),
        strength: Strength {
            hardest: 64,
            ..Strength::default()
        },
        ..Notes::default()
    };
    let turn = [120, 30, 90]
        .into_iter()
        .fold(Turn::first(4), |turn, velocity| turn.next(velocity).expect("a run is longer"));
    let strike = MidiEvent {
        turn: Some(turn),
        ..MidiEvent::note_on(3, 0, 38, 100)
    };
    for (notes, transposed) in [
        (Notes::default(), 0),
        (soft, 0),
        (
            Notes {
                transpose: 2,
                ..Notes::default()
            },
            2,
        ),
    ] {
        let played = |velocity| notes.struck(38, velocity).map(|(_, velocity)| velocity);
        let mut layer = LayerNotes::new(notes.clone());
        let mut heard = Events::with_capacity(8);
        // Struck while it was down: its end comes first where it moves.
        crate::patches::hear(&mut layer, strike, &mut heard);
        crate::patches::hear(&mut layer, MidiEvent::note_off(9, 0, 38), &mut heard);
        let heard: Vec<MidiEvent> = heard.iter().copied().collect();
        assert_eq!(heard.len(), 2, "{heard:?}");
        assert_eq!(heard[0].bytes[1], 38 + transposed);
        assert_eq!(heard[0].turn, Some(turn.heard(played)));
        assert_eq!(heard[1].turn, None);
    }
}

/// The keys, the octave or the channel change under a held note: it goes on
/// as it started, its release ends that pitch, and the next note is played
/// by the new rule.
#[test]
fn a_held_note_ends_at_the_pitch_it_started_with() {
    let octave_down = Notes {
        transpose: -12,
        ..Notes::default()
    };
    let octave_up = Notes {
        transpose: 12,
        ..Notes::default()
    };
    let elsewhere = Notes {
        channel: Some(5),
        ..Notes::default()
    };
    for (before, started, after, next) in [
        (Notes::default(), 60, keys(0, 40), None),
        (Notes::default(), 60, octave_up.clone(), Some(72)),
        (octave_down.clone(), 48, octave_up, Some(72)),
        (octave_down, 48, Notes::default(), Some(60)),
        (Notes::default(), 60, elsewhere, None),
    ] {
        let mut played = Played::layer(before.clone());
        assert_eq!(played.hear(&[down(60)]), sounds(started, 100));
        played.change(&after);
        let said = format!("{before:?} to {after:?}");
        assert_eq!(played.hear(&[]), sounds(started, 100), "it goes on: {said}");
        assert_eq!(played.hear(&[up(60)]), 0.0, "it ends: {said}");
        let struck = next.map_or(0.0, |key| sounds(key, 100));
        assert_eq!(played.hear(&[down(60)]), struck, "the next: {said}");
        assert_eq!(played.hear(&[up(60)]), 0.0, "and it ends: {said}");
    }
}

/// A key held over the change and struck again before its release (two
/// keyboards on one channel): both pitches end.
#[test]
fn a_key_struck_again_after_the_change_leaves_nothing_behind() {
    let mut played = Played::layer(Notes::default());
    played.hear(&[down(60)]);
    played.change(&Notes {
        transpose: 12,
        ..Notes::default()
    });
    assert_eq!(played.hear(&[down(60)]), sounds(72, 100));
    assert_eq!(played.hear(&[up(60)]), 0.0);
}

/// The pedal down over a change of keys and octave: what it holds sounds
/// until it comes up, and then ends.
#[test]
fn the_pedal_holds_over_a_change_and_lets_go() {
    let mut played = Played::layer(Notes::default());
    played.hear(&[PEDAL_DOWN, down(60)]);
    assert_eq!(played.hear(&[up(60)]), sounds(60, 100), "the pedal holds it");
    played.change(&Notes {
        transpose: 12,
        ..keys(72, 127)
    });
    assert_eq!(played.hear(&[]), sounds(60, 100), "over the change");
    assert_eq!(played.hear(&[PEDAL_UP]), 0.0, "and lets go");
}

/// A layer told to ignore the pedal while it's down lets go of what the
/// pedal held, not of a key still held; told to follow it again, it holds.
#[test]
fn a_layer_that_stops_following_the_pedal_doesnt_hang() {
    let ignores = Notes {
        ignores: vec![64],
        ..Notes::default()
    };
    let mut played = Played::layer(Notes::default());
    played.hear(&[PEDAL_DOWN, down(60), up(60), down(64)]);
    assert_eq!(played.hear(&[]), sounds(60, 100) + sounds(64, 100));
    played.change(&ignores);
    assert_eq!(played.hear(&[]), sounds(64, 100), "only the key held");
    assert_eq!(played.hear(&[up(64)]), 0.0, "the pedal is not its own");
    assert_eq!(played.hear(&[down(67)]), sounds(67, 100));
    played.change(&Notes::default());
    assert_eq!(played.hear(&[up(67)]), sounds(67, 100), "the pedal is down still");
    assert_eq!(played.hear(&[PEDAL_UP]), 0.0);
}

/// The layer's channel changes while its pedal is down: what the pedal held
/// lets go, as the pedal of the channel left can't reach it any more.
#[test]
fn a_layer_moved_to_another_channel_leaves_its_pedal_behind() {
    let mut played = Played::layer(Notes::default());
    played.hear(&[PEDAL_DOWN, down(60), up(60)]);
    assert_eq!(played.hear(&[]), sounds(60, 100));
    played.change(&Notes {
        channel: Some(1),
        ..Notes::default()
    });
    assert_eq!(played.hear(&[]), 0.0);
}

/// Two layers sharing a crossfade: both play a key in it, softer; a key past
/// it is one layer's. The split moved with both kinds held, all of them end.
#[test]
fn layers_that_overlap_all_end_when_the_split_moves() {
    let low = Notes {
        keys: Span {
            full_high: 55,
            high: 64,
            ..Span::ALL
        },
        ..Notes::default()
    };
    let high = Notes {
        keys: Span {
            low: 55,
            full_low: 64,
            ..Span::ALL
        },
        ..Notes::default()
    };
    let mut played = Played::new(&[("a", &[("low", low.clone()), ("high", high.clone())])]);
    let share = |notes: &Notes| sounds(60, notes.struck(60, 100).expect("both play it").1);
    let both = share(&low) + share(&high);
    assert!(both < 2.0 * sounds(60, 100), "each softer than alone");
    assert_eq!(played.hear(&[down(60)]), both);
    assert_eq!(played.hear(&[down(30), down(90)]), both + sounds(30, 100) + sounds(90, 100));
    assert_eq!(played.control.set_notes("a", "low", &keys(0, 20)), Ok(()));
    assert_eq!(played.control.set_notes("a", "high", &keys(21, 127)), Ok(()));
    assert_eq!(played.hear(&[]), both + sounds(30, 100) + sounds(90, 100), "nothing is cut");
    assert_eq!(played.hear(&[up(60)]), sounds(30, 100) + sounds(90, 100));
    assert_eq!(played.hear(&[up(30), up(90)]), 0.0);
    assert_eq!(played.hear(&[down(60)]), sounds(60, 100), "one layer's now");
}

/// Another patch (a scene) with keys and pedal held, its split elsewhere:
/// let go of, nothing sounds in either, nor when the first is picked again.
#[test]
fn a_patch_switched_with_keys_held_leaves_nothing_behind() {
    for pedal in [false, true] {
        let mut played = Played::new(&[("a", &[("keys", Notes::default())]), ("b", &[("keys", keys(0, 40))])]);
        if pedal {
            played.hear(&[PEDAL_DOWN]);
        }
        played.hear(&[down(60)]);
        assert!(played.control.play("b"));
        assert_eq!(played.hear(&[down(30)]), played.hear(&[]), "it plays on");
        played.change(&Notes {
            transpose: 12,
            ..Notes::default()
        });
        played.hear(&[up(60), up(30), PEDAL_UP]);
        assert_eq!(played.later(), 0.0, "pedal {pedal}");
        assert!(played.control.play("a"));
        assert_eq!(played.later(), 0.0, "pedal {pedal}, back");
        assert_eq!(played.hear(&[down(60)]), sounds(72, 100), "changed while it wasn't played");
        assert_eq!(played.hear(&[up(60)]), 0.0);
    }
}

/// Refused, saying why, with nothing changed.
#[test]
fn a_change_is_checked() {
    let mut played = Played::layer(Notes::default());
    let refused = |patch: &str, layer: &str, notes: &Notes| played.control.set_notes(patch, layer, notes).expect_err("refused");
    assert_eq!(refused("z", "keys", &Notes::default()), PatchesError::NoPatch { id: "z".into() });
    let no_layer = SignalError::NoSuchLayer { layer: "z".into() };
    assert!(matches!(refused("a", "z", &Notes::default()), PatchesError::Refused { why, .. } if *why == no_layer));
    assert!(matches!(
        refused("a", "keys", &keys(60, 40)),
        PatchesError::Refused { why, .. } if matches!(*why, SignalError::BadNotes { .. })
    ));
    assert_eq!(played.hear(&[down(60)]), sounds(60, 100));
    assert_eq!(played.hear(&[up(60)]), 0.0);
}

/// What is set is kept when the patch is built again: here one left with a
/// key held, which would ring for ever.
#[test]
fn a_patch_built_again_keeps_its_notes() {
    let mut played = Played::new(&[("a", &[("keys", Notes::default())]), ("b", &[("keys", keys(0, 0))])]);
    played.hear(&[down(60)]);
    played.change(&keys(0, 40));
    assert!(played.control.play("b"));
    let past_the_tail = (signal::TAIL_SECONDS * 48_000.0 / 128.0) as u32 + 100;
    for _ in 0..past_the_tail {
        played.hear(&[]);
    }
    assert!(played.control.has_stale(), "it was stopped with sound in it");
    played.control.freshen();
    played.hear(&[up(60)]);
    assert!(played.control.play("a"));
    assert_eq!(played.later(), 0.0);
    assert_eq!(played.hear(&[down(60), down(30)]), sounds(30, 100));
}

/// A split dragged as fast as a hand can: what doesn't fit is refused as
/// busy, never lost silently, and fits again once the audio side has run.
#[test]
fn a_split_dragged_too_fast_is_busy() {
    let mut played = Played::layer(Notes::default());
    let refused = (0..2_000).find(|_| played.control.set_notes("a", "keys", &keys(0, 40)) == Err(PatchesError::Busy));
    assert!(refused.is_some_and(|sent| sent >= 100), "{refused:?}");
    played.hear(&[]);
    played.change(&keys(41, 127));
    assert_eq!(played.hear(&[down(60)]), sounds(60, 100));
}

/// Changed while it plays, nothing is allocated or freed on the audio side.
#[test]
fn a_change_allocates_nothing_on_the_audio_side() {
    let mut played = Played::layer(Notes::default());
    let all = Notes::default();
    let ignores = Notes {
        ignores: vec![1, 64],
        ..keys(0, 40)
    };
    played.hear(&[PEDAL_DOWN, down(60), [0xb0, 1, 90]]);
    for n in 0..40 {
        played.change(if n % 2 == 0 { &ignores } else { &all });
        let heard = architect::rt::assert_no_alloc(|| played.hear(&[]));
        assert_eq!(heard, sounds(60, 100), "the key is held");
    }
}
