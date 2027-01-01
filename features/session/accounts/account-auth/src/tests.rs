//! Against a fake account server, in memory, that answers as the real one's
//! `OrganizationService` does.

use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

use account::person_of;

use super::*;

const LINK: &str = "a-made-up-invitation-1";

#[derive(Default)]
struct World {
    who: Mutex<Option<Who>>,
    login: AtomicBool,
    /// The server takes the login no longer, though the app has it.
    ended: AtomicBool,
    unreachable: AtomicBool,
    asked: AtomicUsize,
    /// `(id, slug, name, my role)`.
    teams: Mutex<Vec<(String, String, String, String)>>,
    members: Mutex<Vec<(String, String, String)>>,
    link_used: AtomicBool,
    /// Signs out while the next request is on its way.
    leaves: AtomicBool,
    shelf: Mutex<Option<String>>,
}

impl World {
    fn new() -> Arc<World> {
        let world = World::default();
        *world.teams.lock().unwrap() = vec![
            ("0b9c".into(), "the-band".into(), "The Band".into(), "owner".into()),
            ("77aa".into(), "church".into(), "Church".into(), "member".into()),
        ];
        *world.members.lock().unwrap() = vec![
            ("u-1".into(), "Ann".into(), "owner".into()),
            ("u-2".into(), "Sam".into(), "member".into()),
        ];
        Arc::new(world)
    }

    fn is_signed_in(&self, account: &str) {
        *self.who.lock().unwrap() = Some(Who {
            account: account.into(),
            name: Some("Ann".into()),
            address: Some("ann@example.test".into()),
        });
        self.login.store(true, Ordering::Relaxed);
    }

    fn accounts(self: &Arc<World>) -> AuthAccounts {
        AuthAccounts::new(Me::local(Some("Desk")), Box::new(Fake(self.clone())), Box::new(Fake(self.clone())))
    }

    /// Signed in, and asked once.
    fn signed_in(self: &Arc<World>) -> AuthAccounts {
        let accounts = self.accounts();
        accounts.execute(AccountAction::SignIn).unwrap();
        accounts
    }
}

struct Fake(Arc<World>);

impl AccountServer for Fake {
    fn who(&self) -> Option<Who> {
        self.0.who.lock().unwrap().clone()
    }

    fn can_ask(&self) -> bool {
        self.0.login.load(Ordering::Relaxed)
    }

    fn address(&self) -> String {
        "https://account.example.test/".into()
    }

    fn sign_in(&self) -> Result<(), String> {
        self.0.is_signed_in("u-1");
        self.0.ended.store(false, Ordering::Relaxed);
        Ok(())
    }

    fn sign_out(&self) -> Result<(), String> {
        *self.0.who.lock().unwrap() = None;
        self.0.login.store(false, Ordering::Relaxed);
        Ok(())
    }

    fn login_is_over(&self) {
        self.0.login.store(false, Ordering::Relaxed);
    }

