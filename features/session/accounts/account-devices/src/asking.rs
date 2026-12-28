//! When the account server is asked.

use std::time::Duration;

/// While the app is open.
pub const EVERY: Duration = Duration::from_secs(60);
/// How long whoever calls is kept waiting for the server's answer.
pub const WAITS: Duration = Duration::from_secs(3);

/// An answer this new is still taken as true of whoever calls.
const NEW: Duration = Duration::from_secs(30);
/// At most this often, however many call.
const SPACED: Duration = Duration::from_secs(5);

/// Whether to ask before a caller is answered: one that isn't `known` may
/// have come on the account just now, and one that is may have been taken off
/// it. `asked` and `heard` are how long ago the server was last asked and
/// last answered.
#[must_use]
pub fn first(known: bool, asked: Option<Duration>, heard: Option<Duration>) -> bool {
    let past = |time: Option<Duration>, limit| time.is_none_or(|ago| ago >= limit);
    past(asked, SPACED) && (!known || past(heard, NEW))
}
