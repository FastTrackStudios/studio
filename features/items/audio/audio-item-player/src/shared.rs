//! Which of a file's windows each of a track's clips is read through.
//!
//! A window's ring follows one place in its file: where the clip under the
//! playhead reads, a few seconds ahead ([`Window::offer`]). Clips that play
//! the file on from each other (a take cut up, drum slices moved a little to
//! the grid) are read through one: what the next plays is in the ring before
//! the last ends. A clip cut from somewhere else in the file is not, and
//! was silent at its start until the reader had been there. It gets a
//! window nothing near it in the song reads through, so its start is read
//! while the clip before it still plays.
//!
//! A window is free again a second after its last clip ends: cuts
//! back and forth between far places take turns with two, however many there
//! are. Cuts much shorter than a second need more, up to [`MOST`]; past
//! that, a clip gets the one free the longest.
//!
//! A clip that is where it was at the last follow keeps the window it had,
//! and is given it before any other clip is placed: one edited or put in
//! near it in the song, before it or after, goes round it. The one playing
//! is never moved to a window that hasn't read it for an edit to another.

use std::{collections::HashMap, sync::Arc};

use item::ItemId;
use media::{MediaId, MediaStore as _, MediaStoreRef, Way, Window};

use crate::Landing;

/// The most windows a track holds onto one file, a megabyte a channel each.
pub(crate) const MOST: usize = 8;

/// Which clip it was, from one follow to the next: its item, where it
/// starts in the song, and the file's frame it reads there.
type Was = (ItemId, i64, u64);

fn was(clip: &Landing) -> Was {
    (clip.item, clip.start, clip.frame(0).unwrap_or(0))
}

/// One of a file's windows, and the clips read through it.
pub(crate) struct Shared {
    window: Arc<Window>,
    /// Those read through it when the track was last followed, in order.
    had: Vec<Was>,
    /// Which of the landings are read through it, in the song's order.
    clips: Vec<usize>,
    /// The same, for the next follow.
    has: Vec<Was>,
    /// The longest of them, frames.
    longest: i64,
}

impl Shared {
    pub(crate) fn new(window: Arc<Window>) -> Shared {
        Shared {
            window,
            had: Vec::new(),
            clips: Vec::new(),
            has: Vec::new(),
            longest: 0,
        }
    }

    /// The same window as the track is followed again.
    pub(crate) fn again(mut self) -> Shared {
        self.has.sort_unstable();
        Shared {
            had: self.has,
            ..Shared::new(self.window)
        }
    }

    pub(crate) fn window(&self) -> Arc<Window> {
        self.window.clone()
    }

    /// Whether `clip` was read through it, where it is now or (not
    /// `unmoved`) anywhere.
    fn had(&self, clip: &Landing, unmoved: bool) -> bool {
        if unmoved {
            self.had.binary_search(&was(clip)).is_ok()
        } else {
            self.had.binary_search_by_key(&clip.item, |had| had.0).is_ok()
        }
    }

    /// Those of its clips, of `all`, that play less than `ahead` frames
    /// before or after `clip` does, or with it.
    fn near<'a>(&'a self, all: &'a [Landing], clip: &Landing, ahead: i64) -> impl Iterator<Item = &'a Landing> + use<'a> {
        let (from, until) = (clip.start - ahead, clip.end() + ahead);
        let longest = self.longest;
        let before = self.clips.partition_point(|n| all[*n].start < until);
        self.clips[..before]
            .iter()
            .rev()
            .map(move |n| &all[*n])
            .take_while(move |near| near.start + longest > from)
            .filter(move |near| near.end() > from)
    }

    /// Whether `clip` can be read through it beside those near it.
    fn takes(&self, all: &[Landing], clip: &Landing, ahead: i64) -> bool {
        self.near(all, clip, ahead).all(|near| {
            let (first, next) = if near.start <= clip.start { (near, clip) } else { (clip, near) };
            goes_on(&self.window, first, next)
        })
    }

    fn free(&self, all: &[Landing], clip: &Landing, ahead: i64) -> bool {
        self.near(all, clip, ahead).next().is_none()
    }

    /// Read the `n`th of `all` through it.
    fn give(&mut self, all: &[Landing], n: usize) {
        let clip = &all[n];
        let at = self.clips.partition_point(|n| all[*n].start <= clip.start);
        self.clips.insert(at, n);
        self.has.push(was(clip));
        self.longest = self.longest.max(clip.length);
    }
}

