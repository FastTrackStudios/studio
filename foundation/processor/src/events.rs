//! Events at a frame inside a block: the shape MIDI, DMX and video share.
//! Each media crate names its event and hands the work to these.

use alloc::vec::Vec;

/// Something that happens on one frame of a block.
pub trait Event: Copy + Send + 'static {
    /// The frame inside the block, from 0.
    fn offset(&self) -> u32;
    /// The same event on another frame.
    fn at(self, offset: u32) -> Self;
}

/// A block's events, in time order, in a list allocated up front. Never
/// reallocates: an event that doesn't fit is dropped and counted.
#[derive(Debug, PartialEq)]
pub struct Events<E> {
    list: Vec<E>,
    before_delay: Option<E>,
    dropped: u64,
}

/// A copy keeps the room as well as the events. (A derived `Clone` copies a
/// `Vec` with no spare room, and the copy would drop every event pushed.)
impl<E: Event> Clone for Events<E> {
    fn clone(&self) -> Self {
        let mut list = Vec::with_capacity(self.list.capacity());
        list.extend_from_slice(&self.list);
        Events {
            list,
            before_delay: self.before_delay,
            dropped: self.dropped,
        }
    }
}

impl<E: Event> Events<E> {
    /// Room for `capacity` events. Called on the control side.
    pub fn with_capacity(capacity: usize) -> Events<E> {
        Events {
            list: Vec::with_capacity(capacity),
            before_delay: None,
            dropped: 0,
        }
    }

    /// Add `event` in time order, after any already on the same frame.
    /// Returns false, and counts it, if there's no room. Real-time safe.
    pub fn push(&mut self, event: E) -> bool {
        if self.list.len() == self.list.capacity() {
            self.dropped += 1;
            return false;
        }
        let at = self.list.partition_point(|e| e.offset() <= event.offset());
        self.list.insert(at, event);
        true
    }

    /// Add every event of `other`. Events on the same frame keep the order
    /// they were merged in: earlier connections first. Real-time safe.
    pub fn merge(&mut self, other: &Events<E>) {
        for event in &other.list {
            self.push(*event);
        }
    }

    /// Copy a single source including its clock stamp. Ordinary fan-in
    /// has no single clock and continues to use `merge`.
    pub fn copy_from_source(&mut self, source: &Self) {
        self.before_delay = source.before_delay;
        self.merge(source);
    }

    /// Add the events of `source` on the `frames` that start at frame `at`,
    /// as events of a block that begins there. The clock stamp goes with the
    /// block's own start. Real-time safe.
    pub fn take_part(&mut self, source: &Self, at: u32, frames: u32) {
        if at == 0 {
            self.before_delay = source.before_delay;
        }
        let within = |event: &&E| (at..at.saturating_add(frames)).contains(&event.offset());
        for event in source.list.iter().filter(within) {
            self.push(event.at(event.offset() - at));
        }
    }

    /// Add the events of `part`, a block that begins at frame `at` of this
    /// one. Real-time safe.
    pub fn put_part(&mut self, part: &Self, at: u32) {
        for event in &part.list {
            self.push(event.at(event.offset().saturating_add(at)));
        }
    }

    /// Keep the block's original first event beside the delayed list.
    /// This does not add an event or consume event capacity.
    pub fn remember_start(&mut self) {
        if self.before_delay.is_none() {
            self.before_delay = self.list.first().copied();
        }
    }

    pub fn before_delay(&self) -> Option<E> {
        self.before_delay
    }

    pub fn clear(&mut self) {
        self.list.clear();
        self.before_delay = None;
    }

    pub fn iter(&self) -> core::slice::Iter<'_, E> {
        self.list.iter()
    }

    pub fn as_slice(&self) -> &[E] {
        &self.list
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// Events dropped for want of room, since the buffer was made.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }
}

/// Delays events by a fixed number of frames: each lands that many frames
/// later, in a later block if it has to. Holds what's waiting in a list
/// allocated up front.
pub struct EventDelay<E> {
    frames: u32,
    /// Waiting for a later block, offsets counted from the next block's start.
    pending: Vec<E>,
    /// Swapped with the buffer being delayed, so nothing is allocated.
    out: Vec<E>,
    dropped: u64,
}

impl<E: Event> EventDelay<E> {
    /// A delay of `frames`, holding at most `capacity` events in flight.
    pub fn new(frames: u32, capacity: usize) -> EventDelay<E> {
        EventDelay {
            frames,
            pending: Vec::with_capacity(capacity),
            out: Vec::with_capacity(capacity),
            dropped: 0,
        }
    }

