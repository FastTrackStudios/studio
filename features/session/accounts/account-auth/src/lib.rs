//! Who I am at the FastTrackStudio account server: [`AuthAccounts`], the
//! [`Accounts`] of whoever is signed in on this device.
//!
//! What reaches the server is the app's, an [`AccountServer`]: who signed in,
//! the login while it lasts, and sending one request. What's asked and what
//! the answers mean is here (`wire`).
//!
//! - **Reading asks no network.** Who I am is what the app's sign-in says;
//!   my organisations, and who is in the one Studio is in, are what the
//!   server last answered, kept in a [`Shelf`] for the next start.
//! - What's kept is one account's. It goes when that account signs out, and
//!   isn't read by another.
//! - A login that ran out (401) leaves everything readable, and says that
//!   changing it needs signing in again ([`AccountState::can_ask`]).
//! - No token or invitation is kept or logged.
//!
//! Tested against a fake account server in memory: nothing about anyone goes
//! to the real one from a test.

mod wire;

use std::sync::{Mutex, MutexGuard, PoisonError};

use account::{
    AccountAction, AccountError, AccountState, Accounts, Invitation, JOIN_PAGE, Me, Member, OrgId, OrgRole, Organisation, token_of,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use wire::Team;

/// Whose account is signed in on this device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Who {
    /// The server's id for them.
    pub account: String,
    pub name: Option<String>,
    pub address: Option<String>,
}

/// Why a request got no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unanswered {
    Unreachable,
    /// There's no login to ask with, or no more.
    NoLogin,
}

/// The account server, as the app reaches it.
pub trait AccountServer: Send + Sync {
    /// None: nobody is signed in on this device.
    fn who(&self) -> Option<Who>;
    /// Whether there's a login to ask with.
    fn can_ask(&self) -> bool;
    /// Its address, which its pages are under.
    fn address(&self) -> String;
    /// Sign in, or again as whoever is signed in. May answer while the
    /// person is still at it: [`can_ask`](Self::can_ask) says when it's done.
    ///
    /// # Errors
    ///
    /// Why it stopped, in words.
    fn sign_in(&self) -> Result<(), String>;
    /// # Errors
    ///
    /// Why this device is still signed in, in words.
    fn sign_out(&self) -> Result<(), String>;
    /// `POST body` to `path` with the login: the answer's status and JSON.
    ///
    /// # Errors
    ///
    /// Why there's no answer.
    fn ask(&self, path: &str, body: &Value) -> Result<(u16, Value), Unanswered>;
    /// The server takes the login no longer.
    fn login_is_over(&self);
}

/// Where what the server last said is kept, as one text, for this person only.
pub trait Shelf: Send + Sync {
    fn get(&self) -> Option<String>;
    fn put(&self, text: &str) -> bool;
    fn clear(&self) -> bool;
}

/// What the server last said to `account`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Read {
    account: String,
    teams: Vec<Team>,
    current: Option<OrgId>,
    members: Vec<Member>,
    /// Each of the `members`' addresses, which they themselves don't keep.
    addresses: Vec<Option<String>>,
}

impl Read {
    fn of(text: &str) -> Option<Read> {
        let mut read: Read = serde_json::from_str(text).ok()?;
        for (member, address) in read.members.iter_mut().zip(std::mem::take(&mut read.addresses)) {
            member.address = address;
        }
        Some(read)
    }

    fn text(&self) -> Option<String> {
        let addresses = self.members.iter().map(|member| member.address.clone()).collect();
        serde_json::to_string(&Read { addresses, ..self.clone() }).ok()
    }
}

#[derive(Default)]
struct Now {
    read: Read,
    invitation: Option<Invitation>,
}

/// How long an invitation lasts.
const INVITED_FOR: jiff::SignedDuration = jiff::SignedDuration::from_hours(7 * 24);

pub struct AuthAccounts {
    local: Me,
    server: Box<dyn AccountServer>,
    shelf: Box<dyn Shelf>,
    /// One question to the server at a time; reading doesn't wait for it.
    turn: Mutex<()>,
    now: Mutex<Now>,
}

