//! Accounts for tests: signed out as a local person, and signing in as
//! whoever the test says, in the organisations it says, by the contract's
//! rules (`account-conformance`). The generated `account::FakeAccounts`
//! answers what a test tells it; this one keeps state like the real ones.

use std::sync::{Mutex, MutexGuard, PoisonError};

use account::{AccountAction, AccountError, AccountState, Accounts, Invitation, JOIN_PAGE, Me, Member, OrgId, OrgRole, Organisation};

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
            AccountAction::CreateOrganisation { name } => {
                let mine = Member {
                    account: next.me.account.clone().unwrap_or_default(),
                    name: next.me.name.clone(),
                    role: OrgRole::Owner,
                    address: next.me.email.clone(),
                };
                let made = Organisation {
                    id: OrgId(name.to_lowercase().replace(' ', "-")),
                    name,
                    role: OrgRole::Owner,
                };
                AccountState {
                    current: Some(made.id.clone()),
                    organisations: next.organisations.iter().cloned().chain([made]).collect(),
                    members: vec![mine],
                    ..next
                }
            }
            AccountAction::Invite { role } => AccountState {
                invitation: next.current.clone().map(|org| Invitation {
                    org,
                    role,
                    link: format!("https://account.example.test{JOIN_PAGE}made-up-invitation"),
                }),
                ..next
            },
            // Whatever it lets into is the test's to say, by `signs_in_as`.
            AccountAction::JoinOrganisation { .. } => return Err(AccountError::InvitationSpent),
            AccountAction::RemoveFromOrganisation { account } => AccountState {
                members: next.members.iter().filter(|member| member.account != account).cloned().collect(),
                ..next
            },
        };
        Ok(())
    }

    fn state(&self) -> AccountState {
        self.lock().clone()
    }
}

#[cfg(test)]
mod tests;
