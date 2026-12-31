use account::{Invitation, Me, Organisation};

use super::*;

fn member(account: &str, name: &str, role: OrgRole) -> Member {
    Member {
        account: account.into(),
        name: name.into(),
        role,
        address: Some(format!("{account}@example.test")),
    }
}

fn state(role: OrgRole, can_ask: bool) -> AccountState {
    let org = |id: &str, name: &str, role| Organisation {
        id: OrgId(id.into()),
        name: name.into(),
        role,
    };
    let orgs = vec![
        org("evening-band", "Evening Band", role),
        org("choir", "Town Choir", OrgRole::Member),
    ];
    AccountState {
        members: vec![
            member("ann", "Ann North", role),
            member("sam", "Sam Lee", OrgRole::Member),
            member("kim", "", OrgRole::Admin),
        ],
        can_ask,
        ..AccountState::signed_out(Me::local(None)).signed_in(Me::account("ann", "Ann North", None), orgs)
    }
}

#[derive(Clone, PartialEq, Props)]
struct Given {
    state: AccountState,
    narrow: bool,
}

/// The group as the settings hold it.
#[allow(non_snake_case)]
fn Page(given: Given) -> Element {
    use_context_provider(|| Search(Signal::new(String::new())));
    use_context_provider(|| Stacked(Signal::new(given.narrow)));
    rsx! {
        div { style: "height:100%;padding:12px;display:flex;flex-direction:column;gap:14px;background:{GROUND};color:#e9edf3;font-family:{FONT};font-size:13px;",
            Shown {state:given.state,waits:false,says:"",act:move|_|{}}
        }
    }
}

fn page(state: AccountState) -> String {
    let mut dom = VirtualDom::new_with_props(Page, Given { state, narrow: false });
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

fn count(page: &str, mark: &str) -> usize {
    page.matches(&format!("data-testid=\"{mark}\"")).count()
}

#[test]
fn an_owner_invites_and_removes_and_a_member_only_sees_who_is_there() {
    let owner = page(state(OrgRole::Owner, true));
    assert_eq!(
        (count(&owner, "member"), count(&owner, "member-remove"), count(&owner, "invite")),
        (3, 2, 2)
    );
    assert!(owner.contains("kim@example.test"), "one with no name is shown by their address");
    let mere = page(state(OrgRole::Member, true));
    assert_eq!(
        (count(&mere, "member"), count(&mere, "member-remove"), count(&mere, "invite")),
        (3, 0, 0)
    );
}

#[test]
fn with_no_login_the_teams_are_still_there_and_the_page_says_how_to_change_them() {
    let page = page(state(OrgRole::Owner, false));
    assert_eq!(
        (count(&page, "team"), count(&page, "member"), count(&page, "team-login")),
        (2, 3, 1)
    );
    for mark in ["invite", "member-remove", "join", "team-make"] {
        assert_eq!(count(&page, mark), 0, "{mark}");
    }
}

#[test]
fn an_invitation_is_there_to_be_sent() {
    let mut state = state(OrgRole::Owner, true);
    let link = "https://account.example.test/join?token=a-made-up-invitation";
    state.invitation = Some(Invitation {
        org: OrgId("evening-band".into()),
        role: OrgRole::Member,
        link: link.into(),
    });
    assert!(page(state.clone()).contains(link));
    // Pictures of it, when a folder for them is named.
    let Some(folder) = std::env::var_os("TEAMS_PICTURES") else { return };
    for (name, size, narrow) in [("teams-phone", (402, 874), true), ("teams-desktop", (820, 700), false)] {
        let dom = VirtualDom::new_with_props(
            Page,
            Given {
                state: state.clone(),
                narrow,
            },
        );
        let mut window = headless_window::Headless::new(dom, size, 0.0);
        window.settle(20.0);
        let file = std::path::Path::new(&folder).join(name).with_extension("png");
        headless_window::write_png(&file, &window.pixels()).unwrap();
    }
}