impl AuthAccounts {
    /// Whoever `server` says is signed in, with what's on the `shelf` if it's
    /// theirs; else the `local` person. No network.
    pub fn new(local: Me, server: Box<dyn AccountServer>, shelf: Box<dyn Shelf>) -> AuthAccounts {
        // One that doesn't read is as none: the next answer replaces it.
        let read = shelf.get().and_then(|text| Read::of(&text)).unwrap_or_default();
        AuthAccounts {
            local,
            server,
            shelf,
            turn: Mutex::default(),
            now: Mutex::new(Now { read, invitation: None }),
        }
    }

    /// What's known, of whoever is signed in now. Nothing that holds it can
    /// panic halfway through a change.
    fn now(&self) -> MutexGuard<'_, Now> {
        let mut now = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        let account = self.server.who().map(|who| who.account).unwrap_or_default();
        if now.read.account != account {
            *now = Now {
                read: Read {
                    account,
                    ..Read::default()
                },
                invitation: None,
            };
            // Another's isn't left for the one who came after.
            self.shelf.clear();
        }
        now
    }

    /// Change what's known of `account`, and keep it; nothing when somebody
    /// else is signed in by now.
    fn learn(&self, account: &str, change: impl FnOnce(&mut Now)) {
        let mut now = self.now();
        if now.read.account != account {
            return;
        }
        let before = now.read.clone();
        change(&mut now);
        // Not kept, it's asked for again after the next start.
        if now.read != before
            && let Some(text) = now.read.text()
        {
            self.shelf.put(&text);
        }
    }

    fn ask(&self, path: &str, body: &Value) -> Result<Value, AccountError> {
        let answer = self.server.ask(path, body).map_err(|why| match why {
            Unanswered::Unreachable => AccountError::Offline,
            Unanswered::NoLogin => AccountError::LogInAgain,
        })?;
        wire::answered(answer)
    }

    /// Ask again for everything a screen shows, of `account`; in `wanted`
    /// from now on if I'm in it.
    fn read_again(&self, account: &str, wanted: Option<OrgId>) -> Result<(), AccountError> {
        let teams = wire::teams(&self.ask(wire::LIST, &json!({}))?)?;
        let mut current = None;
        self.learn(account, |now| {
            let is_mine = |org: &OrgId| teams.iter().any(|team| &team.organisation.id == org);
            let first = || teams.first().map(|team| team.organisation.id.clone());
            current = wanted.or_else(|| now.read.current.clone()).filter(is_mine).or_else(first);
            if now.read.current != current {
                now.read.members.clear();
                now.invitation = None;
            }
            now.read.current.clone_from(&current);
            now.read.teams.clone_from(&teams);
        });
        let Some(team) = teams.iter().find(|team| Some(&team.organisation.id) == current.as_ref()) else {
            return Ok(());
        };
        let members = wire::members(&self.ask(wire::MEMBERS, &json!({"organization_id": team.at_server}))?)?;
        self.learn(account, |now| {
            // Another may have been switched to while it was asked.
            if now.read.current == current {
                now.read.members = members;
            }
        });
        Ok(())
    }

    /// The server's id for the organisation Studio is in.
    fn here(&self) -> Result<(OrgId, String), AccountError> {
        let now = self.now();
        let read = &now.read;
        let team = read.teams.iter().find(|team| Some(&team.organisation.id) == read.current.as_ref());
        let team = team.ok_or(AccountError::NoOrganisation)?;
        Ok((team.organisation.id.clone(), team.at_server.clone()))
    }

    fn create(&self, account: &str, name: &str) -> Result<(), AccountError> {
        let made = wire::team(&self.ask(wire::CREATE, &wire::create(name))?)?;
        self.read_again(account, Some(made.organisation.id))
    }

    fn invite(&self, account: &str, role: OrgRole) -> Result<(), AccountError> {
        let (org, at_server) = self.here()?;
        let until = jiff::Timestamp::now() + INVITED_FOR;
        let token = wire::token(&self.ask(wire::INVITE, &wire::invite(&at_server, role, until))?)?;
        let link = format!("{}{JOIN_PAGE}{token}", self.server.address().trim_end_matches('/'));
        self.learn(account, |now| {
            if now.read.current.as_ref() == Some(&org) {
                now.invitation = Some(Invitation { org, role, link });
            }
        });
        Ok(())
    }

    fn join(&self, account: &str, link: &str) -> Result<(), AccountError> {
        let token = token_of(link).ok_or(AccountError::NotALink)?;
        let before: Vec<OrgId> = self.now().read.teams.iter().map(|team| team.organisation.id.clone()).collect();
        match self.ask(wire::JOIN, &json!({"link_token": token})) {
            // It answers a spent invitation as it does a login that ran out:
            // the login is over if nothing else can be asked with it either.
            Err(AccountError::LogInAgain) => {
                self.ask(wire::LIST, &json!({}))?;
                return Err(AccountError::InvitationSpent);
            }
            answer => _ = answer?,
        }
        let teams = wire::teams(&self.ask(wire::LIST, &json!({}))?)?;
        let joined = teams.into_iter().map(|team| team.organisation.id).find(|org| !before.contains(org));
        self.read_again(account, joined)
    }

    fn remove(&self, account: &str, member: &str) -> Result<(), AccountError> {
        let (org, at_server) = self.here()?;
        self.ask(wire::REMOVE, &json!({"organization_id": at_server, "user_id": member}))?;
        self.learn(account, |now| {
            if now.read.current.as_ref() == Some(&org) {
                now.read.members.retain(|one| one.account != member);
            }
        });
        Ok(())
    }

    /// Do what needs the server, as whoever is signed in now.
    fn with_server(&self, what: impl FnOnce(&str) -> Result<(), AccountError>) -> Result<(), AccountError> {
        let account = self.server.who().ok_or(AccountError::NotSignedIn)?.account;
        let done = what(&account);
        if done == Err(AccountError::LogInAgain) {
            self.server.login_is_over();
        }
        done
    }
}

