//! The local person keeps the account's promises, and refuses to sign in.

use account::{AccountAction, AccountError, Accounts};
use account_local::LocalAccount;

fn new() -> LocalAccount {
    LocalAccount::new(Some("Cody"))
}

account_conformance::suite!(new);

#[test]
fn it_is_named_from_the_configuration() {
    assert_eq!(new().state().me.name, "Cody");
    assert_eq!(LocalAccount::new(None).state().me.name, "Me");
}

#[test]
fn signing_in_is_refused_there_being_no_account_server() {
    let local = new();
    assert_eq!(local.execute(AccountAction::SignIn), Err(AccountError::NoAccountServer));
    assert!(!local.state().signed_in);
}
