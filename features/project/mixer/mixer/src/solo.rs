//! What each track does while something is soloed: the old engine's rule
//! (`render/graph.rs`, `solo_pass`, `solo_mask` and `with_keys`, at
//! `6985ad98f`), over the routing graph of folders and unmuted sends. A
//! send into a track's channels 3 and up is a key (a gate's sidechain, as
//! the graph wires it): never heard, so not a route, and a key whose
//! track passes feeds it ([`with_keys`]).

use alloc::{collections::VecDeque, vec, vec::Vec};

use routing::{Routing, Send};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::Tracks;

/// What a track does while something is soloed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Pass {
    /// Silent: not part of what's soloed.
    Off,
    /// Plays as it always does: what's soloed, what's inside it, and its
    /// way to the master.
    On,
    /// Plays into what it sends to and nowhere else: its sends run, its
    /// folder doesn't hear it. A soloed bus hears what feeds it, and what
    /// feeds it isn't heard beside it.
    Feed,
    /// Soloed with no way of its own to be heard (no parent send, no
    /// hardware out, no send): put straight to the master, so a solo is a
    /// listen.
    Monitor,
}

/// Each track's pass in track order, or `None` when nothing is soloed. A
/// `safe` track is heard whatever is soloed ([`with_safe`]).
pub(crate) fn passes(tracks: &Tracks, routing: &Routing, soloed: &[bool], safe: &[bool]) -> Option<Vec<Pass>> {
    if !soloed.iter().any(|soloed| *soloed) {
        return None;
    }
    let all = tracks.all();
    let parents: Vec<Option<usize>> = all
        .iter()
        .map(|track| track.parent.and_then(|parent| tracks.index_of(parent)))
        .collect();
    let to = |key: bool| -> Vec<Vec<usize>> {
        all.iter()
            .map(|track| {
                routing
                    .sends_from(track.id)
                    .filter(|send| !send.muted && is_key(send) == key)
                    .filter_map(Send::to_track_id)
                    .filter_map(|to| tracks.index_of(to))
                    .collect()
            })
            .collect()
    };
    let (sends, keys) = (to(false), to(true));
    let heard = with_safe(mask(&parents, &sends, soloed), &parents, &sends, safe);
    let mut pass = with_keys(heard, &parents, &keys, &sends);
    for (n, track) in all.iter().enumerate() {
        let hardware = routing.sends_from(track.id).any(|send| send.to_track_id().is_none());
        if soloed[n] && !routing.parent_send(track.id) && !hardware && sends[n].is_empty() {
            pass[n] = Pass::Monitor;
        }
    }
    Some(pass)
}

/// Whether `send` keys its destination (into its channels 3 and up: a
/// sidechain) rather than being heard there.
fn is_key(send: &Send) -> bool {
    matches!(send.to, routing::Destination::Track { channels, .. } if channels.start >= 2)
}

impl Pass {
    /// Whether the track is heard or feeds something heard.
    const fn passes(self) -> bool {
        !matches!(self, Pass::Off)
    }
}

/// The tracks a solo never silences, heard beside it: each plays, with what's
/// inside it, and so does its way to the master (the folder it's in, where
/// it sends). What else is on that way stays as the solo left it.
fn with_safe(mut pass: Vec<Pass>, parents: &[Option<usize>], sends: &[Vec<usize>], safe: &[bool]) -> Vec<Pass> {
    let held = |j: usize| safe[j] || inside(parents, j, safe);
    // One that only feeds what's soloed isn't heard by itself: it is now.
    let silent = |pass: Pass| matches!(pass, Pass::Off | Pass::Feed);
    let mut queue: VecDeque<usize> = (0..pass.len()).filter(|&j| held(j) && silent(pass[j])).collect();
    for &j in &queue {
        pass[j] = Pass::On;
    }
    while let Some(j) = queue.pop_front() {
        for to in parents[j].into_iter().chain(sends[j].iter().copied()) {
            if !pass[to].passes() {
                pass[to] = Pass::On;
                queue.push_back(to);
            }
        }
    }
    pass
}

/// Whether `j` is inside, at any depth, a track `of` marks. Folders are a
/// tree (`Tracks` keeps them one), so this ends.
fn inside(parents: &[Option<usize>], j: usize, of: &[bool]) -> bool {
    core::iter::successors(parents[j], |&at| parents[at]).any(|at| of[at])
}

