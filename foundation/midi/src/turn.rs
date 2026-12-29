//! Whose turn it is among alternate recordings.

/// A written note's place among the hits of its key: which of a drum's
/// alternate recordings it plays, worked out from the notes around it alone.
///
/// The hits of a key fall into runs, short enough that an edit is heard
/// nearby only. In a run the alternates take turns, from a number of the
/// run's own. An instrument has other recordings for a soft hit than for a
/// hard one, so a hit counts only those before it that play the same ones:
/// that's why it knows how hard each was struck.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Turn {
    /// The hits before this one in its run.
    run: Run,
    /// All of the run before.
    before: Run,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Run {
    first: u16,
    hits: u8,
    velocities: [u8; Turn::LONGEST_RUN],
}

impl Run {
    fn velocities(&self) -> &[u8] {
        &self.velocities[..usize::from(self.hits)]
    }

    fn with(mut self, velocity: u8) -> Run {
        if let Some(place) = self.velocities.get_mut(usize::from(self.hits)) {
            *place = velocity;
            self.hits += 1;
        }
        self
    }

    /// How many of its hits play what `same` says, and the alternate the
    /// next of those is, of `of`.
    fn counted(&self, of: usize, same: impl Fn(u8) -> bool) -> (usize, usize) {
        let count = self.velocities().iter().filter(|velocity| same(**velocity)).count();
        (count, (usize::from(self.first) + count) % of)
    }
}

impl Turn {
    /// How many hits a run has at most.
    pub const LONGEST_RUN: usize = 24;

    /// The first hit there is, taking turns from `number`.
    #[must_use]
    pub fn first(number: u16) -> Turn {
        Turn {
            run: Run {
                first: number,
                ..Run::default()
            },
            before: Run::default(),
        }
    }

    /// The hit after this one, which is struck at `velocity`; `None`: the
    /// run is as long as one gets, and another begins.
    #[must_use]
    pub fn next(&self, velocity: u8) -> Option<Turn> {
        let run = self.run.with(velocity);
        (usize::from(run.hits) < Turn::LONGEST_RUN).then_some(Turn { run, ..*self })
    }

    /// The hit after this one, which is struck at `velocity`, beginning a
    /// run that takes turns from `number`.
    #[must_use]
    pub fn again(&self, velocity: u8, number: u16) -> Turn {
        Turn {
            before: self.run.with(velocity),
            ..Turn::first(number)
        }
    }

    /// How many hits came before it, from its run's number: for what goes by
    /// a plain count.
    #[must_use]
    pub fn number(&self) -> usize {
        usize::from(self.run.first) + usize::from(self.run.hits)
    }

    /// Which of `of` alternates it plays, from 0. `same`: whether a hit of
    /// that velocity plays these alternates too.
    ///
    /// Two hits of a run never play the same one straight after each other.
    /// Where a run begins, that holds for three alternates or more; with two,
    /// the last of one run and the first of the next may be the same. (So
    /// they may in a strength that was struck only once in a whole run.)
    #[must_use]
    pub fn alternate(&self, of: usize, same: impl Fn(u8) -> bool) -> usize {
        self.place(of, |place| place, same)
    }

    /// Which alternate it plays where they take their turns in `order`, each
    /// in it more than once. `None`: there is no order.
    ///
    /// Two hits play different ones as [`alternate`](Turn::alternate) says,
    /// if neighbours in the order do.
    #[must_use]
    pub fn in_order(&self, order: &[u8], same: impl Fn(u8) -> bool) -> Option<u8> {
        order.get(self.place(order.len(), |place| order.get(place), same)).copied()
    }

    /// Its place among `of`, each of which `plays` something.
    fn place<P: PartialEq>(&self, of: usize, plays: impl Fn(usize) -> P, same: impl Fn(u8) -> bool) -> usize {
        if of < 2 {
            return 0;
        }
        let (count, turn) = self.run.counted(of, &same);
        if count > 0 {
            return turn;
        }
        let (count, next) = self.before.counted(of, &same);
        let last = plays((next + of - 1) % of);
        if count == 0 || last != plays(turn) {
            return turn;
        }
        // Neither the one before nor the one after, where there is another.
        let after = plays((turn + 1) % of);
        let mut others = (2..of).map(|on| (turn + on) % of);
        let free = others.find(|&place| {
            let this = plays(place);
            this != last && this != after
        });
        free.unwrap_or(turn)
    }

