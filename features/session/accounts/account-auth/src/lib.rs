//! Who I am at the FastTrackStudio account server: [`AuthAccounts`], the
//! [`Accounts`] over the auth repository's `auth-client` (pinned by rev).
//!
//! `auth-client` keeps the session (a [`TokenStore`]: a file natively)
//! and knows the account server's requests and answers; it sends nothing
//! itself. What sends is the app's: an [`AccountServer`] (its HTTP client)
//! and a [`SignInFlow`] (the browser redirect or device code it runs). So:
//!
//! - **Start-up asks no network**: a session saved before is read from
//!   the store, and Studio is that account's person straight away (its
//!   organisations come with the next [`AccountAction::Refresh`]).
//! - Signing in runs the flow, keeps its session, and asks the server who
//!   I am (`/oauth2/userinfo`, `auth_client::oidc::user_from`) and which
//!   organisations I'm in (`/auth/organization/list`: `auth-client` has no
//!   reader for that answer yet, so it's read here; see the README).
//! - Signing out forgets the session and asks the server to end its grant
//!   (`auth_client::oidc::revoke_request_body`), not waiting on the answer
//!   to be signed out here.
//!
//! Tested against a fake account server in the tests only: nothing about
//! anyone goes to the real one from a test.
//!
//! Empty on Apple Silicon Macs until `auth-client`'s tree builds there
//! (the crate's manifest says why).
#![cfg(not(all(target_os = "macos", target_arch = "aarch64")))]

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use account::{AccountAction, AccountError, AccountState, Accounts, Me, OrgId, OrgRole, Organisation};
use auth_client::{StoredSession, TokenStore, oidc};

/// Where the organisations I'm in are listed (`GET`, the session's
/// bearer token): the auth server's `listOrganizations`.
pub const ORGANISATIONS_PATH: &str = "/auth/organization/list";
/// Who a token is (`GET`, bearer): OIDC's user info.
pub const USERINFO_PATH: &str = "/oauth2/userinfo";

/// The account server, as the app reaches it: one request, its status and
/// body, or why it couldn't be sent.
pub trait AccountServer: Send + Sync {
    /// `GET path`, with `Authorization: Bearer <bearer>`.
    fn get(&self, path: &str, bearer: &str) -> Result<(u16, String), String>;
    /// `POST path`, a form-encoded `body`.
    fn post_form(&self, path: &str, body: &str) -> Result<(u16, String), String>;
}

/// Signing in, as the app does it (the system browser and a loopback
/// redirect, or a device code): the session it ends with.
pub trait SignInFlow: Send + Sync {
    fn sign_in(&self) -> Result<StoredSession, String>;
}

/// The organisations in the server's `listOrganizations` answer: each
/// `{organization: {id, name, slug, …}, membership: {role, …}}`.
pub fn organisations_from(status: u16, body: &str) -> Result<Vec<Organisation>, AccountError> {
    let server = |why: String| AccountError::Server { why };
    if status == 401 {
        return Err(server("the session has ended: sign in again".into()));
    }
    let json: serde_json::Value = serde_json::from_str(body).map_err(|why| server(format!("its answer doesn't read: {why}")))?;
    if !(200..300).contains(&status) {
        let message = json.get("message").and_then(serde_json::Value::as_str).unwrap_or("refused");
        return Err(server(format!("{status}: {message}")));
    }
    let list = json.as_array().ok_or_else(|| server("its answer isn't a list".into()))?;
    list.iter()
        .map(|one| {
            let text = |value: &serde_json::Value, field: &str| {
                value
                    .get(field)
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned)
                    .ok_or_else(|| server(format!("an organisation has no {field}")))
            };
            let organisation = one
                .get("organization")
                .ok_or_else(|| server("an entry has no organization".into()))?;
            let role = one.get("membership").map(|m| text(m, "role")).transpose()?.unwrap_or_default();
            Ok(Organisation {
                id: OrgId(text(organisation, "slug")?),
                name: text(organisation, "name")?,
                role: OrgRole::from_word(&role),
            })
        })
        .collect()
}

