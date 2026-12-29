//! When a request is said to be made.

/// Gives each request a time later than the one before: the server takes a
/// key's request once, by its time. Kept for as long as the app runs.
#[derive(Debug, Default)]
pub struct Clock {
    last: i64,
}

impl Clock {
    /// The time for a request made at `now`, ms since 1970.
    pub fn next(&mut self, now: i64) -> i64 {
        self.last = now.max(self.last.saturating_add(1));
        self.last
    }
}
