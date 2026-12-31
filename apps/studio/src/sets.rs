//! The setlists open in this Studio, and the one shown: what the setlist
//! bar draws and its switcher lists. The engine plays one setlist's one
//! song at a time (its performer); the others open here are **remembered,
//! not loaded**: each keeps its current song and where every song of it
//! was left, so switching back loads that song and puts the playhead where
//! it was. Nothing of a setlist not shown is in memory but those numbers.
//!
//! Every change is the setlist contract's own action (`perform.*`), so the
//! bar, keys, the menu and MCP do the same by name:
//!
//! - `perform.open_setlist {setlist}`: opens it (or, open already, switches
//!   to it), its remembered song loaded and played from where it was left;
//!   `{setlist, from}` loads that entry instead.
//! - `perform.close_setlist`: closes the one shown; the last one opened
//!   before it is shown.
//! - `perform.next_song`, `previous_song`, `go_to_song {entry}`: within
//!   the one shown.
//!
//! [`Sets::before`] and [`Sets::after`] are pure: what to do around the
//! engine's performer, given what it said. The hub runs them.

use std::collections::BTreeMap;

use setlist::{EntryId, PerformAction, PerformError, Performance, SetlistId};

/// One setlist open here.
#[derive(Debug, Clone, PartialEq)]
pub struct Open {
    pub id: SetlistId,
    /// The song loaded when it was last shown.
    pub current: Option<EntryId>,
    /// Where each of its songs was left, seconds.
    pub left_at: BTreeMap<EntryId, f64>,
}

/// The setlists open, in the order they were opened, and the one shown.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sets {
    pub open: Vec<Open>,
    pub shown: Option<SetlistId>,
}

/// What to do before the engine's performer is told.
#[derive(Debug, Clone, PartialEq)]
pub enum Before {
    /// Tell it this (the action, or what it comes to here).
    Perform(PerformAction),
    /// Close what's shown, then open this one (another stays open).
    CloseThenOpen(PerformAction),
}

impl Sets {
    pub fn shown(&self) -> Option<&Open> {
        let shown = self.shown.as_ref()?;
        self.open.iter().find(|open| &open.id == shown)
    }

    fn shown_mut(&mut self) -> Option<&mut Open> {
        let shown = self.shown.clone()?;
        self.open.iter_mut().find(|open| open.id == shown)
    }

    /// The song loaded now was at `at` seconds: remembered for when it's left.
    pub fn leave(&mut self, at: f64) {
        if let Some(open) = self.shown_mut()
            && let Some(current) = open.current
        {
            open.left_at.insert(current, at);
        }
    }

    /// What `action` comes to: opening one open already loads its
    /// remembered song; closing with another open opens that one after.
    pub fn before(&self, action: PerformAction) -> Before {
        match action {
            PerformAction::OpenSetlist { setlist, from: None } => {
                let from = self.open.iter().find(|open| open.id == setlist).and_then(|open| open.current);
                Before::Perform(PerformAction::OpenSetlist { setlist, from })
            }
            PerformAction::CloseSetlist => match self.open.iter().rev().find(|open| Some(&open.id) != self.shown.as_ref()) {
                Some(next) => Before::CloseThenOpen(PerformAction::OpenSetlist {
                    setlist: next.id.clone(),
                    from: next.current,
                }),
                None => Before::Perform(PerformAction::CloseSetlist),
            },
            other => Before::Perform(other),
        }
    }

    /// The performer did `action` and now says `performance`: what's open
    /// and shown follows. Gives where to put the playhead in the song now
    /// loaded, when it was left somewhere (a setlist switched back to).
    pub fn after(&mut self, action: &PerformAction, performance: Option<&Performance>) -> Option<f64> {
        if let PerformAction::CloseSetlist = action
            && let Some(shown) = self.shown.take()
        {
            self.open.retain(|open| open.id != shown);
        }
        let performance = performance?;
        if !self.open.iter().any(|open| open.id == performance.setlist) {
            self.open.push(Open {
                id: performance.setlist.clone(),
                current: None,
                left_at: BTreeMap::new(),
            });
        }
        self.shown = Some(performance.setlist.clone());
        let shown = self.shown_mut()?;
        shown.current = Some(performance.current);
        // Switched back to a setlist: its song from where it was left.
        match action {
            PerformAction::OpenSetlist { .. } => shown.left_at.get(&performance.current).copied(),
            _ => None,
        }
    }
}

/// Where the song `asked` came to is put, `left` where it was left: a song
/// asked for by its number starts at its start.
pub fn put_at(asked: &PerformAction, left: Option<f64>) -> Option<f64> {
    left.filter(|_| !matches!(asked, PerformAction::OpenSetlist { from: Some(_), .. }))
}

