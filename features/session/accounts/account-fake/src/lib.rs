//! Accounts for tests: signed out as a local person, and signing in as
//! whoever the test says, in the organisations it says, by the contract's
//! rules (`account-conformance`). The generated `account::FakeAccounts`
//! answers what a test tells it; this one keeps state like the real ones.

use std::sync::{Mutex, MutexGuard, PoisonError};

use account::{AccountAction, AccountError, AccountState, Accounts, Me, Organisation};

pub struct ScriptedAccounts {
    local: Me,
    /// Who signing in signs in as; None: the account server can't be reached.
    account: Option<(Me, Vec<Organisation>)>,
    state: Mutex<AccountState>,
}

impl ScriptedAccounts {
    /// Signed out as `local`; signing in can't reach a server.
    pub fn new(local: Me) -> ScriptedAccounts {
        ScriptedAccounts {
            state: Mutex::new(AccountState::signed_out(local.clone())),
            local,
            account: None,
        }
    }

    /// Signing in signs in as `me`, in `organisations`.
    pub fn signs_in_as(self, me: Me, organisations: Vec<Organisation>) -> ScriptedAccounts {
        ScriptedAccounts {
            account: Some((me, organisations)),
            ..self
        }
    }

    /// Nothing that holds it can panic halfway through a change.
    fn lock(&self) -> MutexGuard<'_, AccountState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Accounts for ScriptedAccounts {
    fn execute(&self, action: AccountAction) -> Result<(), AccountError> {
        let mut state = self.lock();
        let next = state.apply(&action, &self.local)?;
        *state = match action {
            AccountAction::SignIn | AccountAction::Refresh => {
                let (me, organisations) = self.account.clone().ok_or(AccountError::Server {
                    why: "the fake account server can't be reached".into(),
                })?;
                next.signed_in(me, organisations)
            }
            AccountAction::SignOut | AccountAction::SwitchOrganisation { .. } => next,
        };
        Ok(())
    }

    fn state(&self) -> AccountState {
        self.lock().clone()
    }
}

#[cfg(test)]
mod tests;
