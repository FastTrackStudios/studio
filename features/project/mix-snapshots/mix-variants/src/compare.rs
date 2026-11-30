//! Two mixes compared (`MIX_DIFF`): a snapshot, a variant, or the mix as
//! it stands, against another; what differs, as typed values
//! ([`mix_snapshot::differences`]). A read: it changes nothing.

use alloc::{collections::BTreeSet, string::String, vec::Vec};

use mix_snapshot::{Category, Difference, Mix, MixSnapshots, Snapshot, SnapshotId, capture, differences};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{MixVariantError, MixVariants, VariantGroupId, VariantId};

/// A mix to compare.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "mix", rename_all = "snake_case")]
pub enum MixRef {
    /// The mix as it stands, with the other's scope and categories.
    #[default]
    Current,
    Snapshot {
        id: SnapshotId,
    },
    Variant {
        group: VariantGroupId,
        id: VariantId,
    },
}

/// The mix reads. As JSON
/// `{"action": "compare_mixes", "a": {"mix": "snapshot", "id": 2}}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum MixReadAction {
    /// What differs from `a` to `b` (the mix as it stands unless given),
    /// in the categories both keep, narrowed by `only`. The song's
    /// snapshots, their parents and the head are the project's to read.
    CompareMixes {
        a: MixRef,
        #[serde(default)]
        b: MixRef,
        #[serde(default)]
        only: Option<BTreeSet<Category>>,
    },
}

impl MixReadAction {
    /// The answer: what differs, in order.
    pub fn answer(&self, variants: &MixVariants, snapshots: &MixSnapshots, mix: Mix) -> Result<Vec<Difference>, MixVariantError> {
        let MixReadAction::CompareMixes { a, b, only } = self;
        let held = |which: MixRef| -> Result<Option<Snapshot>, MixVariantError> {
            match which {
                MixRef::Current => Ok(None),
                MixRef::Snapshot { id } => snapshots.get(id).cloned().map(Some).ok_or(MixVariantError::NoSuchSnapshot { id }),
                MixRef::Variant { group, id } => variants
                    .get(group)
                    .ok_or(MixVariantError::NoSuchGroup { id: group })?
                    .variant(id)
                    .map(|variant| Some(variant.mix.clone()))
                    .ok_or(MixVariantError::NoSuchVariant { id }),
            }
        };
        let (held_a, held_b) = (held(*a)?, held(*b)?);
        // The mix as it stands, taken as the other has its scope.
        let now = |other: Option<&Snapshot>| match other {
            Some(other) => capture(String::new(), other.scope.as_ref(), Some(&other.only), mix),
            None => capture(String::new(), None, None, mix),
        };
        let mut a = held_a.clone().unwrap_or_else(|| now(held_b.as_ref()));
        let mut b = held_b.unwrap_or_else(|| now(held_a.as_ref()));
        // A scoped mix against a whole one: the whole one cut to the scope,
        // so what lies outside it isn't a difference.
        match (&a.scope, &b.scope) {
            (Some(scope), None) => b = crate::rescope(&b, Some(&scope.clone()), &Category::all()),
            (None, Some(scope)) => a = crate::rescope(&a, Some(&scope.clone()), &Category::all()),
            _ => {}
        }
        Ok(differences(&a, &b, only.as_ref()))
    }
}

/// The JSON Schema of [`MixReadAction`].
pub fn read_action_schema() -> schemars::Schema {
    schemars::schema_for!(MixReadAction)
}
