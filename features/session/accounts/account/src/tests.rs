use alloc::{string::ToString, vec};

use super::*;

fn local() -> Me {
    Me::local(Some("Cody"))
}

fn band() -> Organisation {
    Organisation {
        id: OrgId("band".into()),
        name: "The Band".into(),
        role: OrgRole::Owner,
    }
}

fn church() -> Organisation {
    Organisation {
        id: OrgId("church".into()),
        name: "Church".into(),
        role: OrgRole::Member,
    }
}

fn signed_in() -> AccountState {
    AccountState::signed_out(local()).signed_in(Me::account("u-1", "Cody Wright", Some("c@example.org")), vec![band(), church()])
}

#[test]
fn signed_out_i_am_the_local_person_the_session_already_knows() {
    let state = AccountState::signed_out(local());
    assert_eq!(state.me.person, session::Author::LOCAL.person);
    assert_eq!(state.me.name, "Cody");
    assert!(!state.signed_in);
    assert_eq!(Me::local(None).name, "Me");
    assert_eq!(Me::local(Some(" ")).name, "Me");
}

#[test]
fn an_account_is_one_person_everywhere_and_never_the_local_one() {
    assert_eq!(person_of("u-1"), person_of("u-1"));
    assert_ne!(person_of("u-1"), person_of("u-2"));
    assert_ne!(person_of(""), PersonId(0));
    assert_eq!(Me::account("u-1", "x", None).person, person_of("u-1"));
}

#[test]
fn signing_in_puts_studio_in_my_first_organisation_or_keeps_the_one_it_was_in() {
    let state = signed_in();
    assert!(state.signed_in);
    assert_eq!(state.current, Some(OrgId("band".into())));
    let in_church = state
        .apply(
            &AccountAction::SwitchOrganisation {
                org: OrgId("church".into()),
            },
            &local(),
        )
        .unwrap();
    let again = in_church.signed_in(in_church.me.clone(), vec![band(), church()]);
    assert_eq!(again.current, Some(OrgId("church".into())), "still a member: kept");
    let left = in_church.signed_in(in_church.me.clone(), vec![band()]);
    assert_eq!(left.current, Some(OrgId("band".into())), "no longer a member: the first");
    assert_eq!(left.signed_in(left.me.clone(), vec![]).current, None);
}

#[test]
fn signing_in_is_refused_when_signed_in() {
    assert_eq!(
        signed_in().apply(&AccountAction::SignIn, &local()),
        Err(AccountError::AlreadySignedIn {
            name: "Cody Wright".into()
        })
    );
    let out = AccountState::signed_out(local());
    assert_eq!(
        out.apply(&AccountAction::SignIn, &local()),
        Ok(out.clone()),
        "checked: the implementation signs in"
    );
}

#[test]
fn signing_out_makes_me_the_local_person_again() {
    let out = signed_in().apply(&AccountAction::SignOut, &local()).unwrap();
    assert_eq!(out.me, local());
    assert!(!out.signed_in);
    assert!(out.organisations.is_empty());
    assert_eq!(out.apply(&AccountAction::SignOut, &local()), Err(AccountError::NotSignedIn));
    assert_eq!(out.apply(&AccountAction::Refresh, &local()), Err(AccountError::NotSignedIn));
}

#[test]
fn switching_is_to_one_of_mine_only() {
    let state = signed_in();
    let moved = state
        .apply(
            &AccountAction::SwitchOrganisation {
                org: OrgId("church".into()),
            },
            &local(),
        )
        .unwrap();
    assert_eq!(moved.organisation(), Some(&church()));
    assert_eq!(
        state.apply(
            &AccountAction::SwitchOrganisation {
                org: OrgId("other".into())
            },
            &local()
        ),
        Err(AccountError::NotAMember {
            org: OrgId("other".into())
        })
    );
    assert_eq!(
        AccountState::signed_out(local()).apply(&AccountAction::SwitchOrganisation { org: OrgId("band".into()) }, &local()),
        Err(AccountError::NotAMember { org: OrgId("band".into()) })
    );
}

#[test]
fn roles() {
    assert_eq!(OrgRole::from_word("owner"), OrgRole::Owner);
    assert_eq!(OrgRole::from_word("admin"), OrgRole::Admin);
    assert_eq!(OrgRole::from_word("anything"), OrgRole::Member);
    assert!(OrgRole::Admin.manages() && !OrgRole::Member.manages());
}

#[test]
fn every_action_is_in_the_schema() {
    let schema = serde_json::to_string(&action_schema()).unwrap();
    for name in ["sign_in", "sign_out", "switch_organisation", "refresh"] {
        assert!(schema.contains(name), "{name}");
    }
    assert_eq!(AccountError::NotSignedIn.to_string(), "no account is signed in");
}
