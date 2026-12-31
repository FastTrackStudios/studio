//! The person's teams, as the settings show and change them: the engine's
//! accounts ([`Engine::accounts`]), which agents use as well.

use std::sync::mpsc;

use account::{AccountAction, AccountState, Accounts as _, AccountsRef};
use elsewhere_view::sentence;
use studio_assembly::remote::Remote;
use studio_engine::Engine;

use super::PAGE;
use crate::machines::{apart, machines};

/// Who one is is known by who signed in on this device from now on.
pub(in crate::machines) fn open(engine: &Engine, remote: &Remote) {
    // Signed out, one is still whom the configuration names.
    let local = engine
        .accounts()
        .map_or_else(|| account::Me::local(None), |accounts| accounts.state().me);
    engine.open_accounts(remote.accounts(local, PAGE));
}

fn accounts() -> Option<AccountsRef> {
    machines()?.engine.accounts()
}

/// As it's known now: nothing is asked.
pub(crate) fn state() -> Option<AccountState> {
    accounts().map(|accounts| accounts.state())
}

/// Do it apart, for the server may take a while. What's told is empty once
/// it's done, or why it isn't.
pub(crate) fn act(action: AccountAction) -> mpsc::Receiver<String> {
    let (tell, told) = mpsc::channel();
    apart(move || {
        let Some(accounts) = accounts() else { return };
        let done = accounts.execute(action);
        // The page may be closed by now: nobody's left to be told.
        _ = tell.send(done.err().map_or_else(String::new, |why| sentence(&why.to_string())));
    });
    told
}
