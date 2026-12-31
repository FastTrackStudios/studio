//! The person's teams, asked for with their login: who's signed in is
//! [`Remote`]'s to say, and what's asked is `account-auth`'s.
//!
//! The login is one access token, in memory only, and let go an hour after,
//! at sign-out, or when the server takes it no longer. Then the person logs
//! in again on the same page as before ([`Remote::log_in`]); this device's
//! place on the account doesn't depend on it.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use account::AccountsRef;
use account_auth::{AccountServer, AuthAccounts, Shelf, Unanswered, Who};
use architect::Traced;
use serde_json::Value;
use web_drive_access::{
    native::{FileSafe, Safe as _},
    sign_in::{self, Login as Asks},
};

use super::{Page, Remote};

/// How long a login is asked with, at most.
const HELD_FOR: Duration = Duration::from_secs(60 * 60);

/// One login's token, and whose it is. It has no `Debug`: nothing says it.
pub(super) struct Login {
    account: String,
    token: String,
    until: Instant,
}

/// What's kept of the teams, beside the machines.
const TEAMS: &str = "teams.json";

impl Remote {
    /// Who the person here is and which teams they're in, `local` while
    /// nobody is signed in; signing in shows `page`.
    #[must_use]
    pub fn accounts(&self, local: account::Me, page: Page) -> AccountsRef {
        let server = Server {
            remote: self.clone(),
            page,
        };
        let shelf = File(FileSafe(self.0.folder.join(TEAMS)));
        Arc::new(Traced(AuthAccounts::new(local, Box::new(server), Box::new(shelf))))
    }

    /// Ask for the teams with `token`, just made by whoever is signed in.
    pub(super) fn hold_for_teams(&self, token: String) {
        let id = self.now().machines.account.as_ref().map(|account| account.id.clone());
        if let (Some(account), Some(at)) = (id, self.0.account.get()) {
            at.talk().login = Some(Login {
                account,
                token,
                until: Instant::now() + HELD_FOR,
            });
        }
    }

    /// The token to ask with, while there's one of whoever is signed in.
    fn login(&self) -> Option<String> {
        let id = self.now().machines.account.as_ref()?.id.clone();
        let mut talk = self.0.account.get()?.talk();
        let is_good = |login: &Login| login.account == id && Instant::now() < login.until;
        if !talk.login.as_ref().is_some_and(is_good) {
            talk.login = None;
        }
        talk.login.as_ref().map(|login| login.token.clone())
    }

    /// Log in once more on the account server's `page`, as the person who is
    /// signed in here, to ask for their teams. Takes until they have.
    ///
    /// # Errors
    ///
    /// Why there's no login, in words: also when it's somebody else's.
    pub fn log_in(&self, page: Page) -> Result<(), String> {
        let account = self.account()?;
        let id = self.now().machines.account.as_ref().map(|account| account.id.clone());
        let id = id.ok_or("nobody is signed in on this device")?;
        {
            let mut talk = account.talk();
            if talk.signing_in {
                return Err("the sign-in page is open already".into());
            }
            (talk.signing_in, talk.problem) = (true, None);
        }
        let done = self.runtime().and_then(|runtime| {
            runtime.block_on(async {
                super::show(account, page, Asks::Kept).await?;
                let fresh = sign_in::fresh(0.0).await.ok_or("the account server gave no login")?;
                if fresh.sign_in == id {
                    Ok(fresh.token)
                } else {
                    Err("that's another account: sign out here first to change to it".to_owned())
                }
            })
        });
        match done {
            Ok(token) => {
                self.hold_for_teams(token);
                // As after a sign-in: only the token is used from here on.
                super::Safe::clear(&account.held);
                account.talk().signing_in = false;
                Ok(())
            }
            Err(why) => {
                sign_in::sign_out();
                let mut talk = account.talk();
                (talk.signing_in, talk.problem) = (false, Some(why.clone()));
                Err(why)
            }
        }
    }
}

struct Server {
    remote: Remote,
    page: Page,
}

impl AccountServer for Server {
    fn who(&self) -> Option<Who> {
        let now = self.remote.now();
        now.machines.account.as_ref().map(|account| Who {
            account: account.id.clone(),
            name: account.name.clone(),
            address: account.address.clone(),
        })
    }

    fn can_ask(&self) -> bool {
        self.remote.login().is_some()
    }

    fn address(&self) -> String {
        self.remote.0.account.get().map(|at| at.server.issuer.clone()).unwrap_or_default()
    }

    /// The page is open for up to five minutes: whoever asked isn't kept
    /// waiting. How it goes is in [`Signed`](super::Signed). Someone new is
    /// signed in with nothing offered to their other devices: that's asked
    /// beside the list of them.
    fn sign_in(&self) -> Result<(), String> {
        self.remote.account()?;
        let (remote, page) = (self.remote.clone(), self.page);
        let is_new = self.who().is_none();
        let page = move || {
            // Its outcome is on the screen that shows the account.
            _ = if is_new { remote.sign_in(page, false) } else { remote.log_in(page) };
        };
        let thread = std::thread::Builder::new().name("signing in".into()).spawn(page);
        thread.map(drop).map_err(|why| why.to_string())
    }

    fn sign_out(&self) -> Result<(), String> {
        self.remote.sign_out()
    }

    fn login_is_over(&self) {
        if let Some(at) = self.remote.0.account.get() {
            at.talk().login = None;
        }
    }

    fn ask(&self, path: &str, body: &Value) -> Result<(u16, Value), Unanswered> {
        let token = self.remote.login().ok_or(Unanswered::NoLogin)?;
        let runtime = self.remote.runtime().map_err(|_| Unanswered::Unreachable)?;
        let issuer = self.address();
        let asking = sign_in::ask_server(&issuer, path, Some(token), body);
        // Whoever asks may be a task itself, on which waiting isn't allowed.
        let answer = std::thread::scope(|scope| scope.spawn(|| runtime.block_on(asking)).join());
        answer.ok().flatten().ok_or(Unanswered::Unreachable)
    }
}

/// Read by its owner alone, and written whole or not at all.
struct File(FileSafe);

impl Shelf for File {
    fn get(&self) -> Option<String> {
        self.0.get()
    }

    fn put(&self, text: &str) -> bool {
        self.0.put(text)
    }

    fn clear(&self) -> bool {
        self.0.clear()
    }
}

#[cfg(test)]
mod tests;
