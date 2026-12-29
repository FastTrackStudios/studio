//! Hits that bring their turns among a pack's alternates: the same ones
//! wherever playing starts, and for each strength its own.

use midi::{MidiEvent, Turn};
use note_range::Span;
use sound_layers::LayerChange;

use super::support::{FIRST, HEAD, Packs, SECOND, drum_of, set, strike};

/// Between two hits: longer than a recording.
const APART: u32 = 2_048;

/// Hits number `from` to `to` of a song that strikes hard every fourth
/// time, as its player sends them.
fn hits(from: u32, to: u32) -> Vec<MidiEvent> {
    let velocity = |n: u32| if n.is_multiple_of(4) { 110 } else { 40 };
    let mut turn = Turn::first(5);
    let mut hits = Vec::new();
    for n in 0..to {
        if n >= from {
            hits.push(MidiEvent {
                turn: Some(turn),
                ..strike((n - from) * APART, HEAD, velocity(n))
            });
        }
        turn = turn.next(velocity(n)).unwrap_or_else(|| turn.again(velocity(n), 9));
    }
    hits
}

/// The level of each of `hits`, from new: which recording it was.
fn heard(packs: &Packs, instrument: &sound_layers::Instrument, hits: &[MidiEvent]) -> Vec<f32> {
    let mut player = packs.player();
    player.play(instrument);
    let sound = player.main(hits.len() * APART as usize, hits);
    sound.iter().skip(600).step_by(APART as usize).copied().collect()
}

#[test]
fn a_passage_plays_the_alternates_it_plays_in_the_whole_song() {
    let packs = Packs::new();
    let drum = drum_of(&["rounds", "zones"]);
    let whole = heard(&packs, &drum, &hits(0, 40));
    assert!(whole.iter().all(|level| *level > 0.0), "{whole:?}");
    for from in [1, 6, 23, 30] {
        assert_eq!(heard(&packs, &drum, &hits(from, 40)), whole[from as usize..], "from {from}");
    }
}

#[test]
fn hard_and_soft_hits_each_go_round_all_of_theirs() {
    let packs = Packs::new();
    for (pack, loud, of) in ["rounds", "at-random", "zones"]
        .into_iter()
        .flat_map(|pack| [(pack, true, 4), (pack, false, 3)])
    {
        let whole = heard(&packs, &drum_of(&[pack]), &hits(0, 24));
        let of_strength = whole.iter().enumerate().filter(|(n, _)| n.is_multiple_of(4) == loud);
        let levels: Vec<f32> = of_strength.map(|(_, level)| *level).collect();
        let mut one_round = levels[..of].to_vec();
        one_round.sort_by(f32::total_cmp);
        one_round.dedup();
        assert_eq!(one_round.len(), of, "{pack}: {levels:?}");
        assert!(levels.iter().zip(&levels[of..]).all(|(a, b)| a == b), "{levels:?}");
    }
}

/// A layer for hard hits only goes by those: the ones it isn't struck by
/// don't move it on.
#[test]
fn a_layer_counts_the_hits_it_plays() {
    let packs = Packs::new();
    let both = drum_of(&["thud", "rounds"]);
    let hard = set(&both, SECOND, LayerChange::Strengths(Span::hard(64, 127)));
    let alone = set(&hard, FIRST, LayerChange::On(false));
    let sound = heard(&packs, &alone, &hits(0, 24));
    let hard: Vec<f32> = sound.iter().copied().step_by(4).collect();
    assert!(hard.iter().all(|level| *level > 0.0) && sound[1] == 0.0, "{sound:?}");
    assert!(hard.windows(2).all(|pair| pair[0] != pair[1]), "{hard:?}");
}
