//! Notes that bring their [`Turn`] among alternate recordings with them: a
//! song's, which sound the same wherever playing starts. What is played live
//! brings none and keeps the engine's own count, which a song's notes leave
//! as it was.

use std::ops::RangeInclusive;

use midi::Turn;

use super::{SampleEngine, TUNE_RNG_SEED, dynamic_label_for_velocity};
use crate::spec::{ArticulationKind, ArticulationSpec};

impl SampleEngine {
    /// The next note-on is `turn`'s, and so is its key-up. `None`: played
    /// live. Real-time safe.
    pub fn give_turn(&mut self, turn: Option<Turn>) {
        self.next_turn = turn;
    }

    /// The turn given to a strike of `note`, kept for its key-up.
    pub(super) fn take_turn(&mut self, note: u8) -> Option<Turn> {
        let turn = self.next_turn.take();
        self.key_turns[usize::from(note & 127)] = turn;
        turn
    }

    pub(super) fn turn_of(&self, note: u8) -> Option<Turn> {
        self.key_turns[usize::from(note & 127)]
    }

    pub(super) fn forget_turns(&mut self) {
        self.next_turn = None;
        self.key_turns.fill(None);
    }

    /// `play` what `note` does: with `turn`, every count and every random
    /// draw is the turn's own, and the engine's are left as they were.
    pub(super) fn in_turn(&mut self, turn: Option<Turn>, note: u8, play: impl FnOnce(&mut Self)) {
        let Some(turn) = turn else {
            return play(self);
        };
        let number = turn.number();
        let seed = seed(number, note);
        let forced = self.forced_rr.replace(number as u32);
        let outer = self.turn.replace(turn);
        let counts = (self.zone_rr_counter, self.sustain_rr_counter, self.variant_counter);
        let draws = (self.tune_rng, self.zone_rr_random_state);
        (self.zone_rr_counter, self.sustain_rr_counter, self.variant_counter) = (number, number, number);
        (self.tune_rng, self.zone_rr_random_state) = (seed, seed);
        play(self);
        (self.zone_rr_counter, self.sustain_rr_counter, self.variant_counter) = counts;
        (self.tune_rng, self.zone_rr_random_state) = draws;
        self.turn = outer;
        self.forced_rr = forced;
    }

    /// Which of the `of` zones of one layer a note plays, from 0, where it
    /// brought a turn and `rr` is that turn's plain count. The others of its
    /// strength are struck within `band` (the zones' velocities) and, for a
    /// short, play the same recorded dynamic.
    pub(super) fn layer_turn(&self, articulation: &str, rr: usize, band: &RangeInclusive<u8>, of: usize) -> Option<usize> {
        let turn = self.turn.filter(|turn| turn.number() == rr)?;
        let spec = self.patch.spec.articulation(articulation);
        let short = spec.filter(|spec| matches!(spec.kind, ArticulationKind::Short | ArticulationKind::OneShot));
        let dynamic = |velocity| short.map(|short| self.strength(short, overlaid(velocity, self.overlay_scale)));
        let own = dynamic(self.last_velocity);
        Some(turn.alternate(of, |other| band.contains(&other) && dynamic(other) == own))
    }

    /// Which recording a short plays at `velocity` in the order it has for
    /// them (`rr_sequence`), from 0, where its note brought a turn.
    pub(super) fn sequence_turn(&self, short: &ArticulationSpec, velocity: u8) -> Option<usize> {
        let strength = self.strength(short, velocity);
        let same = |other| self.strength(short, overlaid(other, self.overlay_scale)) == strength;
        let recording = self.turn?.in_order(&short.rr_sequence, same)?;
        Some(usize::from(recording.max(1) - 1))
    }

    /// What of a short's recordings `velocity` plays, as
    /// [`short_layer_and_velvol`](Self::short_layer_and_velvol) goes by it:
    /// its band of velocities, or the recorded dynamic's name. A length the
    /// tempo chooses is one for all.
    fn strength<'a>(&self, short: &'a ArticulationSpec, velocity: u8) -> (usize, &'a str) {
        if short.timed_length.is_some() {
            return (0, "");
        }
        let bounds = match short.vel_thresholds.as_slice() {
            [inner @ .., 127] => inner,
            all => all,
        };
        let levels = !short.vel_layer_db.is_empty();
        let banded = levels || !(bounds.is_empty() || short.dynamics.is_empty());
        if banded && self.patch.spec.dynamics.enable_velocity_layers {
            return (bounds.iter().take_while(|&&bound| velocity >= bound).count(), "");
        }
        (0, dynamic_label_for_velocity(&short.dynamics, velocity).unwrap_or_default())
    }
}

/// The velocity a note of `velocity` has at `scale` percent: how an overlay
/// plays it.
pub(super) fn overlaid(velocity: u8, scale: u8) -> u8 {
    (u32::from(velocity) * u32::from(scale) / 100).clamp(1, 127) as u8
}

/// Where a note's random draws begin: never 0, which only draws itself.
fn seed(number: usize, note: u8) -> u64 {
    let of = (number as u64) << 8 | u64::from(note);
    (TUNE_RNG_SEED ^ of.wrapping_mul(0x9e37_79b9_7f4a_7c15)) | 1
}