    /// As an instrument hears it that plays each velocity as `played` says:
    /// `None`, not at all.
    #[must_use]
    pub fn heard(&self, played: impl Fn(u8) -> Option<u8>) -> Turn {
        let heard = |run: &Run| {
            let velocities = run.velocities().iter().filter_map(|velocity| played(*velocity));
            velocities.fold(
                Run {
                    first: run.first,
                    ..Run::default()
                },
                Run::with,
            )
        };
        Turn {
            run: heard(&self.run),
            before: heard(&self.before),
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::{vec, vec::Vec};

    use super::*;

    const ALL: fn(u8) -> bool = |_| true;

    /// The turns of hits struck at `velocities`, runs beginning where
    /// `begins` has a number (and where one is full, from `7`).
    fn turns(velocities: &[u8], begins: impl Fn(usize) -> Option<u16>) -> Vec<Turn> {
        let mut turns = vec![Turn::first(begins(0).unwrap_or(0))];
        for (at, velocity) in (1..velocities.len()).zip(velocities) {
            let last = turns[at - 1];
            turns.push(match begins(at) {
                Some(number) => last.again(*velocity, number),
                None => last.next(*velocity).unwrap_or_else(|| last.again(*velocity, 7)),
            });
        }
        turns
    }

    #[test]
    fn a_run_takes_turns_from_its_number() {
        let heard: Vec<usize> = turns(&[100; 6], |_| None).iter().map(|turn| turn.alternate(4, ALL)).collect();
        assert_eq!(heard, [0, 1, 2, 3, 0, 1]);
        let from_two = turns(&[100; 3], |at| (at == 0).then_some(2));
        assert_eq!(from_two.iter().map(|turn| turn.alternate(4, ALL)).collect::<Vec<_>>(), [2, 3, 0]);
        assert_eq!(from_two[2].number(), 4);
    }

    /// Every way to begin a run, on every pool: the same one is never played
    /// twice in a row with three or more, and with two only at the beginning.
    #[test]
    fn no_two_in_a_row_are_the_same_where_there_are_three() {
        for of in 2..=9 {
            for (first, second) in (0..9).flat_map(|first| (0..9).map(move |second| (first, second))) {
                let hits = turns(&[90; 60], |at| match at {
                    0 => Some(first),
                    14 => Some(second),
                    _ => None,
                });
                let heard: Vec<usize> = hits.iter().map(|turn| turn.alternate(of, ALL)).collect();
                for (at, pair) in (1..).zip(heard.windows(2)) {
                    let begins = hits[at].run.hits == 0;
                    assert!(pair[0] != pair[1] || (of == 2 && begins), "{of} alternates, hit {at}: {heard:?}");
                }
            }
        }
    }

    /// Alternates in an order that has each several times, as a library's own
    /// script goes through them.
    #[test]
    fn no_two_in_a_row_are_the_same_in_an_order() {
        const ORDER: [u8; 16] = [1, 2, 3, 4, 2, 1, 4, 3, 1, 4, 3, 2, 1, 4, 2, 3];
        for (first, second) in (0..16).flat_map(|first| (0..16).map(move |second| (first, second))) {
            let hits = turns(&[90; 40], |at| match at {
                0 => Some(first),
                14 => Some(second),
                _ => None,
            });
            let heard: Vec<u8> = hits.iter().filter_map(|turn| turn.in_order(&ORDER, ALL)).collect();
            assert!(heard.len() == 40 && heard.windows(2).all(|pair| pair[0] != pair[1]), "{heard:?}");
        }
        assert_eq!(Turn::first(5).in_order(&[], ALL), None);
    }

    /// An accent on every fourth hit, with four alternates: a plain count
    /// would give every accent the same one.
    #[test]
    fn each_strength_takes_its_own_turns() {
        let velocities: Vec<u8> = (0..16).map(|at| if at % 4 == 0 { 120 } else { 40 }).collect();
        let hits = turns(&velocities, |_| None);
        let of = |hard: bool, pool: usize| -> Vec<usize> {
            let same = |velocity: u8| (velocity > 64) == hard;
            let these = hits.iter().zip(&velocities).filter(|(_, velocity)| same(**velocity));
            these.map(|(turn, _)| turn.alternate(pool, same)).collect()
        };
        assert_eq!(of(true, 4), [0, 1, 2, 3]);
        assert_eq!(of(false, 3), [0, 1, 2, 0, 1, 2, 0, 1, 2, 0, 1, 2]);
    }

    #[test]
    fn a_run_ends_when_it_is_full() {
        let hits = turns(&[1; 50], |_| None);
        let begins: Vec<usize> = (0..50).filter(|&at| hits[at].run.hits == 0).collect();
        assert_eq!(begins, [0, 24, 48]);
    }

    #[test]
    fn what_an_instrument_leaves_out_isnt_counted() {
        let hits = turns(&[20, 100, 20, 100, 20], |_| None);
        let heard = hits[4].heard(|velocity| (velocity > 64).then_some(velocity / 2));
        assert_eq!(heard.alternate(5, |velocity| velocity == 50), 2);
        assert_eq!(hits[4].alternate(5, ALL), 4);
    }

    #[test]
    fn one_recording_or_none_is_no_choice() {
        assert_eq!(Turn::first(5).alternate(0, ALL), 0);
        assert_eq!(Turn::first(5).alternate(1, ALL), 0);
    }
}