    fn ask(&self, path: &str, body: &Value) -> Result<(u16, Value), Unanswered> {
        let world = &self.0;
        world.asked.fetch_add(1, Ordering::Relaxed);
        if world.unreachable.load(Ordering::Relaxed) {
            return Err(Unanswered::Unreachable);
        }
        let refused = Ok((401, json!({"code": "invalid_credentials", "message": "invalid credentials"})));
        if world.ended.load(Ordering::Relaxed) {
            return refused;
        }
        if world.leaves.swap(false, Ordering::Relaxed) {
            self.sign_out().unwrap();
        }
        let bundle = |(id, slug, name, role): &(String, String, String, String)| json!({"organization": {"id": id, "slug": slug, "name": name, "logo": null}, "membership": {"user_id": "u-1", "role": role}});
        let mut teams = world.teams.lock().unwrap();
        let mut members = world.members.lock().unwrap();
        let answer = match path {
            wire::LIST => teams.iter().map(bundle).collect(),
            wire::MEMBERS if body["organization_id"] == "77aa" => json!([]),
            wire::MEMBERS => members
                .iter()
                .map(|(id, name, role)| json!({"member": {"user_id": id, "role": role}, "user": {"id": id, "name": name, "email": "x@example.test"}}))
                .collect(),
            wire::CREATE => {
                let slug = body["organization"]["slug"].as_str().unwrap().to_owned();
                if teams.iter().any(|team| team.1 == slug) {
                    return Ok((400, json!({"code": "invalid_input", "message": "organization slug already exists"})));
                }
                let made = (format!("id-{slug}"), slug, body["organization"]["name"].as_str().unwrap().to_owned(), "owner".to_owned());
                teams.push(made);
                bundle(teams.last().unwrap())
            }
            wire::INVITE => json!({"link": {}, "token": LINK}),
            wire::JOIN if body["link_token"] == LINK && !world.link_used.swap(true, Ordering::Relaxed) => {
                teams.push(("55ff".into(), "choir".into(), "Choir".into(), "member".into()));
                json!({"user_id": "u-1", "role": "member"})
            }
            wire::JOIN => return refused,
            wire::REMOVE => {
                members.retain(|member| body["user_id"] != member.0.as_str());
                Value::Null
            }
            _ => return Ok((404, Value::Null)),
        };
        Ok((200, answer))
    }
}

impl Shelf for Fake {
    fn get(&self) -> Option<String> {
        self.0.shelf.lock().unwrap().clone()
    }

    fn put(&self, text: &str) -> bool {
        *self.0.shelf.lock().unwrap() = Some(text.into());
        true
    }

    fn clear(&self) -> bool {
        *self.0.shelf.lock().unwrap() = None;
        true
    }
}

account_conformance::suite!(|| World::new().accounts());
account_conformance::signing_in!(|| World::new().accounts());

fn org(id: &str) -> OrgId {
    OrgId(id.into())
}

fn names(state: &AccountState) -> Vec<&str> {
    state.members.iter().map(|member| member.name.as_str()).collect()
}

#[test]
fn signed_in_the_next_start_knows_my_teams_with_no_network() {
    let world = World::new();
    let before = world.signed_in().state();
    assert_eq!(names(&before), ["Ann", "Sam"]);
    assert_eq!(before.members[1].person(), person_of("u-2"));
    assert_eq!(before.members[1].address.as_deref(), Some("x@example.test"));
    let served = serde_json::to_string(&before).unwrap();
    assert!(!served.contains("example.test"), "no address is served: {served}");

    let asked = world.asked.load(Ordering::Relaxed);
    world.login.store(false, Ordering::Relaxed);
    let again = world.accounts();
    assert_eq!(again.state(), AccountState { can_ask: false, ..before });
    assert_eq!(world.asked.load(Ordering::Relaxed), asked, "nothing was asked");
    // And what needs the server says what to do.
    assert_eq!(again.execute(AccountAction::Refresh), Err(AccountError::LogInAgain));
    again.execute(AccountAction::SwitchOrganisation { org: org("church") }).unwrap();
    assert_eq!(world.accounts().state().current, Some(org("church")));
}

#[test]
fn signing_out_leaves_nothing_of_the_account_here_and_another_never_sees_it() {
    let world = World::new();
    world.signed_in().execute(AccountAction::SignOut).unwrap();
    assert_eq!(*world.shelf.lock().unwrap(), None);

    let accounts = world.signed_in();
    // Somebody else is signed in, by the list of devices or another program.
    world.is_signed_in("u-9");
    let state = accounts.state();
    assert_eq!(state.me.account.as_deref(), Some("u-9"));
    assert!(state.organisations.is_empty() && state.members.is_empty());
    assert_eq!(*world.shelf.lock().unwrap(), None);
}

