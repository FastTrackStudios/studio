//! Which tracks are live (old Studio's `render/graph.rs` `live_set` and
//! `render/part.rs` `Side` at `6985ad98f`): a track that plays live (armed
//! and monitoring, played now, just edited) and everything it feeds, its
//! folder through its parent send and the tracks it sends to, on to the
//! master. The rest only play back what is recorded, and can be rendered
//! ahead of the playhead.

/// A track as the live set sees it, in the song's order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Routed {
    /// Its folder's place, and whether it sends to it.
    pub parent: Option<usize>,
    pub parent_send: bool,
    /// The places of the tracks it sends to (keys too).
    pub sends: Vec<usize>,
    /// It plays live itself.
    pub plays_live: bool,
}

/// Each track's place in the live set: the tracks that play live and
/// everything they feed.
#[must_use]
pub fn live_set(tracks: &[Routed]) -> Vec<bool> {
    let mut live: Vec<bool> = tracks.iter().map(|t| t.plays_live).collect();
    let mut todo: Vec<usize> = (0..tracks.len()).filter(|&i| live[i]).collect();
    while let Some(i) = todo.pop() {
        let track = &tracks[i];
        let parent = track.parent.filter(|_| track.parent_send);
        for next in parent.into_iter().chain(track.sends.iter().copied()) {
            if let Some(slot) = live.get_mut(next)
                && !*slot
            {
                *slot = true;
                todo.push(next);
            }
        }
    }
    live
}

/// One number for which tracks are live, by their ids and places: two
/// renders agree on it exactly when a feed from one lands on the right
/// buses of the other.
#[must_use]
pub fn live_print(ids: &[u64], live: &[bool]) -> u64 {
    // FNV-1a over (place, id) of each live track: the same on every run.
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for (place, id) in ids
        .iter()
        .enumerate()
        .filter(|(place, _)| live.get(*place).copied().unwrap_or(false))
    {
        for byte in (place as u64).to_le_bytes().into_iter().chain(id.to_le_bytes()) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash
}

/// Which tracks a render covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// Every track: a render as there always was.
    Whole,
    /// The tracks not live; what they hand the live ones left in a feed.
    Ahead,
    /// The live tracks, each bus started from the feed.
    Live,
}

impl Side {
    /// Whether this render runs track `place`, `live` marking the live set.
    #[must_use]
    pub fn covers(self, live: &[bool], place: usize) -> bool {
        let is_live = live.get(place).copied().unwrap_or(false);
        match self {
            Side::Whole => true,
            Side::Ahead => !is_live,
            Side::Live => is_live,
        }
    }
}
