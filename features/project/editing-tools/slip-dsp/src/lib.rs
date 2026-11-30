//! Slipping a group's events into place, decided as one set: the apply's
//! solve ([`solve`]: which moments move how far, what conflicts), change
//! lists matched again after a new detection ([`list`]), corrections by
//! bar and beat ([`fixes`]), and the bench's sums ([`bench`]).
//!
//! Pure code: no I/O, no service, no process-wide state. Ported from old
//! Studio's drum apply (`engine-edit` `drum_apply.rs`, `edit_list.rs`,
//! `hit_ops.rs`, `drum_bench.rs` at `6985ad98f`); nothing here names a
//! drum — an event's class is a label, and the drums' numbers are
//! [`solve::Limits::drums`].

pub mod bench;
pub mod fixes;
pub mod list;
pub mod solve;

impl solve::Edit {
    /// From the `editing` contract's decisions.
    #[must_use]
    pub fn from_decisions(d: &editing::request::Decisions) -> solve::Edit {
        solve::Edit {
            targets: d.targets.iter().map(|(k, v)| (k.0.clone(), *v)).collect(),
            remove: d.remove.iter().map(|k| k.0.clone()).collect(),
            delete: d.delete.iter().map(|k| k.0.clone()).collect(),
            rides: d.rides.iter().map(|(k, v)| (k.0.clone(), v.0.clone())).collect(),
        }
    }
}

#[cfg(test)]
mod tests;
