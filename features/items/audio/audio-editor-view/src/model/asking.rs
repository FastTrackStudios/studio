//! A read asked of the engine again and again, as what it's about changes:
//! one on its way at a time, the newest next, a stale answer never shown.

use std::sync::atomic::{AtomicU64, Ordering};

use editing::{EditGroupId, EditQuery};

/// The group `query` is about, of those asked here.
fn group_of(query: &EditQuery) -> Option<EditGroupId> {
    match query {
        EditQuery::Judge { group, .. } | EditQuery::Audit { group, .. } => Some(*group),
        EditQuery::Preview { request, .. } => Some(request.group()),
        _ => None,
    }
}

/// One read's asks.
#[derive(Debug, Default)]
pub struct Asking {
    /// What's wanted, and its number; an answer older than `floor` says
    /// nothing of the project as it is.
    wanted: Option<EditQuery>,
    number: u64,
    floor: u64,
    /// On its way.
    out: Option<u64>,
    /// Which group the last two sent are about: the one on its way, and the
    /// last that came back.
    about: [Option<(u64, EditGroupId)>; 2],
}

impl Asking {
    /// An editor's own, just opened: no answer to another's, read before or
    /// still on its way, has a number of this one's.
    #[must_use]
    pub fn opened() -> Asking {
        static EDITORS: AtomicU64 = AtomicU64::new(1);
        let number = EDITORS.fetch_add(1, Ordering::Relaxed) << 32;
        Asking {
            number,
            floor: number + 1,
            ..Asking::default()
        }
    }

    /// Whose answer `number` is: none it didn't ask for.
    #[must_use]
    pub fn about(&self, number: u64) -> Option<EditGroupId> {
        self.about
            .iter()
            .flatten()
            .find(|(asked, _)| *asked == number)
            .map(|(_, group)| *group)
    }

    /// Whether [`Asking::want`] would do anything.
    #[must_use]
    pub fn wants(&self, query: Option<&EditQuery>, changed: bool) -> bool {
        changed || self.wanted.as_ref() != query
    }

    /// Whether an answer is still to come.
    #[must_use]
    pub const fn waits(&self) -> bool {
        self.out.is_some()
    }

    /// `query` is what's wanted now, `changed` since the last look: what to
    /// send, if anything.
    pub fn want(&mut self, query: Option<EditQuery>, changed: bool) -> Option<(u64, EditQuery)> {
        if self.wanted == query && !changed {
            return None;
        }
        self.number += 1;
        if changed || query.is_none() {
            self.floor = self.number;
        }
        self.wanted = query;
        self.next()
    }

    /// The one numbered `number` has come back: what to send next.
    pub fn answered(&mut self, number: u64) -> Option<(u64, EditQuery)> {
        if self.out != Some(number) {
            return None;
        }
        self.out = None;
        if number == self.number { None } else { self.next() }
    }

    fn next(&mut self) -> Option<(u64, EditQuery)> {
        if self.out.is_some() {
            return None;
        }
        let query = self.wanted.clone()?;
        self.out = Some(self.number);
        self.about = [group_of(&query).map(|group| (self.number, group)), self.about[0]];
        Some((self.number, query))
    }

    /// Whether answer `number` still says something true: a knob turned
    /// since leaves the last picture up, an edit doesn't.
    #[must_use]
    pub fn shows(&self, number: u64) -> bool {
        self.wanted.is_some() && number >= self.floor
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn about(group: u64) -> Option<EditQuery> {
        Some(EditQuery::Audit {
            group: EditGroupId(group),
            span: None,
        })
    }

    #[test]
    fn one_is_on_its_way_at_a_time_and_only_the_newest_follows() {
        let mut asking = Asking::default();
        assert_eq!(asking.want(about(1), true).map(|(n, _)| n), Some(1));
        assert_eq!(asking.want(about(1), false), None, "the same again asks nothing");
        assert_eq!(asking.want(about(2), false), None, "one is out");
        assert_eq!(asking.want(about(3), false), None);
        assert_eq!(asking.answered(1), Some((3, about(3).unwrap())), "2 is never asked");
        assert!(asking.shows(1), "a setting turned keeps the last picture up");
        assert_eq!(asking.answered(3), None);
        assert_eq!(asking.answered(1), None, "said twice");
    }

    #[test]
    fn an_edit_takes_the_old_answer_down_and_closing_takes_every_one() {
        let mut asking = Asking::default();
        asking.want(about(1), true);
        asking.answered(1);
        assert!(asking.shows(1));
        assert_eq!(
            asking.want(about(1), true).map(|(n, _)| n),
            Some(2),
            "the project changed: asked again"
        );
        assert!(!asking.shows(1) && asking.shows(2));
        assert_eq!(asking.want(None, false), None);
        assert!(!asking.shows(2));
    }

    #[test]
    fn an_answer_is_the_kits_it_was_asked_for_whichever_is_shown_by_then() {
        let mut asking = Asking::default();
        asking.want(about(1), true);
        assert_eq!(asking.about(1), Some(EditGroupId(1)), "as it comes");
        asking.answered(1);
        asking.want(about(2), false);
        assert_eq!(asking.about(1), Some(EditGroupId(1)), "the last list, still the first kit's");
        assert_eq!(asking.about(2), Some(EditGroupId(2)));
    }

    #[test]
    fn an_editor_opened_again_takes_no_answer_the_one_before_asked_for() {
        let (mut before, mut after) = (Asking::opened(), Asking::opened());
        let (old, _) = before.want(about(1), true).expect("asked");
        let (new, _) = after.want(about(2), false).expect("asked");
        assert_eq!((after.about(old), after.shows(old), after.answered(old)), (None, false, None));
        assert_eq!((after.about(new), after.shows(new)), (Some(EditGroupId(2)), true));
    }
}
