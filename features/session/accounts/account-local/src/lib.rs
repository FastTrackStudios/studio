//! Who Studio is with no account server: one person, named from the
//! configuration, in no organisation. The default: it never leaves the
//! machine, so Studio opens and plays with no account and no network.
//! Signing in is refused ([`account::AccountError::NoAccountServer`]):
//! an app that has the auth server wires `account-auth` instead.

use account::{AccountAction, AccountError, AccountState, Accounts, Me};

pub struct LocalAccount {
    state: AccountState,
}

impl LocalAccount {
    /// The local person, called `name` (the configuration's `person`), or "Me".
    pub fn new(name: Option<&str>) -> LocalAccount {
        LocalAccount {
            state: AccountState::signed_out(Me::local(name)),
        }
    }
}

impl Accounts for LocalAccount {
    fn execute(&self, action: AccountAction) -> Result<(), AccountError> {
        self.state.apply(&action, &self.state.me)?;
        match action {
            AccountAction::SignIn => Err(AccountError::NoAccountServer),
            // The rule refuses each of these signed out, and this is never signed in.
            AccountAction::SignOut
            | AccountAction::Refresh
            | AccountAction::SwitchOrganisation { .. }
            | AccountAction::CreateOrganisation { .. }
            | AccountAction::Invite { .. }
            | AccountAction::JoinOrganisation { .. }
            | AccountAction::RemoveFromOrganisation { .. } => Ok(()),
        }
    }

    fn state(&self) -> AccountState {
        self.state.clone()
    }
}

#[cfg(test)]
mod tests;
