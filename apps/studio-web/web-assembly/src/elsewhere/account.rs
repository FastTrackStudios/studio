//! This browser signed in with the person's account: their computers are
//! known here by themselves (`account-devices` says how they're asked for;
//! an installed Session's end is `studio-assembly`'s `remote/account.rs`).
//!
//! The account server's page takes this one's place and comes back to the
//! app's callback address. There [`Elsewhere::came_back`] puts this browser's
//! own key on the account, with a login that's used once and kept nowhere.
//! Signed out or taken off the account, the browser forgets its key, and all
//! the computers it knew by it.

use account_devices::{Ask, Devices, Me, Refused, Sign, answered};
use drive_access::SignIn;
use home_machine::machines::Machines;
use iroh::SecretKey;
use serde::{Deserialize, Serialize};
use sound_link::device::OUR_RELAY;
use wasm_bindgen_futures::spawn_local;

use super::{Elsewhere, KEPT, read, storage};
use crate::sign_in;

/// How the sign-in on the callback page went, for the page it goes back to.
const WENT: &str = "fts-account-went";

/// The account, as the page shows it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Signed {
    pub signed_in: bool,
    pub address: Option<String>,
    /// The account server's name for whose it is, and their own.
    pub me: Option<(String, Option<String>)>,
    /// The account takes no devices until its mail address is confirmed.
    pub unconfirmed: bool,
    pub problem: Option<String>,
}

/// Why this browser isn't on the account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Went {
    unconfirmed: bool,
    why: String,
}

impl From<&Refused> for Went {
    fn from(why: &Refused) -> Went {
        Went {
            unconfirmed: *why == Refused::Unconfirmed,
            why: why.to_string(),
        }
    }
}

impl Elsewhere {
    #[must_use]
    pub fn signed(&self) -> Signed {
        let now = self.0.now.borrow();
        let account = now.machines.account.as_ref();
        Signed {
            signed_in: account.is_some(),
            address: account.and_then(|account| account.address.clone()),
            me: account.map(|account| (account.id.clone(), account.name.clone())),
            unconfirmed: now.went.as_ref().is_some_and(|went| went.unconfirmed),
            problem: now.went.as_ref().map(|went| went.why.clone()),
        }
    }

    /// On the callback page (`callback`, its path): whether the issuer came
    /// back with a login for this browser. Then it's on the account, or the
    /// page this goes back to (`home`, if none is known) says why not.
    pub async fn came_back(&self, server: &SignIn, callback: &str, home: &str) -> bool {
        let Some((login, back)) = sign_in::finish_once(callback, home).await else {
            return false;
        };
        let done = match login {
            Ok(login) => self.introduce(server, login).await,
            Err(why) => Err(Refused::NotAsked { why }),
        };
        if let (Err(why), Some(storage)) = (&done, session_storage())
            && let Ok(went) = serde_json::to_string(&Went::from(why))
        {
            let _ = storage.set_item(WENT, &went);
        }
        sign_in::go_back(&back);
        true
    }

    async fn introduce(&self, server: &SignIn, login: sign_in::Once) -> Result<(), Refused> {
        let not_asked = |why| Refused::NotAsked { why };
        self.browser().await.map_err(not_asked)?;
        self.key().map_err(not_asked)?;
        self.change(|machines| machines.leaving = false).map_err(not_asked)?;
        self.ask(server, Some(login.token), |me, sign, at| me.introduce(sign, at))
            .await
            .map_err(Refused::at_introduction)?;
        self.change(|machines| {
            if let Some(account) = &mut machines.account {
                account.address = login.email;
                account.name = login.name;
            }
        })
        .map_err(not_asked)
    }

    /// What's due now: which computers there are, or leaving the account.
    /// Nothing is asked for a browser that isn't on one.
    pub async fn ask_again(&self, server: &SignIn) {
        self.take_in_kept();
        let (signed_in, leaving) = {
            let now = self.0.now.borrow();
            (now.machines.account.is_some(), now.machines.leaving)
        };
        if leaving {
            _ = self.ask(server, None, |me, sign, at| me.remove(&me.key, sign, at)).await;
        } else if signed_in {
            _ = self.ask(server, None, |me, sign, at| me.list(sign, at)).await;
        }
    }