/// Who I am at the account server.
pub struct AuthAccounts {
    local: Me,
    client_id: String,
    store: Arc<dyn TokenStore>,
    server: Arc<dyn AccountServer>,
    flow: Arc<dyn SignInFlow>,
    state: Mutex<AccountState>,
}

/// The person a kept session is, before the server has been asked: its
/// user id, named by its email when it has one.
fn me_of(session: &StoredSession) -> Option<Me> {
    let account = session.user_id.as_deref()?;
    let name = session.email.as_deref().unwrap_or(account);
    Some(Me::account(account, name, session.email.as_deref()))
}

impl AuthAccounts {
    /// Signed in as the session `store` keeps, if any (read from the
    /// store: no network), else the `local` person. `client_id` is Studio's
    /// at the server.
    pub fn new(
        local: Me,
        client_id: &str,
        store: Arc<dyn TokenStore>,
        server: Arc<dyn AccountServer>,
        flow: Arc<dyn SignInFlow>,
    ) -> AuthAccounts {
        let signed_out = AccountState::signed_out(local.clone());
        // A store that can't be read is signed out: signing in again mends it.
        let kept = store.load().ok().flatten().and_then(|session| me_of(&session));
        let state = match kept {
            Some(me) => signed_out.signed_in(me, Vec::new()),
            None => signed_out,
        };
        AuthAccounts {
            local,
            client_id: client_id.into(),
            store,
            server,
            flow,
            state: Mutex::new(state),
        }
    }

    /// Nothing that holds it can panic halfway through a change.
    fn lock(&self) -> MutexGuard<'_, AccountState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn session(&self) -> Result<StoredSession, AccountError> {
        self.store
            .load()
            .map_err(|why| AccountError::Server { why: why.to_string() })?
            .ok_or(AccountError::NotSignedIn)
    }

    /// Ask the server who `session` is and which organisations they're in.
    fn ask(&self, session: &StoredSession) -> Result<(Me, Vec<Organisation>), AccountError> {
        let server = |why: String| AccountError::Server { why };
        let (status, body) = self.server.get(USERINFO_PATH, &session.token).map_err(server)?;
        if status == 401 {
            return Err(server("the session has ended: sign in again".into()));
        }
        if !(200..300).contains(&status) {
            return Err(server(format!("who am I: {status}")));
        }
        let user = oidc::user_from(&body).map_err(|why| server(why.to_string()))?;
        let name = user.name.clone().or_else(|| user.email.clone()).unwrap_or_else(|| user.sub.clone());
        let me = Me::account(&user.sub, &name, user.email.as_deref());
        let (status, body) = self.server.get(ORGANISATIONS_PATH, &session.token).map_err(server)?;
        Ok((me, organisations_from(status, &body)?))
    }
}

impl Accounts for AuthAccounts {
    fn execute(&self, action: AccountAction) -> Result<(), AccountError> {
        let mut state = self.lock();
        let next = state.apply(&action, &self.local)?;
        *state = match action {
            AccountAction::SignIn => {
                let session = self.flow.sign_in().map_err(|why| AccountError::SignInStopped { why })?;
                let (me, organisations) = self.ask(&session)?;
                let session = StoredSession {
                    user_id: Some(me.account.clone().unwrap_or_default()),
                    email: me.email.clone(),
                    ..session
                };
                self.store
                    .save(&session)
                    .map_err(|why| AccountError::Server { why: why.to_string() })?;
                next.signed_in(me, organisations)
            }
            AccountAction::Refresh => {
                let (me, organisations) = self.ask(&self.session()?)?;
                next.signed_in(me, organisations)
            }
            AccountAction::SignOut => {
                if let Ok(session) = self.session() {
                    let token = session.refresh_token.as_deref().unwrap_or(&session.token);
                    // Signed out here either way: the grant ends at the
                    // server when it's reached, and expires when it isn't.
                    let _ = self
                        .server
                        .post_form(oidc::REVOKE_PATH, &oidc::revoke_request_body(&self.client_id, token));
                }
                self.store.clear().map_err(|why| AccountError::Server { why: why.to_string() })?;
                next
            }
            AccountAction::SwitchOrganisation { .. } => next,
        };
        Ok(())
    }

    fn state(&self) -> AccountState {
        self.lock().clone()
    }
}

#[cfg(test)]
mod tests;
