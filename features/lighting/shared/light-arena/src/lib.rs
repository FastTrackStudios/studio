//! Where the lighting evaluator's per-frame working memory comes from.
//!
//! The cue engine (`light-show`, `light-playback`, `light-patch`,
//! `light-colour`, `dmx-encode`) builds maps and lists while it works out a
//! frame. Its containers take an [`Alloc`]: [`Alloc::Global`] is the heap,
//! as it always was (every existing caller and test); [`Alloc::Arena`] is
//! an [`Arena`] made once on the control side, with room for the biggest
//! frame, and reset before each frame, so evaluating a frame touches the
//! global allocator not at all. The rules don't change: the same code runs
//! on either, only where its memory comes from does.

use core::{alloc::Layout, ptr::NonNull};

use allocator_api2::alloc::{AllocError, Allocator, Global};

pub use bumpalo::Bump as Arena;

/// A map in a frame's working memory.
pub type Map<'a, K, V> = hashbrown::HashMap<K, V, hashbrown::DefaultHashBuilder, Alloc<'a>>;
/// A set in a frame's working memory.
pub type Set<'a, K> = hashbrown::HashSet<K, hashbrown::DefaultHashBuilder, Alloc<'a>>;
/// A list in a frame's working memory.
pub type List<'a, T> = allocator_api2::vec::Vec<T, Alloc<'a>>;

/// Where memory comes from: the heap, or an arena.
#[derive(Debug, Clone, Copy, Default)]
pub enum Alloc<'a> {
    #[default]
    Global,
    Arena(&'a Arena),
}

impl<'a> Alloc<'a> {
    #[must_use]
    pub fn map<K, V>(self) -> Map<'a, K, V> {
        Map::with_hasher_in(hashbrown::DefaultHashBuilder::default(), self)
    }

    #[must_use]
    pub fn map_with_capacity<K, V>(self, capacity: usize) -> Map<'a, K, V> {
        Map::with_capacity_and_hasher_in(capacity, hashbrown::DefaultHashBuilder::default(), self)
    }

    #[must_use]
    pub fn set<K>(self) -> Set<'a, K> {
        Set::with_hasher_in(hashbrown::DefaultHashBuilder::default(), self)
    }

    #[must_use]
    pub fn list<T>(self) -> List<'a, T> {
        List::new_in(self)
    }

    #[must_use]
    pub fn list_with_capacity<T>(self, capacity: usize) -> List<'a, T> {
        List::with_capacity_in(capacity, self)
    }

    /// `items` collected into a list here.
    pub fn collect<T>(self, items: impl IntoIterator<Item = T>) -> List<'a, T> {
        let mut list = self.list();
        list.extend(items);
        list
    }

    /// `items` collected into a set here.
    pub fn collect_set<K: core::hash::Hash + Eq>(self, items: impl IntoIterator<Item = K>) -> Set<'a, K> {
        let mut set = self.set();
        set.extend(items);
        set
    }

    /// `items` collected into a map here.
    pub fn collect_map<K: core::hash::Hash + Eq, V>(self, items: impl IntoIterator<Item = (K, V)>) -> Map<'a, K, V> {
        let mut map = self.map();
        map.extend(items);
        map
    }
}

// SAFETY: each arm forwards to an allocator that upholds the contract; a
// block is always returned to the same arm it came from, because a
// container keeps the one `Alloc` it was made with.
unsafe impl Allocator for Alloc<'_> {
    fn allocate(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
        match self {
            Alloc::Global => Global.allocate(layout),
            Alloc::Arena(arena) => (&**arena).allocate(layout),
        }
    }

    unsafe fn deallocate(&self, ptr: NonNull<u8>, layout: Layout) {
        // SAFETY: the caller hands back a block this allocator gave out,
        // with its layout; it goes back to the arm it came from.
        match self {
            Alloc::Global => unsafe { Global.deallocate(ptr, layout) },
            Alloc::Arena(arena) => unsafe { (&**arena).deallocate(ptr, layout) },
        }
    }

    unsafe fn grow(&self, ptr: NonNull<u8>, old: Layout, new: Layout) -> Result<NonNull<[u8]>, AllocError> {
        // SAFETY: as `deallocate`; `new` is at least `old`, as the caller promises.
        match self {
            Alloc::Global => unsafe { Global.grow(ptr, old, new) },
            Alloc::Arena(arena) => unsafe { (&**arena).grow(ptr, old, new) },
        }
    }

    unsafe fn shrink(&self, ptr: NonNull<u8>, old: Layout, new: Layout) -> Result<NonNull<[u8]>, AllocError> {
        // SAFETY: as `grow`, the other way.
        match self {
            Alloc::Global => unsafe { Global.shrink(ptr, old, new) },
            Alloc::Arena(arena) => unsafe { (&**arena).shrink(ptr, old, new) },
        }
    }
}

/// An arena with room for `bytes`, made on the control side.
#[must_use]
pub fn arena(bytes: usize) -> Arena {
    Arena::with_capacity(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_containers_work_on_the_heap_and_in_an_arena_and_reset_keeps_the_room() {
        let mut arena = arena(1 << 16);
        for _ in 0..3 {
            {
                let a = Alloc::Arena(&arena);
                let mut map = a.map::<u32, f32>();
                let mut list = a.list::<u32>();
                for n in 0..1_000 {
                    map.insert(n, n as f32);
                    list.push(n);
                }
                assert_eq!((map.len(), list.len()), (1_000, 1_000));
            }
            let room = arena.allocated_bytes();
            arena.reset();
            assert_eq!(arena.allocated_bytes(), room, "a reset keeps the chunk");
        }
        let mut heap = Alloc::Global.map::<u32, u32>();
        heap.insert(1, 2);
        assert_eq!(heap.get(&1), Some(&2));
    }
}
