//! The fake keeps the account's promises.

use account::{Me, OrgId, OrgRole, Organisation};
use account_fake::ScriptedAccounts;

fn signed_out() -> ScriptedAccounts {
    ScriptedAccounts::new(Me::local(Some("Cody")))
}

fn signing_in() -> ScriptedAccounts {
    let org = |id: &str| Organisation {
        id: OrgId(id.into()),
        name: id.into(),
        role: OrgRole::Member,
    };
    signed_out().signs_in_as(Me::account("u-1", "Cody Wright", None), vec![org("band"), org("church")])
}

account_conformance::suite!(signed_out);
account_conformance::signing_in!(signing_in);
