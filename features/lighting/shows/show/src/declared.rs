//! Findings of the lighting check declared meant (#1149): a dark count-in,
//! a tail, a section left dark on purpose. Kept with the show, so a check
//! on a reopened song reads them as declared, not as failing. Each holds
//! the span it covered and what was programmed there when it was made (the
//! lens's `programmed`): a finding outside that span, or with something
//! programmed there since, is reported again.

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// One declared finding.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Declared {
    /// Its own, from 1; a declaration of an id there replaces it.
    pub id: u32,
    /// What the check found: `dark`, `nothing_programmed`, `dips_dark`.
    pub kind: String,
    /// The section it's in, as the check names it (`Intro`,
    /// `(before the first section)`).
    pub section: String,
    /// The span it covered, seconds: a finding of its kind inside it is
    /// declared.
    pub from: f64,
    pub to: f64,
    /// Why it's meant, in words.
    #[serde(default)]
    pub reason: String,
    /// What was programmed over the span when it was declared (the lens's
    /// fingerprint of the clips there): different now, and it's stale.
    #[serde(default)]
    pub programmed: String,
}

/// The show's declared findings, by id.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Declarations {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub declared: Vec<Declared>,
}

/// A change to the declared findings (`lighting_declared.*`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum DeclaredAction {
    /// Keep `declared`, in place of one of its id.
    Declare { declared: Declared },
    /// Let go of the declaration `id`.
    Undeclare { id: u32 },
}

/// Why a declaration was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum DeclaredError {
    #[error("there's no declaration {id}")]
    NoSuchDeclaration { id: u32 },
    #[error("a declaration needs a kind and an id above 0")]
    Unnamed,
    #[error("a span from {from} to {to} s isn't one (finite, the end after the start)")]
    NotASpan { from: f64, to: f64 },
}

impl Declarations {
    /// What `action` makes of these, or why it's refused.
    ///
    /// # Errors
    /// [`DeclaredError`]: no kind or id 0, a span that isn't one, an id to
    /// let go of that isn't there.
    pub fn apply(&self, action: &DeclaredAction) -> Result<Declarations, DeclaredError> {
        let mut next = self.clone();
        match action {
            DeclaredAction::Declare { declared } => {
                if declared.id == 0 || declared.kind.trim().is_empty() {
                    return Err(DeclaredError::Unnamed);
                }
                if !(declared.from.is_finite() && declared.to.is_finite() && declared.to > declared.from) {
                    return Err(DeclaredError::NotASpan {
                        from: declared.from,
                        to: declared.to,
                    });
                }
                next.declared.retain(|d| d.id != declared.id);
                next.declared.push(declared.clone());
                next.declared.sort_by_key(|d| d.id);
            }
            DeclaredAction::Undeclare { id } => {
                if !self.declared.iter().any(|d| d.id == *id) {
                    return Err(DeclaredError::NoSuchDeclaration { id: *id });
                }
                next.declared.retain(|d| d.id != *id);
            }
        }
        Ok(next)
    }

    /// The actions that make these from none.
    #[must_use]
    pub fn actions(&self) -> Vec<DeclaredAction> {
        Declarations::default().actions_to(self)
    }

    /// The actions that make `to` from these: what's gone let go of, what's
    /// new or changed declared. Nothing when they're the same.
    #[must_use]
    pub fn actions_to(&self, to: &Declarations) -> Vec<DeclaredAction> {
        let gone = self
            .declared
            .iter()
            .filter(|d| !to.declared.iter().any(|t| t.id == d.id))
            .map(|d| DeclaredAction::Undeclare { id: d.id });
        let made = to
            .declared
            .iter()
            .filter(|t| !self.declared.contains(t))
            .map(|t| DeclaredAction::Declare { declared: t.clone() });
        gone.chain(made).collect()
    }

    /// The next free id.
    #[must_use]
    pub fn next_id(&self) -> u32 {
        self.declared.iter().map(|d| d.id).max().unwrap_or(0) + 1
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    fn dark(id: u32, from: f64, to: f64) -> Declared {
        Declared {
            id,
            kind: "dark".into(),
            section: "(before the first section)".into(),
            from,
            to,
            reason: "count-in".into(),
            programmed: String::new(),
        }
    }

    #[test]
    fn declared_replaced_let_go_and_made_again_by_its_actions() {
        let one = Declarations::default()
            .apply(&DeclaredAction::Declare {
                declared: dark(1, 0.0, 5.6),
            })
            .unwrap();
        let two = one
            .apply(&DeclaredAction::Declare {
                declared: dark(2, 200.0, 214.0),
            })
            .unwrap();
        let replaced = two
            .apply(&DeclaredAction::Declare {
                declared: dark(1, 0.0, 6.0),
            })
            .unwrap();
        assert_eq!(
            replaced.declared.iter().map(|d| (d.id, d.to)).collect::<Vec<_>>(),
            vec![(1, 6.0), (2, 214.0)]
        );
        assert_eq!(replaced.apply(&DeclaredAction::Undeclare { id: 2 }).unwrap().declared.len(), 1);
        assert_eq!(
            replaced.apply(&DeclaredAction::Undeclare { id: 9 }),
            Err(DeclaredError::NoSuchDeclaration { id: 9 })
        );
        assert!(
            Declarations::default()
                .apply(&DeclaredAction::Declare {
                    declared: dark(3, 5.0, 5.0)
                })
                .is_err()
        );
        let rebuilt = replaced
            .actions()
            .iter()
            .try_fold(Declarations::default(), |d, a| d.apply(a))
            .unwrap();
        assert_eq!(rebuilt, replaced);
        let back = replaced
            .actions_to(&one)
            .iter()
            .try_fold(replaced.clone(), |d, a| d.apply(a))
            .unwrap();
        assert_eq!(back, one);
        assert_eq!(replaced.next_id(), 3);
    }
}
