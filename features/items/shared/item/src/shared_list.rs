//! A list a project's copies share until one of them changes it.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ops::{Deref, DerefMut};

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A `Vec` shared, not copied, when what holds it is: a project is copied
/// for every edit and every look at it, and an edit changes one list.
/// Changing a shared one copies it first (`DerefMut`). As JSON it's the
/// plain list.
#[derive(Debug, Clone)]
pub struct SharedList<T>(Arc<Vec<T>>);

impl<T> SharedList<T> {
    /// Whether this and `other` are one list, shared.
    #[must_use]
    pub fn shares(&self, other: &SharedList<T>) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl<T: Clone> SharedList<T> {
    /// Those `keep` takes: this list itself when that's all of them.
    #[must_use]
    pub fn kept(&self, keep: impl Fn(&T) -> bool) -> SharedList<T> {
        if self.iter().all(&keep) {
            return self.clone();
        }
        self.iter().filter(|one| keep(one)).cloned().collect()
    }
}

impl<T> Default for SharedList<T> {
    fn default() -> Self {
        SharedList(Arc::default())
    }
}

impl<T> Deref for SharedList<T> {
    type Target = Vec<T>;

    fn deref(&self) -> &Vec<T> {
        &self.0
    }
}

impl<T: Clone> DerefMut for SharedList<T> {
    fn deref_mut(&mut self) -> &mut Vec<T> {
        Arc::make_mut(&mut self.0)
    }
}

impl<T> FromIterator<T> for SharedList<T> {
    fn from_iter<I: IntoIterator<Item = T>>(all: I) -> Self {
        SharedList(Arc::new(all.into_iter().collect()))
    }
}

/// Two that share one list are equal without looking at it.
impl<T: PartialEq> PartialEq for SharedList<T> {
    fn eq(&self, other: &Self) -> bool {
        self.shares(other) || self.0 == other.0
    }
}

impl<T: Serialize> Serialize for SharedList<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.as_slice().serialize(serializer)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for SharedList<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::deserialize(deserializer).map(|list| SharedList(Arc::new(list)))
    }
}

impl<T: JsonSchema> JsonSchema for SharedList<T> {
    fn schema_name() -> alloc::borrow::Cow<'static, str> {
        <Vec<T>>::schema_name()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        <Vec<T>>::json_schema(generator)
    }

    fn inline_schema() -> bool {
        <Vec<T>>::inline_schema()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_shares_the_list_until_one_is_changed() {
        let list: SharedList<u32> = [1, 2, 3].into_iter().collect();
        let mut copy = list.clone();
        assert!(copy.shares(&list) && copy.kept(|_| true).shares(&list));
        copy.push(4);
        assert!(!copy.shares(&list));
        assert_eq!((list.len(), copy.len()), (3, 4));
        assert_eq!(*copy.kept(|one| *one < 3), [1, 2]);
        copy.pop();
        assert_eq!(copy, list, "by what's in them");
    }
}
