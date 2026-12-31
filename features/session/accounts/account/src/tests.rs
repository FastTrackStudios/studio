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
    for name in [
        "sign_in",
        "sign_out",
        "switch_organisation",
        "refresh",
        "create_organisation",
        "invite",
        "join_organisation",
        "remove_from_organisation",
    ] {
        assert!(schema.contains(name), "{name}");
    }
    assert_eq!(AccountError::NotSignedIn.to_string(), "no account is signed in");
}

/// Signed in, in the band with `role`, with one other member and an owner.
fn in_the_band(role: OrgRole) -> AccountState {
    let member = |account: &str, role| Member {
        account: account.into(),
        name: account.into(),
        role,
        address: None,
    };
    AccountState {
        members: vec![member("u-1", role), member("u-2", OrgRole::Member), member("u-3", OrgRole::Owner)],
        ..AccountState::signed_out(local()).signed_in(Me::account("u-1", "Cody Wright", None), vec![Organisation { role, ..band() }])
    }
}

fn remove(account: &str) -> AccountAction {
    AccountAction::RemoveFromOrganisation { account: account.into() }
}

#[test]
fn only_a_role_that_manages_changes_who_is_in_an_organisation() {
    let invite = AccountAction::Invite { role: OrgRole::Member };
    for (role, may) in [(OrgRole::Owner, true), (OrgRole::Admin, true), (OrgRole::Member, false)] {
        let state = in_the_band(role);
        assert_eq!(state.apply(&invite, &local()).is_ok(), may, "{role:?}");
        assert_eq!(state.apply(&remove("u-2"), &local()).is_ok(), may, "{role:?}");
    }
    let admin = in_the_band(OrgRole::Admin);
    assert_eq!(
        admin.apply(&remove("u-3"), &local()),
        Err(AccountError::NotAllowed { needs: OrgRole::Owner })
    );
    assert_eq!(admin.apply(&remove("u-1"), &local()), Err(AccountError::Myself));
    assert_eq!(admin.apply(&remove("u-9"), &local()), Err(AccountError::NoSuchMember));
    assert_eq!(
        admin.apply(&AccountAction::Invite { role: OrgRole::Owner }, &local()),
        Err(AccountError::OwnerByLink)
    );
    let nowhere = AccountState { current: None, ..admin };
    assert_eq!(nowhere.apply(&invite, &local()), Err(AccountError::NoOrganisation));
}

#[test]
fn what_needs_the_server_says_to_sign_in_again_when_the_login_ran_out() {
    let state = AccountState {
        can_ask: false,
        ..in_the_band(OrgRole::Owner)
    };
    let link = "a-made-up-invitation";
    let needing = [
        AccountAction::Refresh,
        AccountAction::CreateOrganisation { name: "Choir".into() },
        AccountAction::Invite { role: OrgRole::Member },
        AccountAction::JoinOrganisation { link: link.into() },
        remove("u-2"),
    ];
    for action in needing {
        assert_eq!(state.apply(&action, &local()), Err(AccountError::LogInAgain), "{action:?}");
        let out = AccountState::signed_out(local());
        assert_eq!(out.apply(&action, &local()), Err(AccountError::NotSignedIn), "{action:?}");
        assert!(!alloc::format!("{action:?}").contains(link), "a span records this");
    }
    // Signing in again is what mends it; the rest goes on.
    assert!(state.apply(&AccountAction::SignIn, &local()).is_ok());
    assert!(state.apply(&AccountAction::SignOut, &local()).is_ok());
}

#[test]
fn an_invitation_is_read_from_its_link_or_alone_and_from_nothing_else() {
    let token = "Abc-123_made.up~token";
    for link in [
        token.to_string(),
        alloc::format!(" https://account.example.test/join?token={token}&x=1#top "),
    ] {
        assert_eq!(token_of(&link), Some(token), "{link}");
    }
    for link in [
        "",
        "short",
        "https://account.example.test/join",
        "two words that are long enough",
        "token=",
    ] {
        assert_eq!(token_of(link), None, "{link}");
    }
}

#[test]
fn another_organisation_shows_neither_the_members_nor_the_invitation_of_the_one_before() {
    let mut state = signed_in();
    state.members = in_the_band(OrgRole::Owner).members;
    state.invitation = Some(Invitation {
        org: band().id,
        role: OrgRole::Member,
        link: "x".into(),
    });
    let to = |org: Organisation| AccountAction::SwitchOrganisation { org: org.id };
    assert_eq!(state.apply(&to(band()), &local()), Ok(state.clone()));
    let church = state.apply(&to(church()), &local()).unwrap();
    assert!(church.members.is_empty() && church.invitation.is_none());
}
