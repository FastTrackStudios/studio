//! Who I am: the person Studio acts as, the organisations they belong to,
//! and whether an account is signed in.
//!
//! - [`Me`]: a person, by the **same** [`session::PersonId`] the session
//!   uses for presence and for each person's undo. Signed out, it's the
//!   local person ([`PersonId(0)`](session::PersonId), whom an unnamed
//!   command-line or MCP client already acts as: `session::Author::LOCAL`),
//!   named from the configuration. Signed in, it's the account's person,
//!   its id [`person_of`] the account's id at the account server: the same
//!   on every device, never 0.
//! - [`Organisation`]: an organisation I'm in, and my role there.
//! - [`AccountState`], [`AccountAction`] (sign in, sign out, switch
//!   organisation, ask the account server again) and
//!   [`AccountState::apply`]: when each is refused. What signing in finds
//!   is the implementation's; what state it makes is [`AccountState::signed_in`].
//! - [`Accounts`]: the service. `account-local` is the default (one
//!   person, no network); `account-auth` signs in at the auth server.
//!
//! Studio opens and plays with no account and no network: nothing here is
//! needed to play, and the local implementation never leaves the machine.
//! Accounts are **not** project document state.
//!
//! Old Studio, at `6985ad98f`: `apps/studio/src/actions.rs`'s
//! `STUDIO_ACCOUNT` (signed in or out, who, the organisations),
//! `STUDIO_SIGN_IN` (already signed in answers so), `STUDIO_ORGS`,
//! `STUDIO_ORG_SWITCH` (one of mine), and the auth repository's
//! `auth-client` (`orgs::Organization`: id, name, slug, role).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use session::PersonId;

/// An organisation, by its slug at the account server (lower-case
/// letters, digits and `-`): what links and files name it by.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct OrgId(pub String);

impl core::fmt::Display for OrgId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

/// My role in an organisation (the auth server's roles).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OrgRole {
    Owner,
    Admin,
    Member,
}

impl OrgRole {
    /// The auth server's word for it; anything else is a member.
    pub fn from_word(word: &str) -> OrgRole {
        match word {
            "owner" => OrgRole::Owner,
            "admin" => OrgRole::Admin,
            _ => OrgRole::Member,
        }
    }

    /// Whether this role invites and removes members (old
    /// `STUDIO_ORG_MEMBERS`'s `manage`).
    pub fn manages(self) -> bool {
        match self {
            OrgRole::Owner | OrgRole::Admin => true,
            OrgRole::Member => false,
        }
    }
}

/// An organisation I'm in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Organisation {
    pub id: OrgId,
    pub name: String,
    pub role: OrgRole,
}

/// Who I am.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Me {
    /// The session's person: presence, and whose undo is whose.
    pub person: PersonId,
    pub name: String,
    #[serde(default)]
    pub email: Option<String>,
    /// My id at the account server; None for the local person.
    #[serde(default)]
    pub account: Option<String>,
}

impl Me {
    /// The local person: who Studio is with no account, the session's
    /// [`PersonId(0)`](PersonId). Named `name`, or "Me".
    pub fn local(name: Option<&str>) -> Me {
        Me {
            person: PersonId(0),
            name: name.filter(|name| !name.trim().is_empty()).unwrap_or("Me").into(),
            email: None,
            account: None,
        }
    }

    /// The person an account is: its person id from the account's id.
    pub fn account(account: &str, name: &str, email: Option<&str>) -> Me {
        Me {
            person: person_of(account),
            name: name.into(),
            email: email.map(Into::into),
            account: Some(account.into()),
        }
    }
}

/// The session's person id for an account id at the account server: the
/// same on every device, never 0 (the local person's). FNV-1a, 64 bits.
pub fn person_of(account: &str) -> PersonId {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in account.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    PersonId(if hash == 0 { 1 } else { hash })
}

/// Who I am, and where.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AccountState {
    pub me: Me,
    pub signed_in: bool,
    pub organisations: Vec<Organisation>,
    /// The organisation Studio is in (old "here").
    pub current: Option<OrgId>,
}