/// The tracks that key a passing track feed it, with everything inside
/// them and whatever sends into them (old `with_keys`, `render/graph.rs:266`,
/// and a track sending its sound to a key track, which keys with it): a key is never heard (it
/// goes to channels 3 and up), so a solo can't be about it, and silencing
/// it by the solo would shut the gate it keys: soloing a kick mic mustn't
/// silence the kick because its trigger wasn't soloed. A key is
/// [`Pass::Feed`]; what's inside a folder of keys sums into it, so is
/// [`Pass::On`].
fn with_keys(mut pass: Vec<Pass>, parents: &[Option<usize>], keys: &[Vec<usize>], sends: &[Vec<usize>]) -> Vec<Pass> {
    let n = pass.len();
    let mut keying = vec![false; n];
    let mut changed = true;
    while changed {
        changed = false;
        for i in 0..n {
            if keying[i] || pass[i].passes() {
                continue;
            }
            let keys_a_pass = keys[i].iter().any(|&d| pass[d].passes() || keying[d]);
            let in_a_key = parents[i].is_some_and(|p| keying[p]);
            // What a key track hears, it keys with: the Coco mix's snare
            // trigger takes the top mic's pre-FX sound and keys the bottom
            // mic's gate; with the top mic left silent, the gate never opened.
            let feeds_a_key = sends[i].iter().any(|&d| keying[d]);
            if keys_a_pass || in_a_key || feeds_a_key {
                keying[i] = true;
                changed = true;
            }
        }
    }
    for i in 0..n {
        if keying[i] {
            pass[i] = if parents[i].is_some_and(|p| keying[p]) {
                Pass::On
            } else {
                Pass::Feed
            };
        }
    }
    pass
}

/// The solo mask (`solo_mask`):
///
/// - a soloed track plays, and so does everything inside it (soloing a
///   folder solos what's in it);
/// - so does every track on the way from those to the master: folders,
///   and where their unmuted sends go, and on from there. A track on that
///   path isn't soloed itself: what else feeds the same bus stays silent;
/// - whatever sends into a soloed track (again and again: a stem into a
///   bus into a soloed mix bus) plays into it and only into it
///   ([`Pass::Feed`]), and so does whatever sends into a track inside a
///   soloed folder (soloing a mix bus whose buses are inside it: the stems
///   sending to those buses feed it). What's inside such a feeder plays
///   into it as usual.
fn mask(parents: &[Option<usize>], sends: &[Vec<usize>], soloed: &[bool]) -> Vec<Pass> {
    let n = parents.len();
    let inside = |j: usize, of: &[bool]| inside(parents, j, of);
    // Soloed, or inside what's soloed: what sends there feeds the solo.
    let held: Vec<bool> = (0..n).map(|j| soloed[j] || inside(j, soloed)).collect();
    let mut feeds = vec![false; n];
    let mut changed = true;
    while changed {
        changed = false;
        for i in 0..n {
            if !held[i] && !feeds[i] && sends[i].iter().any(|&to| held[to] || feeds[to]) {
                feeds[i] = true;
                changed = true;
            }
        }
    }
    let mut on = held;
    let mut queue: VecDeque<usize> = (0..n).filter(|&i| on[i]).collect();
    while let Some(i) = queue.pop_front() {
        for to in parents[i].into_iter().chain(sends[i].iter().copied()) {
            if !on[to] {
                on[to] = true;
                queue.push_back(to);
            }
        }
    }
    (0..n)
        .map(|j| {
            if on[j] {
                Pass::On
            } else if feeds[j] {
                Pass::Feed
            } else if inside(j, &feeds) {
                Pass::On
            } else {
                Pass::Off
            }
        })
        .collect()
}

/// Ported from `render/graph.rs`'s tests, word for word in what they check.
#[cfg(test)]
mod tests {
    use super::*;

    /// The live-bus shape: stems inside instrument folders with their
    /// parent send off, reaching the mix only through a send to a bus in
    /// a separate BUSES folder.
    ///
    /// 0 Drums (folder)   1 Kick -> 5   2 Snare -> 5
    /// 3 Bass  (folder)   4 Bass -> 6
    /// 7 BUSES (folder)   5 Drum bus    6 Bass bus
    fn live_bus() -> (Vec<Option<usize>>, Vec<Vec<usize>>) {
        let parents = vec![None, Some(0), Some(0), None, Some(3), Some(7), Some(7), None];
        let sends = vec![vec![], vec![5], vec![5], vec![], vec![6], vec![], vec![], vec![]];
        (parents, sends)
    }

    fn solo(which: &[usize]) -> Vec<Pass> {
        let (parents, sends) = live_bus();
        let mut soloed = vec![false; parents.len()];
        for &i in which {
            soloed[i] = true;
        }
        mask(&parents, &sends, &soloed)
    }

