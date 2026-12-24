//! A delay's times, stated: what a delay block that leaves its sync and
//! its notes out means.
//!
//! A block leaves out a value that is its default, so a default that
//! changes changes every block that leaned on it. The delay's did: a new
//! delay opens synced to the song, a straight eighth on both sides, where
//! it used to open in milliseconds with a dotted eighth waiting. So a
//! delay block **states** these three values wherever it is saved, and one
//! that doesn't state them was saved before, and means the old ones:
//!
//! | value | [`Since::Before`] | [`Since::Now`] |
//! |---|---|---|
//! | `time_sync` (3) | off | on |
//! | `div_l` (4), `div_r` (5) | 1/8 dotted | 1/8 |
//!
//! - Reading a saved [`Block`] fills what's missing with the old values
//!   (its `Deserialize`), and so does every edge that builds one from
//!   another saved form ([`Block::state_delay_times`]).
//! - Writing one fills it with the new values (its `Serialize`), and
//!   [`crate::Chain::apply`] leaves every delay stating them.
//!
//! The values are the `delay` contract's (a test of `old-signal-import`,
//! which knows both, holds them equal), written here so the chain's
//! contract needs no processor's.

use alloc::string::{String, ToString};

use crate::block::{Block, BlockKind};

/// Which defaults a delay that doesn't state its times leaned on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Since {
    /// Saved before the delay opened synced: in milliseconds.
    Before,
    /// Made now: synced, a straight eighth on both sides.
    Now,
}

/// One value: its name, its number, its steps above the lowest, and what
/// each kind of delay means by leaving it out.
struct Stated {
    name: &'static str,
    number: &'static str,
    /// The top of its range: a numbered value is `plain / top`.
    top: f64,
    before: f64,
    now: f64,
}

const STATED: [Stated; 3] = [
    Stated {
        name: "time_sync",
        number: "3",
        top: 1.0,
        before: 0.0,
        now: 1.0,
    },
    Stated {
        name: "div_l",
        number: "4",
        top: 20.0,
        before: 10.0,
        now: 9.0,
    },
    Stated {
        name: "div_r",
        number: "5",
        top: 20.0,
        before: 10.0,
        now: 9.0,
    },
];

impl Block {
    /// State a delay's sync and notes where they're missing, with the
    /// values a delay made `since` then leaned on. Any other block, and
    /// every value already there, is left as it is.
    ///
    /// A value is written as the block's others are: by number, normalized,
    /// or by name, plain. A block with no values at all is numbered when its
    /// id is (a project's effects).
    pub fn state_delay_times(&mut self, since: Since) {
        if !self.leaves_delay_times_out() {
            return;
        }
        let numbered = match self.params.keys().next() {
            // Numbers sort before names; a block has one kind or the other.
            Some(first) => is_number(first),
            None => is_number(&self.id),
        };
        for value in &STATED {
            if self.params.contains_key(value.name) || self.params.contains_key(value.number) {
                continue;
            }
            let plain = match since {
                Since::Before => value.before,
                Since::Now => value.now,
            };
            let (key, held) = if numbered {
                (value.number, plain / value.top)
            } else {
                (value.name, plain)
            };
            self.params.insert(String::from(key), held);
        }
    }

    /// Whether it is the built-in delay and doesn't say all three.
    pub(crate) fn leaves_delay_times_out(&self) -> bool {
        self.keeps_delay_times()
            && STATED
                .iter()
                .any(|v| !self.params.contains_key(v.name) && !self.params.contains_key(v.number))
    }

    /// Whether it is a block with these values: the built-in delay. The
    /// rig delay of `signal-dsp` shares the name and has its own values
    /// (one `time`, its machine an algorithm).
    fn keeps_delay_times(&self) -> bool {
        matches!(&self.kind, BlockKind::Signal(name) if name == "delay") && self.algorithm.is_none() && !self.params.contains_key("time")
    }
}

/// Whether `key` is a parameter's number.
fn is_number(key: &str) -> bool {
    key.parse::<u64>().is_ok_and(|n| n.to_string() == key)
}