/// What a person does with their account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum AccountAction {
    /// Sign in at the account server (old `STUDIO_SIGN_IN`).
    SignIn,
    /// Sign out: Studio is the local person again.
    SignOut,
    /// Put Studio in organisation `org`, one of mine (old `STUDIO_ORG_SWITCH`).
    SwitchOrganisation { org: OrgId },
    /// Ask the account server again who I am and which organisations I'm
    /// in (old `STUDIO_ACCOUNT`, `STUDIO_ORGS`).
    Refresh,
}

/// Why an account action was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum AccountError {
    #[error("already signed in as {name}")]
    AlreadySignedIn { name: String },
    #[error("no account is signed in")]
    NotSignedIn,
    #[error("I'm not in organisation `{org}`")]
    NotAMember { org: OrgId },
    #[error("there's no account server here: Studio is the local person")]
    NoAccountServer,
    /// Signing in didn't finish (closed, timed out, refused): its words.
    #[error("signing in didn't finish: {why}")]
    SignInStopped { why: String },
    /// The account server refused, or couldn't be reached: its words.
    #[error("the account server: {why}")]
    Server { why: String },
}

impl AccountState {
    /// Signed out: the local person, in no organisation.
    pub fn signed_out(local: Me) -> AccountState {
        AccountState {
            me: local,
            signed_in: false,
            organisations: Vec::new(),
            current: None,
        }
    }

    /// Signed in as `me`, in `organisations`: in the organisation Studio
    /// was in if I'm still in it, else my first.
    pub fn signed_in(&self, me: Me, organisations: Vec<Organisation>) -> AccountState {
        let current = self
            .current
            .clone()
            .filter(|current| organisations.iter().any(|org| &org.id == current))
            .or_else(|| organisations.first().map(|org| org.id.clone()));
        AccountState {
            me,
            signed_in: true,
            organisations,
            current,
        }
    }

    /// The organisation Studio is in.
    pub fn organisation(&self) -> Option<&Organisation> {
        let current = self.current.as_ref()?;
        self.organisations.iter().find(|org| &org.id == current)
    }

    /// The state after `action`, or why it's refused: signing in when
    /// signed in, signing out or refreshing when not, switching to an
    /// organisation I'm not in. Signing in and refreshing need the
    /// account server: here they're only checked (the state is the same),
    /// and the implementation makes the new one with [`signed_in`](Self::signed_in).
    /// Signing out makes `local` me again.
    pub fn apply(&self, action: &AccountAction, local: &Me) -> Result<AccountState, AccountError> {
        match action {
            AccountAction::SignIn if self.signed_in => Err(AccountError::AlreadySignedIn {
                name: self.me.name.clone(),
            }),
            AccountAction::SignIn => Ok(self.clone()),
            AccountAction::SignOut | AccountAction::Refresh if !self.signed_in => Err(AccountError::NotSignedIn),
            AccountAction::SignOut => Ok(AccountState {
                current: self.current.clone(),
                ..AccountState::signed_out(local.clone())
            }),
            AccountAction::Refresh => Ok(self.clone()),
            AccountAction::SwitchOrganisation { org } => {
                if !self.organisations.iter().any(|mine| &mine.id == org) {
                    return Err(AccountError::NotAMember { org: org.clone() });
                }
                Ok(AccountState {
                    current: Some(org.clone()),
                    ..self.clone()
                })
            }
        }
    }
}

/// Who I am, as Studio holds it. Every answer is as of now; only
/// [`AccountAction::SignIn`] and [`AccountAction::Refresh`] may reach a
/// network, and only when asked.
#[architect::service(fake)]
pub trait Accounts {
    /// Run an action, by [`AccountState::apply`]'s rule.
    #[traced(name = "account action", record(action))]
    fn execute(&self, action: AccountAction) -> Result<(), AccountError>;

    #[traced(skip)]
    fn state(&self) -> AccountState;
}

/// The JSON Schema of [`AccountAction`].
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(AccountAction)
}

#[cfg(test)]
mod tests;