    fn having(mask: &[Pass], pass: Pass) -> Vec<usize> {
        (0..mask.len()).filter(|&i| mask[i] == pass).collect()
    }

    #[test]
    fn a_soloed_stem_reaches_master_through_its_send() {
        assert_eq!(having(&solo(&[1]), Pass::On), vec![0, 1, 5, 7]);
        assert!(having(&solo(&[1]), Pass::Feed).is_empty());
    }

    #[test]
    fn a_soloed_folder_plays_its_stems_through_their_buses() {
        assert_eq!(having(&solo(&[0]), Pass::On), vec![0, 1, 2, 5, 7]);
    }

    #[test]
    fn a_soloed_bus_hears_what_feeds_it_and_only_through_itself() {
        let mask = solo(&[5]);
        assert_eq!(having(&mask, Pass::On), vec![5, 7]);
        assert_eq!(having(&mask, Pass::Feed), vec![1, 2]);
        assert_eq!(mask[0], Pass::Off);
    }

    /// The Coco mix's MIX BUS: the buses are inside it, the stems send to
    /// the buses. Soloed, it hears every stem through its own buses (its
    /// stem was silent, every stem left Off: they send to a bus inside the
    /// solo, not to the solo itself).
    #[test]
    fn a_soloed_folder_of_buses_hears_what_sends_into_its_buses() {
        let mask = solo(&[7]);
        assert_eq!(having(&mask, Pass::On), vec![5, 6, 7]);
        assert_eq!(having(&mask, Pass::Feed), vec![1, 2, 4]);
        assert_eq!(
            (mask[0], mask[3]),
            (Pass::Off, Pass::Off),
            "the instrument folders don't play beside it"
        );
    }

    #[test]
    fn a_soloed_sub_hears_its_feed_and_nothing_beside() {
        let parents = [None, Some(0), Some(1), Some(1), Some(0)];
        let sends = [vec![], vec![4], vec![], vec![], vec![]];
        let mask = mask(&parents, &sends, &[false, false, false, false, true]);
        assert_eq!(mask, [Pass::On, Pass::Feed, Pass::On, Pass::On, Pass::On]);
    }

    #[test]
    fn a_muted_send_is_not_a_route() {
        let (parents, mut sends) = live_bus();
        sends[1].clear();
        let mut soloed = vec![false; parents.len()];
        soloed[1] = true;
        assert_eq!(having(&mask(&parents, &sends, &soloed), Pass::On), vec![0, 1]);
    }

    /// The Coco mix's snare: Top (0) sends its pre-FX sound to Trig (1),
    /// whose send keys Bottom's (2) gate. Soloing Bottom, Trig feeds the
    /// key and so does Top, through Trig only: the gate hears its key.
    #[test]
    fn a_track_sending_into_a_key_track_feeds_the_key() {
        let parents = [None, None, None];
        let sends = [vec![1], vec![], vec![]];
        let keys = [vec![], vec![2], vec![]];
        let soloed = [false, false, true];
        let pass = with_keys(mask(&parents, &sends, &soloed), &parents, &keys, &sends);
        assert_eq!(pass, [Pass::Feed, Pass::Feed, Pass::On]);
    }

    /// A reverb kept safe in its folder is heard under a soloed stem: its
    /// folder plays it, and nothing else in there with it.
    #[test]
    fn a_safe_track_is_heard_through_its_folder_and_alone() {
        // 0 vocal   1 effects (folder)   2 reverb   3 delay   4 bus
        let parents = [None, None, Some(1), Some(1), None];
        let sends = [vec![], vec![4], vec![], vec![], vec![]];
        let soloed = [true, false, false, false, false];
        let safe = |which: usize| {
            let safe: Vec<bool> = (0..5).map(|j| j == which).collect();
            with_safe(mask(&parents, &sends, &soloed), &parents, &sends, &safe)
        };
        assert_eq!(safe(2), [Pass::On, Pass::On, Pass::On, Pass::Off, Pass::On]);
        assert_eq!(safe(1), [Pass::On; 5], "a safe folder keeps what's in it");
        // The bus soloed: the effects feed it, and kept safe are heard beside it.
        let soloed = [false, false, false, false, true];
        let safe = [false, true, false, false, false];
        let heard = with_safe(mask(&parents, &sends, &soloed), &parents, &sends, &safe);
        assert_eq!((heard[1], heard[4]), (Pass::On, Pass::On));
    }
}
