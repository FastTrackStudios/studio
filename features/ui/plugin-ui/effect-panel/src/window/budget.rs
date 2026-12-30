//! The drawing thread serves all the effect windows. Give it time to
//! present the moving picture it just finished before starting another.
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;
use web_time::Instant;

/// Shared by the panels in one window. The pause starts after painting,
/// so a slow panel cannot use up the pause while it is still being drawn.
/// A hand never waits, and a meter waits at most one extra reading.
#[derive(Clone, Default)]
pub(super) struct Pictures(Rc<Cell<Option<Instant>>>);

const PAUSE: Duration = Duration::from_millis(2);

impl Pictures {
    pub(super) fn room(&self, now: Instant) -> bool {
        self.0.get().is_none_or(|next| now >= next)
    }

    pub(super) fn drew(&self, now: Instant) {
        self.0.set(Some(now + PAUSE));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simultaneous_readings_do_not_all_paint_with_the_first_one() {
        let pictures = Pictures::default();
        let first = Instant::now();
        assert!(pictures.room(first));
        let others = pictures.clone();
        pictures.drew(first);
        assert!(!others.room(first + Duration::from_micros(500)));
        assert!(others.room(first + Duration::from_millis(4)));
    }
}