/// Whether `next`, which starts no sooner than `clip`, reads where `window`
/// is while `clip` plays through it: at its start, and as long as both do.
fn goes_on(window: &Window, clip: &Landing, next: &Landing) -> bool {
    let reads = |landing: &Landing, at: i64| landing.frame(at - landing.start).unwrap_or(0) as i64;
    [next.start, clip.end().min(next.end()).max(next.start)]
        .into_iter()
        .all(|at| window.reaches(reads(next, at) - reads(clip, at)))
}

/// Give each of `landings` that has its file's first window of `shared` the
/// one of the file's it's read through, opening more from `media` as far as
/// they're needed and letting go of what nothing reads through. A window is
/// free `ahead` frames after its last clip ends, and until as long before
/// its next starts.
pub(crate) fn share(shared: &mut HashMap<MediaId, Vec<Shared>>, landings: &mut [Landing], media: &MediaStoreRef, ahead: i64) {
    let all: &[Landing] = landings;
    let mut order: Vec<usize> = (0..all.len()).collect();
    // One of a window of its own (a reversed one) isn't in these.
    order.retain(|n| {
        let first = shared.get(&all[*n].source).and_then(|windows| windows.first());
        first.is_some_and(|first| Arc::ptr_eq(&first.window, &all[*n].window))
    });
    order.sort_by_key(|n| all[*n].start);
    // First those that are where they were, then those that moved, each
    // where it was read through, if it goes there with those placed so far.
    // With no more windows to be had, one that hasn't moved stays anyway:
    // another would be no better, and hasn't read it.
    for unmoved in [true, false] {
        order.retain(|n| {
            let clip = &all[*n];
            let Some(windows) = shared.get_mut(&clip.source) else {
                return false;
            };
            let stays = unmoved && windows.len() >= MOST;
            let had = windows
                .iter_mut()
                .find(|one| one.had(clip, unmoved) && (stays || one.takes(all, clip, ahead)));
            match had {
                Some(one) => {
                    one.give(all, *n);
                    false
                }
                None => true,
            }
        });
    }
    // Then the rest: where one near it is read, else a free one, else a new.
    for n in order {
        let clip = &all[n];
        let Some(windows) = shared.get_mut(&clip.source) else { continue };
        let place = windows
            .iter()
            .position(|one| !one.free(all, clip, ahead) && one.takes(all, clip, ahead))
            .or_else(|| windows.iter().position(|one| one.free(all, clip, ahead)));
        let place = place.unwrap_or_else(|| {
            let opened = (windows.len() < MOST).then(|| {
                // Not from the file's very start: there the store may give
                // the one it made ready, which is the first.
                let from = clip.frame(0).unwrap_or(0).max(1);
                media.stream(clip.source.clone(), from, Way::FORWARD)
            });
            if let Some(window) = opened.flatten() {
                windows.push(Shared::new(window));
                return windows.len() - 1;
            }
            // The one whose clips are the furthest from it.
            let into = |near: &Landing| (near.end() - clip.start).min(clip.end() - near.start);
            let most = |one: &Shared| one.near(all, clip, ahead).map(into).max();
            (0..windows.len()).min_by_key(|place| most(&windows[*place])).unwrap_or(0)
        });
        if let Some(one) = windows.get_mut(place) {
            one.give(all, n);
        }
    }
    shared.retain(|_, windows| {
        windows.retain(|one| !one.clips.is_empty());
        !windows.is_empty()
    });
    for one in shared.values().flatten() {
        for n in &one.clips {
            landings[*n].window = one.window.clone();
        }
    }
}
