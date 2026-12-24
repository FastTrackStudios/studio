//! A read asked of the engine again and again, as what it's about changes:
//! one on its way at a time, the newest next, a stale answer never shown.

use editing::EditQuery;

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
}

impl Asking {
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
    use editing::EditGroupId;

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
}
