//! A ride taken back while it's still being written: Undo in the middle of
//! one drops what it has written so far, before it goes back in the history.

use super::*;

impl Engine {
    /// What `by`'s hands are writing now isn't written: each control goes
    /// back to its envelope. One still held is heard till it's let go of,
    /// and not written. Whether there was any.
    pub fn take_back_rides(&self, by: session::Author) -> bool {
        let theirs: Vec<Address> = {
            let hands = self.writing.hands.lock().unwrap_or_else(PoisonError::into_inner);
            hands
                .iter()
                .filter(|(_, whose)| *whose == by)
                .map(|(address, _)| address.clone())
                .collect()
        };
        let dropped: Vec<Address> = theirs.into_iter().filter(|address| self.writing.writer.abandon(address)).collect();
        if dropped.is_empty() {
            return false;
        }
        self.writing
            .made
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|address, _| !dropped.contains(address));
        // Nothing of theirs is left to refuse: another hand's refusal is
        // the project's own, reported there.
        let _ = self.deliver_writing();
        true
    }
}
