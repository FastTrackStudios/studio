//! An instrument played from its own window: a key struck by hand, and its
//! settings heard while they are still being turned.
//!
//! Part of [`Engine`] (see the crate's README for what goes where).

use std::sync::{Arc, PoisonError};

use project_graph::Effect;

use crate::Engine;

impl Engine {
    /// Strike `key` of the instrument in `block`, `velocity` hard. It sounds
    /// from there through its track, as a note would, whether the song plays
    /// or not. False: nothing in `block` can be struck. Waits while the mix
    /// is being changed: not for a screen's thread.
    pub fn strike(&self, block: u64, key: u8, velocity: u8) -> bool {
        let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(node) = mix.effects.get(&Effect::Block(block)) else {
            return false;
        };
        let (Some(strike), Some(controller)) = (&node.strike, node.controller.clone()) else {
            return false;
        };
        let wake = Arc::clone(&self.wake);
        let sent = move || {
            controller.touch();
            wake.struck();
        };
        strike(key, velocity, Box::new(sent));
        true
    }

    /// Have the instrument in `block` play `state`, which isn't in the song
    /// yet: a knob being turned. Letting go puts it in the song, and the
    /// song's state is what it plays from then on. False: it can't, and
    /// plays what it did. Waits as [`strike`](Self::strike) does.
    pub fn hear_state(&self, block: u64, state: &str) -> bool {
        let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        let node = mix.effects.get(&Effect::Block(block));
        let take = node.and_then(|node| node.take_state.as_ref());
        take.is_some_and(|take| take(Some(state)))
    }
}
