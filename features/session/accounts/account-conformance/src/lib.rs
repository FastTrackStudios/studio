//! What every [`Accounts`] promises. Every implementation runs
//! `account_conformance::suite!(<make one, signed out>)`; one that can
//! sign in also runs `account_conformance::signing_in!(<make one whose
//! sign-in succeeds>)`, against a fake account server only.

use account::{AccountAction, AccountError, Accounts, OrgId, person_of};

/// It starts signed out as the local person: the session's person 0,
/// in no organisation, with no network asked.
pub fn it_starts_as_the_local_person<A: Accounts>(new: impl Fn() -> A) {
    let accounts = new();
    let state = accounts.state();
    assert!(!state.signed_in);
    assert_eq!(state.me.person, session::PersonId(0));
    assert_eq!(state.me.account, None);
    assert!(state.organisations.is_empty());
    assert_eq!(state.current, None);
}

/// Signed out, signing out, refreshing and switching are refused, and
/// change nothing.
pub fn it_refuses_what_needs_an_account<A: Accounts>(new: impl Fn() -> A) {
    let accounts = new();
    let before = accounts.state();
    assert_eq!(accounts.execute(AccountAction::SignOut), Err(AccountError::NotSignedIn));
    assert_eq!(accounts.execute(AccountAction::Refresh), Err(AccountError::NotSignedIn));
    assert_eq!(
        accounts.execute(AccountAction::SwitchOrganisation { org: OrgId("any".into()) }),
        Err(AccountError::NotAMember { org: OrgId("any".into()) })
    );
    assert_eq!(accounts.state(), before);
}

/// Signing in makes me the account's person (its id from the account's),
/// in my organisations, Studio in the first; again is refused; switching
/// is to mine only; signing out makes me the local person again.
pub fn it_signs_in_and_out<A: Accounts>(new: impl Fn() -> A) {
    let accounts = new();
    let local = accounts.state().me;
    accounts.execute(AccountAction::SignIn).expect("it signs in");
    let state = accounts.state();
    assert!(state.signed_in);
    let account = state.me.account.clone().expect("an account");
    assert_eq!(state.me.person, person_of(&account));
    assert!(!state.organisations.is_empty(), "the fake server lists at least one");
    assert_eq!(state.current.as_ref(), Some(&state.organisations[0].id));
    assert_eq!(
        accounts.execute(AccountAction::SignIn),
        Err(AccountError::AlreadySignedIn {
            name: state.me.name.clone()
        })
    );
    let last = state.organisations.last().expect("one").id.clone();
    accounts
        .execute(AccountAction::SwitchOrganisation { org: last.clone() })
        .expect("mine");
    assert_eq!(accounts.state().current, Some(last));
    assert_eq!(
        accounts.execute(AccountAction::SwitchOrganisation {
            org: OrgId("not-mine".into())
        }),
        Err(AccountError::NotAMember {
            org: OrgId("not-mine".into())
        })
    );
    accounts.execute(AccountAction::Refresh).expect("it asks again");
    assert!(accounts.state().signed_in);
    accounts.execute(AccountAction::SignOut).expect("it signs out");
    let state = accounts.state();
    assert!(!state.signed_in);
    assert_eq!(state.me, local);
}

/// The promises every implementation keeps, each a `#[test]`, in a module
/// called `conformance`.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The account's promises (`account-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn it_starts_as_the_local_person() {
                $crate::it_starts_as_the_local_person($new);
            }

            #[test]
            fn it_refuses_what_needs_an_account() {
                $crate::it_refuses_what_needs_an_account($new);
            }
        }
    };
}

/// The promises of an implementation that signs in, in a module called
/// `signing_in`.
#[macro_export]
macro_rules! signing_in {
    ($new:expr) => {
        /// Signing in and out (`account-conformance`).
        #[allow(unused_imports)]
        mod signing_in {
            use super::*;

            #[test]
            fn it_signs_in_and_out() {
                $crate::it_signs_in_and_out($new);
            }
        }
    };
}
