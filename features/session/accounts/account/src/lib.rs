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
//! - [`Member`]: someone in the organisation Studio is in. [`Invitation`]:
//!   the link that lets one person in, shown to whoever made it and told to
//!   nobody else.
//! - [`AccountState`], [`AccountAction`] (sign in, sign out, switch
//!   organisation, ask the account server again; make an organisation,
//!   invite into it, join one, take somebody out) and
//!   [`AccountState::apply`]: when each is refused. What the account server
//!   finds is the implementation's; what state it makes is
//!   [`AccountState::signed_in`].
//!
//! **Reading never needs the server**: the state is what was last kept.
//! Changing a team needs a login the server still takes
//! ([`AccountState::can_ask`]), which runs out while one stays signed in.
//!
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

/// Someone in an organisation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Member {
    /// Their id at the account server.
    pub account: String,
    /// Their name there; empty when they gave none.
    pub name: String,
    pub role: OrgRole,
    /// Their mail address, for this computer's own screen: never served.
    #[serde(skip)]
    pub address: Option<String>,
}

impl Member {
    /// Who they are in a session once they sign in.
    pub fn person(&self) -> PersonId {
        person_of(&self.account)
    }

    /// What this computer's screen calls them.
    pub fn shown(&self) -> &str {
        match (self.name.trim(), &self.address) {
            ("", Some(address)) => address,
            ("", None) => "Someone with no name",
            (name, _) => name,
        }
    }
}

/// A link that lets one person into an organisation, once. Whoever has it
/// can use it, so its `Debug` doesn't say it.
#[derive(Clone, PartialEq, Eq)]
pub struct Invitation {
    pub org: OrgId,
    pub role: OrgRole,
    pub link: String,
}

impl core::fmt::Debug for Invitation {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Invitation({}, {:?})", self.org, self.role)
    }
}

/// Who I am.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Me {
    /// The session's person: presence, and whose undo is whose.
    pub person: PersonId,
    pub name: String,
    /// My mail address, for this computer's own screen: never served.
    #[serde(skip)]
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
    /// Who is in it, as last read.
    #[serde(default)]
    pub members: Vec<Member>,
    /// The account server still takes this login: teams can be read again
    /// and changed. When not, signing in once more makes it so.
    #[serde(default)]
    pub can_ask: bool,
    /// The last invitation made here, to be sent by whoever made it. For
    /// this computer's own screen: never written, served or logged.
    #[serde(skip)]
    pub invitation: Option<Invitation>,
}

/// What a person does with their account. Its `Debug` is its name alone: a
/// span records it, and an invitation's link is nobody else's to read.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum AccountAction {
    /// Sign in at the account server (old `STUDIO_SIGN_IN`), or again when
    /// the login has run out. The browser may still be open when it's answered.
    SignIn,
    /// Sign out: Studio is the local person again.
    SignOut,
    /// Put Studio in organisation `org`, one of mine (old `STUDIO_ORG_SWITCH`).
    SwitchOrganisation { org: OrgId },
    /// Ask the account server again who I am and which organisations I'm
    /// in (old `STUDIO_ACCOUNT`, `STUDIO_ORGS`).
    Refresh,
    /// Make an organisation called `name`; I'm its owner (old
    /// `STUDIO_ORG_CREATE`).
    CreateOrganisation { name: String },
    /// Make a link that lets one person into the organisation Studio is in,
    /// as `role`, within a week (old `STUDIO_ORG_INVITE`). It's shown on this
    /// computer's own screen only.
    Invite { role: OrgRole },
    /// Join the organisation an invitation's `link` lets into (old
    /// `STUDIO_ORG_JOIN`).
    JoinOrganisation { link: String },
    /// Take the member whose account is `account` out of the organisation
    /// Studio is in (old `STUDIO_ORG_REMOVE`).
    RemoveFromOrganisation { account: String },
}

