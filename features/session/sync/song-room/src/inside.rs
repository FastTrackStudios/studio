//! The host's carrier: the room's own, its frames marked as the host's.

use std::sync::{Arc, Mutex, PoisonError};

use carrier::{Carrier, CarrierError, CarrierRef, Event, PeerId, To};

use crate::says::Word;

#[derive(Clone, Default)]
pub struct Inside {
    over: Option<CarrierRef>,
    events: Arc<Mutex<Vec<Event>>>,
}

impl Inside {
    pub fn over(carrier: CarrierRef) -> Inside {
        Inside {
            over: Some(carrier),
            events: Arc::default(),
        }
    }

    /// `event`, for the host.
    pub fn arrived(&self, event: Event) {
        self.events.lock().unwrap_or_else(PoisonError::into_inner).push(event);
    }
}

impl Carrier for Inside {
    fn me(&self) -> PeerId {
        self.over.as_ref().map_or(PeerId(0), |over| over.me())
    }

    fn peers(&self) -> Vec<PeerId> {
        self.over.as_ref().map_or_else(Vec::new, |over| over.peers())
    }

    fn max_message(&self) -> usize {
        // The mark is a byte.
        self.over.as_ref().map_or(0, |over| over.max_message() - 1)
    }

    fn send(&self, to: To, bytes: Vec<u8>) -> Result<(), CarrierError> {
        let max = self.max_message();
        if bytes.len() > max {
            return Err(CarrierError::TooLarge { bytes: bytes.len(), max });
        }
        let over = self.over.as_ref().ok_or(CarrierError::Closed)?;
        over.send(to, Word::Frame(&bytes).write())
    }

    fn receive(&self) -> Vec<Event> {
        std::mem::take(&mut *self.events.lock().unwrap_or_else(PoisonError::into_inner))
    }
}