    /// Off the account: no computer is known here any more, at once. The key
    /// goes when the server has been told, which is tried until it has.
    ///
    /// A sign-in given up before the account took this browser ends nothing:
    /// what a code paired stays, and a key that no computer knows goes.
    pub fn sign_out(&self, server: &SignIn) {
        self.take_in_kept();
        self.0.now.borrow_mut().went = None;
        let (never_on, knows_none) = {
            let machines = &self.0.now.borrow().machines;
            (machines.account.is_none() && !machines.leaving, machines.known.is_empty())
        };
        if never_on {
            if knows_none {
                self.forget_all();
            }
            return;
        }
        let left = self.change(|machines| {
            *machines = Machines {
                leaving: machines.leaving || machines.account.is_some(),
                ..Machines::default()
            };
        });
        if let Err(why) = left {
            self.0.now.borrow_mut().went = Some(Went { unconfirmed: false, why });
        }
        let (here, server) = (self.clone(), server.clone());
        spawn_local(async move { here.ask_again(&server).await });
    }

    /// Take the computer whose key is `key` off the account.
    ///
    /// # Errors
    ///
    /// It's still on it, and why, in words.
    pub async fn remove(&self, server: &SignIn, key: &str) -> Result<(), String> {
        self.ask(server, None, |me, sign, at| me.remove(key, sign, at))
            .await
            .map_err(|why| format!("it's still on your account: {why}"))
    }

    async fn ask(&self, server: &SignIn, token: Option<String>, what: impl FnOnce(&Me, Sign<'_>, i64) -> Ask) -> Result<(), Refused> {
        let key = self.key().map_err(|why| Refused::NotAsked { why })?;
        let me = Me {
            server: server.issuer.clone(),
            key: key.public().to_string(),
            name: self.name(),
            kind: "web".into(),
            relay: OUR_RELAY.into(),
        };
        let at = self.0.now.borrow_mut().clock.next(js_sys::Date::now() as i64);
        let ask = what(&me, &|text| key.sign(text).to_bytes(), at);
        let answer = answered(sign_in::ask_server(&server.issuer, ask.path, token, &ask.body).await);
        self.hear(&key, &answer);
        answer.map(drop)
    }

    /// The server's answer to `key`, this browser's when it was asked.
    fn hear(&self, key: &SecretKey, answer: &Result<Devices, Refused>) {
        self.take_in_kept();
        let (same, was_on, leaving) = {
            let now = self.0.now.borrow();
            let same = now.key.as_ref().is_some_and(|mine| mine.public() == key.public());
            (same, now.machines.account.is_some(), now.machines.leaving)
        };
        if !same {
            return;
        }
        let me = key.public().to_string();
        let went = match answer {
            // One asked before the person signed out says nothing now.
            Ok(devices) if devices.listed.iter().any(|one| one.key == me) => {
                let heard = |machines: &mut Machines| {
                    _ = machines.hear_account(&me, &devices.account, &devices.listed, js_sys::Date::now() as u64);
                };
                let kept = if leaving { Ok(()) } else { self.change(heard) };
                kept.err().map(|why| Went { unconfirmed: false, why })
            }
            Ok(_) | Err(Refused::NotOnAccount) if was_on || leaving => {
                self.forget_all();
                was_on.then(|| Went::from(&Refused::NotOnAccount))
            }
            Ok(_) => None,
            Err(why) => Some(Went::from(why)),
        };
        self.0.now.borrow_mut().went = went;
    }

    /// Know nothing any more, this browser's own key neither.
    fn forget_all(&self) {
        if let Some(storage) = storage() {
            let _ = storage.remove_item(KEPT);
        }
        let mut now = self.0.now.borrow_mut();
        (now.key, now.machines, now.kept) = (None, Machines::default(), false);
        now.close();
    }

    /// Another tab may have signed in or out, or paired, since.
    pub(super) fn take_in_kept(&self) {
        if storage().is_none() {
            return;
        }
        let mut now = self.0.now.borrow_mut();
        match read().and_then(|kept| Some((kept.key.parse::<SecretKey>().ok()?, kept.machines))) {
            Some((key, machines)) => {
                if now.key.as_ref().is_some_and(|mine| mine.public() != key.public()) {
                    now.close();
                }
                (now.key, now.machines, now.kept) = (Some(key), machines, true);
            }
            None if now.kept => {
                (now.key, now.machines, now.kept) = (None, Machines::default(), false);
                now.close();
            }
            None => {}
        }
    }
}

fn session_storage() -> Option<web_sys::Storage> {
    web_sys::window()?.session_storage().ok()?
}

/// How the sign-in this page comes back from went, said once.
pub(super) fn went() -> Option<Went> {
    let storage = session_storage()?;
    let went = storage.get_item(WENT).ok()??;
    let _ = storage.remove_item(WENT);
    serde_json::from_str(&went).ok()
}