impl core::fmt::Debug for AccountAction {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            AccountAction::SignIn => "SignIn",
            AccountAction::SignOut => "SignOut",
            AccountAction::SwitchOrganisation { .. } => "SwitchOrganisation",
            AccountAction::Refresh => "Refresh",
            AccountAction::CreateOrganisation { .. } => "CreateOrganisation",
            AccountAction::Invite { .. } => "Invite",
            AccountAction::JoinOrganisation { .. } => "JoinOrganisation",
            AccountAction::RemoveFromOrganisation { .. } => "RemoveFromOrganisation",
        })
    }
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
    /// Signed in, but the account server takes this login no longer.
    #[error("sign in again to read or change your teams")]
    LogInAgain,
    /// This needs the account server, and it can't be reached.
    #[error("the account server can't be reached")]
    Offline,
    #[error("Studio is in no organisation")]
    NoOrganisation,
    #[error("only {} may do that", match needs { OrgRole::Owner => "an owner", OrgRole::Admin => "an owner or an admin", OrgRole::Member => "a member" })]
    NotAllowed { needs: OrgRole },
    #[error("an organisation's name needs a letter or a digit")]
    NoName,
    #[error("an organisation with that name already exists")]
    NameTaken,
    /// An owner is made on the account's own page, by name.
    #[error("a link can't make someone an owner")]
    OwnerByLink,
    #[error("that isn't an invitation's link")]
    NotALink,
    #[error("that invitation was used, taken back or is too old: ask for a new one")]
    InvitationSpent,
    #[error("nobody in this organisation has that account")]
    NoSuchMember,
    /// Leaving is done on the account's own page.
    #[error("that's you: leave an organisation on your account's page")]
    Myself,
    /// The account server refused: its words.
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
            members: Vec::new(),
            can_ask: false,
            invitation: None,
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
        // Whom it lists is the organisation's Studio was in.
        let members = if current == self.current {
            self.members.clone()
        } else {
            Vec::new()
        };
        AccountState {
            me,
            signed_in: true,
            organisations,
            current,
            members,
            can_ask: true,
            invitation: None,
        }
    }

    /// The organisation Studio is in.
    pub fn organisation(&self) -> Option<&Organisation> {
        let current = self.current.as_ref()?;
        self.organisations.iter().find(|org| &org.id == current)
    }

    /// The organisation Studio is in, where I'm at least `needs`.
    fn where_i_am(&self, needs: OrgRole) -> Result<&Organisation, AccountError> {
        let here = self.organisation().ok_or(AccountError::NoOrganisation)?;
        let may = match needs {
            OrgRole::Owner => here.role == OrgRole::Owner,
            OrgRole::Admin => here.role.manages(),
            OrgRole::Member => true,
        };
        may.then_some(here).ok_or(AccountError::NotAllowed { needs })
    }

    /// Signed in, with a login the account server takes.
    fn asks(&self) -> Result<(), AccountError> {
        match (self.signed_in, self.can_ask) {
            (false, _) => Err(AccountError::NotSignedIn),
            (true, false) => Err(AccountError::LogInAgain),
            (true, true) => Ok(()),
        }
    }

    /// The state after `action`, or why it's refused: signing in when
    /// signed in with a login that's still good, anything else when signed
    /// out, switching to an organisation I'm not in, changing one without
    /// the role for it. What needs the account server is only checked here
    /// (the state is the same), and the implementation makes the new one
    /// with [`signed_in`](Self::signed_in). Signing out makes `local` me again.
    pub fn apply(&self, action: &AccountAction, local: &Me) -> Result<AccountState, AccountError> {
        match action {
            AccountAction::SignIn if self.signed_in && self.can_ask => Err(AccountError::AlreadySignedIn {
                name: self.me.name.clone(),
            }),
            AccountAction::SignIn => Ok(self.clone()),
            AccountAction::SignOut if !self.signed_in => Err(AccountError::NotSignedIn),
            AccountAction::SignOut => Ok(AccountState {
                current: self.current.clone(),
                ..AccountState::signed_out(local.clone())
            }),
            AccountAction::Refresh => self.asks().map(|()| self.clone()),
            AccountAction::SwitchOrganisation { org } => {
                if !self.organisations.iter().any(|mine| &mine.id == org) {
                    return Err(AccountError::NotAMember { org: org.clone() });
                }
                let stays = self.current.as_ref() == Some(org);
                Ok(AccountState {
                    current: Some(org.clone()),
                    members: if stays { self.members.clone() } else { Vec::new() },
                    invitation: self.invitation.clone().filter(|_| stays),
                    ..self.clone()
                })
            }
            AccountAction::CreateOrganisation { name } => {
                self.asks()?;
                if !name.chars().any(|letter| letter.is_ascii_alphanumeric()) {
                    return Err(AccountError::NoName);
                }
                Ok(self.clone())
            }
            AccountAction::Invite { role } => {
                self.asks()?;
                self.where_i_am(OrgRole::Admin)?;
                match role {
                    OrgRole::Owner => Err(AccountError::OwnerByLink),
                    OrgRole::Admin | OrgRole::Member => Ok(self.clone()),
                }
            }
            AccountAction::JoinOrganisation { link } => {
                self.asks()?;
                token_of(link).map(|_| self.clone()).ok_or(AccountError::NotALink)
            }
            AccountAction::RemoveFromOrganisation { account } => {
                self.asks()?;
                self.where_i_am(OrgRole::Admin)?;
                if self.me.account.as_ref() == Some(account) {
                    return Err(AccountError::Myself);
                }
                let member = self.members.iter().find(|member| &member.account == account);
                match member.ok_or(AccountError::NoSuchMember)?.role {
                    OrgRole::Owner => self.where_i_am(OrgRole::Owner).map(|_| self.clone()),
                    OrgRole::Admin | OrgRole::Member => Ok(self.clone()),
                }
            }
        }
    }
}

/// The page an invitation's link leads to, under the account server.
pub const JOIN_PAGE: &str = "/join?token=";

/// What lets one in, in an invitation's `link`: the link whole, or its last
/// part alone.
pub fn token_of(link: &str) -> Option<&str> {
    let link = link.trim();
    let token = match link.split_once("token=") {
        Some((_, rest)) => rest.split(['&', '#']).next()?,
        None => link,
    };
    let is_one = token.len() >= 16 && token.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte));
    is_one.then_some(token)
}

/// Who I am, as Studio holds it. Every answer is as of now, and reading
/// never reaches a network. Of the actions, signing out and switching
/// organisation don't wait for one.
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