impl Accounts for AuthAccounts {
    fn execute(&self, action: AccountAction) -> Result<(), AccountError> {
        let waits = match action {
            AccountAction::SignOut | AccountAction::SwitchOrganisation { .. } => None,
            AccountAction::SignIn
            | AccountAction::Refresh
            | AccountAction::CreateOrganisation { .. }
            | AccountAction::Invite { .. }
            | AccountAction::JoinOrganisation { .. }
            | AccountAction::RemoveFromOrganisation { .. } => Some(self.turn.lock().unwrap_or_else(PoisonError::into_inner)),
        };
        // The rule decides on what's known once it's this one's turn.
        self.state().apply(&action, &self.local)?;
        let done = match action {
            AccountAction::SignIn => {
                self.server.sign_in().map_err(|why| AccountError::SignInStopped { why })?;
                if self.server.can_ask() {
                    self.with_server(|account| self.read_again(account, None))
                } else {
                    Ok(())
                }
            }
            AccountAction::SignOut => {
                self.server.sign_out().map_err(|why| AccountError::Server { why })?;
                drop(self.now());
                Ok(())
            }
            AccountAction::SwitchOrganisation { org } => {
                let account = self.server.who().ok_or(AccountError::NotSignedIn)?.account;
                self.learn(&account, |now| {
                    if now.read.current.as_ref() != Some(&org) {
                        now.read.current = Some(org);
                        now.read.members.clear();
                        now.invitation = None;
                    }
                });
                Ok(())
            }
            AccountAction::Refresh => self.with_server(|account| self.read_again(account, None)),
            AccountAction::CreateOrganisation { name } => self.with_server(|account| self.create(account, &name)),
            AccountAction::Invite { role } => self.with_server(|account| self.invite(account, role)),
            AccountAction::JoinOrganisation { link } => self.with_server(|account| self.join(account, &link)),
            AccountAction::RemoveFromOrganisation { account: member } => self.with_server(|account| self.remove(account, &member)),
        };
        drop(waits);
        done
    }

    fn state(&self) -> AccountState {
        let Some(who) = self.server.who() else {
            drop(self.now());
            return AccountState::signed_out(self.local.clone());
        };
        let now = self.now();
        // An address isn't a name: a name is told to everyone in a song.
        let name = who
            .name
            .as_deref()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or(&self.local.name);
        let organisations: Vec<Organisation> = now.read.teams.iter().map(|team| team.organisation.clone()).collect();
        AccountState {
            me: Me::account(&who.account, name, who.address.as_deref()),
            signed_in: true,
            organisations,
            current: now.read.current.clone(),
            members: now.read.members.clone(),
            can_ask: self.server.can_ask(),
            invitation: now.invitation.clone(),
        }
    }
}

#[cfg(test)]
mod tests;
