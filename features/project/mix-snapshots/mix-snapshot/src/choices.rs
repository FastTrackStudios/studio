//! Snapshots that are versions of one decision ("Drums: first", "Drums:
//! fuller kick"), as one row to choose from.

use alloc::{string::String, vec::Vec};

use crate::{MixSnapshots, SnapshotId};

/// One decision with its versions, two at least.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// The words before the colon, as the first version has them.
    pub name: String,
    /// Each version and the words after the colon, in the song's order.
    pub versions: Vec<(SnapshotId, String)>,
    /// The version the song is at now; none once something of it was moved.
    pub active: Option<SnapshotId>,
}

impl MixSnapshots {
    /// The snapshots with the same scope and the same words before the colon,
    /// where there are two or more. `is_at`: whether the song is as that
    /// snapshot says, within its scope. Where it is as two of them say, the
    /// one last taken or gone back to is the active one.
    pub fn choices(&self, is_at: impl Fn(SnapshotId) -> bool) -> Vec<Choice> {
        let mut found: Vec<(&crate::Snapshot, Choice)> = Vec::new();
        for (id, snapshot) in self.all() {
            let Some((name, version)) = snapshot.name.split_once(':') else {
                continue;
            };
            let (name, version) = (name.trim(), version.trim());
            if name.is_empty() || version.is_empty() {
                continue;
            }
            let of = found
                .iter_mut()
                .find(|(scope, choice)| scope.scope == snapshot.scope && scope.only == snapshot.only && choice.name == name);
            match of {
                Some((_, choice)) => choice.versions.push((id, version.into())),
                None => found.push((
                    snapshot,
                    Choice {
                        name: name.into(),
                        versions: [(id, version.into())].into(),
                        active: None,
                    },
                )),
            }
        }
        found.retain(|(_, choice)| choice.versions.len() > 1);
        found
            .into_iter()
            .map(|(_, mut choice)| {
                let of_it = |id: &SnapshotId| choice.versions.iter().any(|(version, _)| version == id);
                let head = self.head.filter(|head| of_it(head) && is_at(*head));
                choice.active = head.or_else(|| choice.versions.iter().map(|(id, _)| *id).find(|id| is_at(*id)));
                choice
            })
            .collect()
    }
}