#[test]
fn an_answer_that_comes_after_signing_out_is_kept_nowhere() {
    let world = World::new();
    let accounts = world.signed_in();
    world.leaves.store(true, Ordering::Relaxed);
    _ = accounts.execute(AccountAction::Refresh);
    assert!(!accounts.state().signed_in);
    assert_eq!(*world.shelf.lock().unwrap(), None);
}

#[test]
fn a_login_that_ran_out_or_no_network_takes_nothing_away() {
    let world = World::new();
    let accounts = world.signed_in();
    let before = accounts.state();
    world.unreachable.store(true, Ordering::Relaxed);
    assert_eq!(accounts.execute(AccountAction::Refresh), Err(AccountError::Offline));
    assert_eq!(accounts.state(), before, "it can be asked again");

    world.unreachable.store(false, Ordering::Relaxed);
    world.ended.store(true, Ordering::Relaxed);
    assert_eq!(accounts.execute(AccountAction::Refresh), Err(AccountError::LogInAgain));
    assert_eq!(
        accounts.state(),
        AccountState {
            can_ask: false,
            ..before.clone()
        }
    );
    accounts.execute(AccountAction::SignIn).unwrap();
    assert_eq!(accounts.state(), before);
}

#[test]
fn an_organisation_is_made_and_studio_is_in_it() {
    let world = World::new();
    let accounts = world.signed_in();
    let make = |name: &str| accounts.execute(AccountAction::CreateOrganisation { name: name.into() });
    make("Our Choir!").unwrap();
    let state = accounts.state();
    assert_eq!(state.current, Some(org("our-choir")));
    assert_eq!(state.organisation().unwrap().role, OrgRole::Owner);
    assert_eq!(make("our choir"), Err(AccountError::NameTaken));
    assert_eq!(make("!"), Err(AccountError::NoName));
}

#[test]
fn an_invitation_is_shown_here_and_kept_and_said_nowhere() {
    let world = World::new();
    let accounts = world.signed_in();
    accounts.execute(AccountAction::Invite { role: OrgRole::Member }).unwrap();
    let state = accounts.state();
    let link = state.invitation.clone().unwrap().link;
    assert_eq!(link, format!("https://account.example.test/join?token={LINK}"));
    assert!(!format!("{state:?}").contains(LINK));
    assert!(!serde_json::to_string(&state).unwrap().contains(LINK));
    assert!(!world.shelf.lock().unwrap().as_ref().unwrap().contains(LINK));
    accounts.execute(AccountAction::SwitchOrganisation { org: org("church") }).unwrap();
    assert_eq!(accounts.state().invitation, None, "it's into the other one");
    assert_eq!(
        accounts.execute(AccountAction::Invite { role: OrgRole::Member }),
        Err(AccountError::NotAllowed { needs: OrgRole::Admin })
    );
}

#[test]
fn an_invitation_lets_in_once_and_a_spent_one_ends_no_login() {
    let world = World::new();
    let accounts = world.signed_in();
    let join = || {
        accounts.execute(AccountAction::JoinOrganisation {
            link: format!("https://account.example.test/join?token={LINK}"),
        })
    };
    join().unwrap();
    assert_eq!(accounts.state().current, Some(org("choir")));
    assert_eq!(join(), Err(AccountError::InvitationSpent));
    assert!(accounts.state().can_ask);
    world.ended.store(true, Ordering::Relaxed);
    assert_eq!(join(), Err(AccountError::LogInAgain));
    assert!(!accounts.state().can_ask);
}

#[test]
fn a_member_is_taken_out_and_i_am_not() {
    let world = World::new();
    let accounts = world.signed_in();
    let remove = |account: &str| accounts.execute(AccountAction::RemoveFromOrganisation { account: account.into() });
    assert_eq!(remove("u-1"), Err(AccountError::Myself));
    assert_eq!(remove("u-7"), Err(AccountError::NoSuchMember));
    remove("u-2").unwrap();
    assert_eq!(names(&accounts.state()), ["Ann"]);
    assert_eq!(names(&world.accounts().state()), ["Ann"]);
}