    /// Delay `events`, a block of `frames`. Real-time safe.
    pub fn apply(&mut self, events: &mut Events<E>, frames: u32) {
        if self.frames == 0 {
            return;
        }
        self.out.clear();
        // What was waiting comes first: it happened earlier.
        let mut kept = 0;
        for n in 0..self.pending.len() {
            let event = self.pending[n];
            if event.offset() < frames {
                push_bounded(&mut self.out, event, &mut self.dropped);
            } else {
                self.pending[kept] = event.at(event.offset() - frames);
                kept += 1;
            }
        }
        self.pending.truncate(kept);
        for event in events.list.drain(..) {
            let offset = event.offset().saturating_add(self.frames);
            if offset < frames {
                push_bounded(&mut self.out, event.at(offset), &mut self.dropped);
            } else {
                push_bounded(&mut self.pending, event.at(offset - frames), &mut self.dropped);
            }
        }
        core::mem::swap(&mut events.list, &mut self.out);
    }

    /// Events dropped because more were in flight than it has room for.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }
}

fn push_bounded<E>(list: &mut Vec<E>, event: E, dropped: &mut u64) {
    if list.len() < list.capacity() {
        list.push(event);
    } else {
        *dropped += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Tick(u32, char);
    impl Event for Tick {
        fn offset(&self) -> u32 {
            self.0
        }
        fn at(self, offset: u32) -> Tick {
            Tick(offset, self.1)
        }
    }

    fn events(list: &[Tick]) -> Events<Tick> {
        let mut events = Events::with_capacity(8);
        list.iter().for_each(|tick| assert!(events.push(*tick)));
        events
    }

    #[test]
    fn events_stay_in_time_order_whatever_order_they_come_in() {
        assert_eq!(
            events(&[Tick(5, 'a'), Tick(1, 'b'), Tick(3, 'c')]).as_slice(),
            [Tick(1, 'b'), Tick(3, 'c'), Tick(5, 'a')]
        );
    }

    #[test]
    fn merging_keeps_time_order_and_on_one_frame_the_order_of_connection() {
        let mut into = events(&[Tick(2, 'a'), Tick(4, 'a')]);
        into.merge(&events(&[Tick(1, 'b'), Tick(2, 'b')]));
        assert_eq!(into.as_slice(), [Tick(1, 'b'), Tick(2, 'a'), Tick(2, 'b'), Tick(4, 'a')]);
    }

    #[test]
    fn an_event_that_does_not_fit_is_dropped_and_counted_not_allocated() {
        let mut full = Events::with_capacity(1);
        let capacity = full.list.capacity();
        for n in 0..capacity as u32 {
            assert!(full.push(Tick(n, 'a')));
        }
        assert!(!full.push(Tick(0, 'z')));
        assert_eq!((full.len(), full.dropped(), full.list.capacity()), (capacity, 1, capacity));
    }

    #[test]
    fn a_delay_moves_each_event_later_by_its_length_across_blocks() {
        let mut delay = EventDelay::new(10, 8);
        // A block of 16 frames: an event at 3 lands at 13; one at 8 lands at 2 of the next block.
        let mut block = events(&[Tick(3, 'a'), Tick(8, 'b')]);
        delay.apply(&mut block, 16);
        assert_eq!(block.as_slice(), [Tick(13, 'a')]);
        let mut next = events(&[Tick(0, 'c')]);
        delay.apply(&mut next, 16);
        assert_eq!(next.as_slice(), [Tick(2, 'b'), Tick(10, 'c')]);
    }

    #[test]
    fn a_delay_longer_than_several_blocks_waits_for_its_block() {
        let mut delay = EventDelay::new(40, 8);
        let mut block = events(&[Tick(5, 'a')]);
        let mut landed = alloc::vec::Vec::new();
        for n in 0..4u32 {
            delay.apply(&mut block, 16);
            landed.extend(block.iter().map(|tick| n * 16 + tick.0));
            block.clear();
        }
        assert_eq!(landed, [45]);
    }

    #[test]
    fn a_copy_keeps_its_room() {
        let mut copy = events(&[Tick(1, 'a')]).clone();
        assert!(copy.push(Tick(2, 'b')), "the copy has the room the original had");
        assert_eq!(copy.as_slice(), [Tick(1, 'a'), Tick(2, 'b')]);
    }

    #[test]
    fn an_event_far_past_the_block_waits_instead_of_overflowing() {
        let mut delay = EventDelay::new(10, 8);
        let mut block = events(&[Tick(u32::MAX - 1, 'a')]);
        delay.apply(&mut block, 16);
        assert!(block.is_empty());
    }

    #[test]
    fn a_block_in_parts_put_together_is_the_block() {
        let whole = events(&[Tick(0, 'a'), Tick(4, 'b'), Tick(5, 'c'), Tick(15, 'd')]);
        let mut again = events(&[]);
        for (at, frames, wanted) in [(0, 5, &[Tick(0, 'a'), Tick(4, 'b')][..]), (5, 11, &[Tick(0, 'c'), Tick(10, 'd')])] {
            let mut part = events(&[]);
            part.take_part(&whole, at, frames);
            assert_eq!(part.as_slice(), wanted);
            again.put_part(&part, at);
        }
        assert_eq!(again, whole);
    }

    #[test]
    fn a_zero_delay_changes_nothing() {
        let mut block = events(&[Tick(3, 'a')]);
        EventDelay::new(0, 8).apply(&mut block, 16);
        assert_eq!(block.as_slice(), [Tick(3, 'a')]);
    }
}
