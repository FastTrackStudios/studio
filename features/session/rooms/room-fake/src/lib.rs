//! A [`RoomStore`] in memory: the rooms by the room contract's rule, and
//! nothing kept anywhere else. Stores made with [`FakeRooms::opened_again`]
//! share one memory, as two stores opened on one folder would. It runs the
//! room contract's conformance tests.

use std::sync::{Arc, Mutex, PoisonError};

use room::{RoomAction, RoomError, RoomStore, Rooms};

/// Rooms in memory.
#[derive(Default)]
pub struct FakeRooms {
    rooms: Arc<Mutex<Rooms>>,
}

impl FakeRooms {
    pub fn new() -> FakeRooms {
        FakeRooms::default()
    }

    /// Another store on the same memory.
    pub fn opened_again(&self) -> FakeRooms {
        FakeRooms { rooms: self.rooms.clone() }
    }
}

impl RoomStore for FakeRooms {
    fn rooms(&self) -> Rooms {
        self.rooms.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn execute(&self, action: RoomAction) -> Result<(), RoomError> {
        let mut rooms = self.rooms.lock().unwrap_or_else(PoisonError::into_inner);
        *rooms = rooms.apply(&action)?;
        Ok(())
    }

    fn problems(&self) -> Vec<String> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Rig(Option<FakeRooms>);

    impl room_conformance::Rig for Rig {
        type Store = FakeRooms;
        fn store(&mut self) -> FakeRooms {
            let store = FakeRooms::new();
            self.0 = Some(store.opened_again());
            store
        }
        fn reopen(&mut self) -> FakeRooms {
            self.0.as_ref().expect("a store was made").opened_again()
        }
    }

    room_conformance::suite!(Rig::default);
}
