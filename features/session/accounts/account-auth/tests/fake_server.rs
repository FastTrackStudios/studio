//! Account-auth against a fake account server, in memory: the requests
//! `auth-client` describes, answered here. Nothing reaches a real server.
#![cfg(not(all(target_os = "macos", target_arch = "aarch64")))]

use std::sync::{Arc, Mutex};

use account::{AccountAction, AccountError, Accounts, Me, OrgId, OrgRole, person_of};
use account_auth::{AccountServer, AuthAccounts, ORGANISATIONS_PATH, SignInFlow, USERINFO_PATH, organisations_from};
use auth_client::{MemoryTokenStore, StoredSession, TokenStore};

const ORGS: &str = r#"[
  {"organization": {"id": "0b9c", "name": "The Band", "slug": "the-band", "logo": null, "metadata_json": null},
   "membership": {"id": "m1", "organization_id": "0b9c", "user_id": "u-1", "role": "owner"}},
  {"organization": {"id": "77aa", "name": "Church", "slug": "church"},
   "membership": {"role": "member"}}
]"#;

/// Answers like the account server, and remembers what it was asked.
#[derive(Default)]
struct FakeServer {
    asked: Mutex<Vec<String>>,
    /// Every request answered 401: the session has ended there.
    ended: bool,
}

impl AccountServer for FakeServer {
    fn get(&self, path: &str, bearer: &str) -> Result<(u16, String), String> {
        self.asked.lock().unwrap().push(format!("GET {path}"));
        if self.ended || bearer != "token-1" {
            return Ok((401, r#"{"code": "session_expired", "message": "expired"}"#.into()));
        }
        match path {
            USERINFO_PATH => Ok((200, r#"{"sub": "u-1", "email": "c@example.org", "name": "Cody Wright"}"#.into())),
            ORGANISATIONS_PATH => Ok((200, ORGS.into())),
            _ => Ok((404, "{}".into())),
        }
    }

    fn post_form(&self, path: &str, body: &str) -> Result<(u16, String), String> {
        self.asked.lock().unwrap().push(format!("POST {path} {body}"));
        Err("unreachable".into())
    }
}

/// Signs in at once with token-1, or doesn't.
struct Flow(bool);

impl SignInFlow for Flow {
    fn sign_in(&self) -> Result<StoredSession, String> {
        match self.0 {
            true => Ok(StoredSession::new("token-1").with_refresh_token("refresh-1")),
            false => Err("the browser was closed".into()),
        }
    }
}

fn accounts(store: Arc<MemoryTokenStore>, server: Arc<FakeServer>, signs_in: bool) -> AuthAccounts {
    AuthAccounts::new(Me::local(Some("Cody")), "studio", store, server, Arc::new(Flow(signs_in)))
}

fn signed_out() -> AuthAccounts {
    accounts(Arc::new(MemoryTokenStore::new()), Arc::new(FakeServer::default()), true)
}

account_conformance::suite!(signed_out);
account_conformance::signing_in!(signed_out);

#[test]
fn signing_in_keeps_the_session_and_lists_my_organisations() {
    let store = Arc::new(MemoryTokenStore::new());
    let accounts = accounts(store.clone(), Arc::new(FakeServer::default()), true);
    accounts.execute(AccountAction::SignIn).unwrap();
    let state = accounts.state();
    assert_eq!(state.me.name, "Cody Wright");
    assert_eq!(state.me.person, person_of("u-1"));
    assert_eq!(state.organisations.len(), 2);
    assert_eq!(state.organisations[0].id, OrgId("the-band".into()));
    assert_eq!(state.organisations[0].role, OrgRole::Owner);
    assert_eq!(state.current, Some(OrgId("the-band".into())));
    let kept = store.load().unwrap().unwrap();
    assert_eq!((kept.token.as_str(), kept.user_id.as_deref()), ("token-1", Some("u-1")));
}

#[test]
fn starting_with_a_kept_session_asks_no_network() {
    let store = Arc::new(MemoryTokenStore::new());
    store
        .save(&StoredSession::new("token-1").with_user_id("u-1").with_email("c@example.org"))
        .unwrap();
    let server = Arc::new(FakeServer::default());
    let accounts = accounts(store, server.clone(), true);
    let state = accounts.state();
    assert!(state.signed_in);
    assert_eq!(state.me.person, person_of("u-1"));
    assert!(server.asked.lock().unwrap().is_empty(), "nothing asked at start-up");
    // Asked only when told to.
    accounts.execute(AccountAction::Refresh).unwrap();
    assert_eq!(accounts.state().organisations.len(), 2);
    assert_eq!(server.asked.lock().unwrap().len(), 2);
}

#[test]
fn signing_out_forgets_the_session_even_when_the_server_cant_be_reached() {
    let store = Arc::new(MemoryTokenStore::new());
    let server = Arc::new(FakeServer::default());
    let accounts = accounts(store.clone(), server.clone(), true);
    accounts.execute(AccountAction::SignIn).unwrap();
    accounts.execute(AccountAction::SignOut).unwrap();
    assert!(store.load().unwrap().is_none());
    assert_eq!(accounts.state().me, Me::local(Some("Cody")));
    let asked = server.asked.lock().unwrap();
    assert!(
        asked
            .last()
            .unwrap()
            .starts_with("POST /oauth2/revoke token=refresh-1&client_id=studio"),
        "{asked:?}"
    );
}

#[test]
fn a_sign_in_that_doesnt_finish_changes_nothing() {
    let store = Arc::new(MemoryTokenStore::new());
    let accounts = accounts(store.clone(), Arc::new(FakeServer::default()), false);
    assert_eq!(
        accounts.execute(AccountAction::SignIn),
        Err(AccountError::SignInStopped {
            why: "the browser was closed".into()
        })
    );
    assert!(!accounts.state().signed_in);
    assert!(store.load().unwrap().is_none());
}

#[test]
fn a_session_ended_at_the_server_is_said_so() {
    let store = Arc::new(MemoryTokenStore::new());
    store.save(&StoredSession::new("token-1").with_user_id("u-1")).unwrap();
    let server = Arc::new(FakeServer {
        ended: true,
        ..FakeServer::default()
    });
    let accounts = accounts(store, server, true);
    let refused = accounts.execute(AccountAction::Refresh).unwrap_err();
    assert!(
        matches!(&refused, AccountError::Server { why } if why.contains("sign in again")),
        "{refused:?}"
    );
}

#[test]
fn the_organisation_list_is_read_or_refused() {
    assert_eq!(organisations_from(200, ORGS).unwrap().len(), 2);
    assert_eq!(organisations_from(200, "[]").unwrap(), vec![]);
    assert!(organisations_from(200, "{}").is_err());
    assert!(organisations_from(200, r#"[{"organization": {"name": "x"}}]"#).is_err());
    assert!(
        organisations_from(500, r#"{"message": "down"}"#)
            .unwrap_err()
            .to_string()
            .contains("500: down")
    );
    assert!(organisations_from(401, "").is_err());
}