/// `step`, that `asked` came to, done by `perform`: a setlist whose
/// remembered song isn't in it any more opens at its first.
///
/// # Errors
///
/// What `perform` refuses.
pub fn perform(
    step: &PerformAction,
    asked: &PerformAction,
    mut perform: impl FnMut(PerformAction) -> Result<(), PerformError>,
) -> Result<(), PerformError> {
    let done = perform(step.clone());
    match (&done, step) {
        (
            Err(PerformError::NoSuchEntry { .. } | PerformError::NotHere { .. } | PerformError::NotASong { .. }),
            PerformAction::OpenSetlist { setlist, from: Some(_) },
        ) if step != asked => perform(PerformAction::OpenSetlist {
            setlist: setlist.clone(),
            from: None,
        }),
        _ => done,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_set_whose_remembered_song_is_gone_opens_at_its_first() {
        let opened = |from| PerformAction::OpenSetlist {
            setlist: SetlistId("a".into()),
            from,
        };
        let engine = |step: PerformAction| match step {
            PerformAction::OpenSetlist { from: Some(entry), .. } => Err(PerformError::NoSuchEntry { entry }),
            _ => Ok(()),
        };
        let three = opened(Some(EntryId(3)));
        assert_eq!(perform(&three, &opened(None), engine), Ok(()));
        assert!(perform(&three, &three, engine).is_err(), "asked for by its number");
    }
    use setlist::Hearing;

    fn performance(setlist: &str, current: u64) -> Performance {
        Performance {
            setlist: SetlistId(setlist.into()),
            current: EntryId(current),
            live: false,
            hearing: Hearing::default(),
            playable: vec![EntryId(1), EntryId(2)],
            vamping: None,
            queued: None,
            stems: Vec::new(),
            pad: setlist::Pad::default(),
            nudge_percent: 0.0,
        }
    }

    fn open(setlist: &str) -> PerformAction {
        PerformAction::OpenSetlist {
            setlist: SetlistId(setlist.into()),
            from: None,
        }
    }

    #[test]
    fn opening_a_setlist_shows_it_and_keeps_the_others_open() {
        let mut sets = Sets::default();
        sets.after(&open("a"), Some(&performance("a", 1)));
        sets.after(&open("b"), Some(&performance("b", 2)));
        assert_eq!(sets.open.iter().map(|o| o.id.0.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(sets.shown, Some(SetlistId("b".into())));
    }

    #[test]
    fn switching_back_loads_its_song_from_where_it_was_left() {
        let mut sets = Sets::default();
        sets.after(&open("a"), Some(&performance("a", 1)));
        sets.after(&PerformAction::NextSong, Some(&performance("a", 2)));
        sets.leave(42.0);
        sets.after(&open("b"), Some(&performance("b", 1)));
        assert_eq!(
            sets.before(open("a")),
            Before::Perform(PerformAction::OpenSetlist {
                setlist: SetlistId("a".into()),
                from: Some(EntryId(2))
            })
        );
        assert_eq!(sets.after(&open("a"), Some(&performance("a", 2))), Some(42.0));
    }

    #[test]
    fn a_song_asked_for_by_its_number_starts_at_its_start() {
        let mut sets = Sets::default();
        sets.after(&open("a"), Some(&performance("a", 2)));
        sets.leave(42.0);
        sets.after(&open("b"), Some(&performance("b", 1)));
        let second = PerformAction::OpenSetlist {
            setlist: SetlistId("a".into()),
            from: Some(EntryId(2)),
        };
        assert_eq!(put_at(&second, sets.after(&second, Some(&performance("a", 2)))), None);
        assert_eq!(put_at(&open("a"), Some(42.0)), Some(42.0), "the set switched back to");
        assert_eq!(put_at(&PerformAction::CloseSetlist, Some(42.0)), Some(42.0));
    }

    #[test]
    fn a_new_setlist_starts_from_its_start() {
        let mut sets = Sets::default();
        assert_eq!(sets.before(open("a")), Before::Perform(open("a")));
        assert_eq!(sets.after(&open("a"), Some(&performance("a", 1))), None);
    }

    #[test]
    fn closing_the_one_shown_shows_the_last_other_open() {
        let mut sets = Sets::default();
        sets.after(&open("a"), Some(&performance("a", 2)));
        sets.after(&open("b"), Some(&performance("b", 1)));
        assert_eq!(
            sets.before(PerformAction::CloseSetlist),
            Before::CloseThenOpen(PerformAction::OpenSetlist {
                setlist: SetlistId("a".into()),
                from: Some(EntryId(2))
            })
        );
        sets.after(&PerformAction::CloseSetlist, None);
        assert_eq!(sets.open.len(), 1);
        assert_eq!(sets.shown, None);
    }

    #[test]
    fn closing_the_last_closes_it() {
        let mut sets = Sets::default();
        sets.after(&open("a"), Some(&performance("a", 1)));
        assert_eq!(
            sets.before(PerformAction::CloseSetlist),
            Before::Perform(PerformAction::CloseSetlist)
        );
        sets.after(&PerformAction::CloseSetlist, None);
        assert!(sets.open.is_empty() && sets.shown.is_none());
    }

    #[test]
    fn a_song_left_is_remembered_by_its_setlist() {
        let mut sets = Sets::default();
        sets.after(&open("a"), Some(&performance("a", 1)));
        sets.leave(12.5);
        assert_eq!(sets.shown().unwrap().left_at.get(&EntryId(1)), Some(&12.5));
    }
}
