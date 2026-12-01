//! A [`SessionHost`] in memory: who is here, this device's lock and its
//! connection, each by its contract's rule, and no carrier (sharing and
//! connecting only say so). For tests of what drives a host; it runs the
//! session contract's conformance tests.

use std::sync::Mutex;

use carrier::{CarrierError, ConnectionAction, ConnectionStatus};
use session::{Author, Session, SessionAction, SessionError, SessionHost};
use sync::{Hold, SyncAction, SyncError};

/// A host with no carrier.
#[derive(Default)]
pub struct FakeHost {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    session: Session,
    hold: Hold,
    status: ConnectionStatus,
}

impl FakeHost {
    pub fn new() -> FakeHost {
        FakeHost::default()
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl SessionHost for FakeHost {
    fn session(&self) -> Session {
        self.state().session.clone()
    }

    fn act(&self, by: Author, action: SessionAction) -> Result<(), SessionError> {
        let mut state = self.state();
        state.session = state.session.apply(by, &action)?;
        Ok(())
    }

    fn sync(&self, action: SyncAction) -> Result<(), SyncError> {
        let mut state = self.state();
        let (hold, _) = state.hold.apply(&action)?;
        state.hold = hold;
        Ok(())
    }

    fn held(&self) -> (bool, usize, usize) {
        let state = self.state();
        let (outgoing, incoming) = state.hold.waiting();
        (state.hold.locked, outgoing, incoming)
    }

    fn connect(&self, action: ConnectionAction) -> Result<(), CarrierError> {
        let mut state = self.state();
        // Only this machine is reached, as a real host's.
        let checked = match &action {
            ConnectionAction::Connect { invite } => invite.loopback_port().map(drop),
            ConnectionAction::Share | ConnectionAction::Disconnect => Ok(()),
        };
        let result = checked.and_then(|()| state.status.connection.apply(&action).map(drop));
        state.status = match &result {
            Ok(()) => state.status.after(&action),
            Err(why) => ConnectionStatus {
                last_error: Some(why.clone()),
                ..state.status.clone()
            },
        };
        result
    }

    fn status(&self) -> ConnectionStatus {
        self.state().status.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rig;

    impl session_conformance::Rig for Rig {
        type Host = FakeHost;
        fn host(&mut self) -> FakeHost {
            FakeHost::new()
        }
    }

    session_conformance::suite!(|| Rig);
}
