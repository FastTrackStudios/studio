//! Corrections by bar and beat (old `DRUMS_FIX`), resolved to an apply:
//! the event playing nearest an address, and what is struck with it.
//!
//! Ported from `engine-edit/src/hit_ops.rs:107`–`228` at `6985ad98f`,
//! unchanged but for the names; the "struck with it" window is data
//! ([`named_at_within`]), the drums' 15 ms by default.

use std::collections::HashMap;

use crate::solve::{Limits, Stroke};

/// How far from an address the event it names may play, seconds: one
/// played early or late is still the one the owner heard there
/// (`hit_ops.rs:19`).
pub const FIX_REACH: f64 = 0.060;

/// An apply's decisions as the fixes give them (old `ApplyArg`'s
/// `targets`, `remove`, `delete`, `rides`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FixedEdit {
    pub targets: HashMap<String, f64>,
    pub remove: Vec<String>,
    pub delete: Vec<String>,
    pub rides: HashMap<String, String>,
}

impl FixedEdit {
    /// As the `editing` contract's decisions.
    #[must_use]
    pub fn to_decisions(&self) -> editing::request::Decisions {
        let id = |s: &String| editing::EventId::new(s.clone());
        editing::request::Decisions {
            targets: self.targets.iter().map(|(k, v)| (id(k), *v)).collect(),
            remove: self.remove.iter().map(id).collect(),
            delete: self.delete.iter().map(id).collect(),
            rides: self.rides.iter().map(|(k, v)| (id(k), id(v))).collect(),
        }
    }
}

/// What an address resolved to.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    /// The address as given.
    pub address: String,
    /// `move`, `remove` or `delete`.
    pub what: String,
    pub ids: Vec<String>,
    /// Where the nearest of them plays now, and where it is sent, s.
    pub plays: f64,
    pub to: Option<f64>,
}

/// The events an address names, the drums' window for "struck with it"
/// ([`Limits::drums`]). See [`named_at_within`].
///
/// # Errors
/// No event plays near there.
pub fn named_at(strokes: &[Stroke], t: f64, class: Option<&str>) -> Result<(usize, Vec<usize>), String> {
    named_at_within(strokes, t, class, Limits::default().merge)
}

/// The events an address names: the stroke (of `class`, when given)
/// playing nearest `t` within [`FIX_REACH`], and those within `merge` of
/// it. `(the nearest, every one)`, as stroke indices.
///
/// # Errors
/// No event plays near there.
pub fn named_at_within(strokes: &[Stroke], t: f64, class: Option<&str>, merge: f64) -> Result<(usize, Vec<usize>), String> {
    let near = strokes
        .iter()
        .enumerate()
        .filter(|(_, s)| class.is_none_or(|c| s.class.eq_ignore_ascii_case(c)))
        .map(|(k, s)| (k, (s.now - t).abs()))
        .filter(|(_, d)| *d <= FIX_REACH)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(k, _)| k)
        .ok_or_else(|| {
            format!(
                "no {}event plays within {:.0} ms of {t:.3} s",
                class.map(|c| format!("{c} ")).unwrap_or_default(),
                FIX_REACH * 1_000.0
            )
        })?;
    let at = strokes.get(near).map_or(t, |s| s.now);
    let with: Vec<usize> = strokes
        .iter()
        .enumerate()
        .filter(|(_, s)| (s.now - at).abs() <= merge)
        .map(|(k, _)| k)
        .collect();
    Ok((near, with))
}

/// Resolve `fixes` (each its address in seconds already) to an apply:
/// targets, removes, deletes and rides.
///
/// # Errors
/// An address with no event near it.
pub fn resolve(strokes: &[Stroke], fixes: &[(String, Option<&str>, FixKind)]) -> Result<(FixedEdit, Vec<Resolved>), String> {
    let mut arg = FixedEdit::default();
    let mut out = Vec::new();
    for (address, class, kind) in fixes {
        let at = match kind {
            FixKind::Move { at, .. } | FixKind::Remove(at) | FixKind::Delete(at) => *at,
        };
        let (near, with) = named_at(strokes, at, *class)?;
        let Some(nearest) = strokes.get(near) else {
            continue;
        };
        // With a class named, only its event; else everything struck there.
        let chosen: Vec<usize> = if class.is_some() { vec![near] } else { with.clone() };
        let ids: Vec<String> = chosen.iter().filter_map(|k| strokes.get(*k).map(|s| s.id.clone())).collect();
        let (what, to) = match kind {
            FixKind::Move { to, .. } => {
                let to = match to {
                    To::At(t) => *t,
                    To::By(ms) => nearest.now + ms / 1_000.0,
                };
                let by = to - nearest.now;
                for k in &chosen {
                    if let Some(s) = strokes.get(*k) {
                        arg.targets.insert(s.id.clone(), s.now + by);
                    }
                }
                // The others struck with it ride it.
                for k in with.iter().filter(|k| !chosen.contains(k)) {
                    if let Some(s) = strokes.get(*k) {
                        arg.rides.insert(s.id.clone(), nearest.id.clone());
                    }
                }
                ("move", Some(to))
            }
            FixKind::Remove(_) => {
                arg.remove.extend(ids.iter().cloned());
                ("remove", None)
            }
            FixKind::Delete(_) => {
                arg.delete.extend(ids.iter().cloned());
                ("delete", None)
            }
        };
        out.push(Resolved {
            address: address.clone(),
            what: what.to_owned(),
            ids,
            plays: nearest.now,
            to,
        });
    }
    Ok((arg, out))
}

/// What a fix does, its address in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FixKind {
    Move { at: f64, to: To },
    Remove(f64),
    Delete(f64),
}

/// Where a moved event goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum To {
    /// Project seconds.
    At(f64),
    /// This many ms from where it plays.
    By(f64),
}
