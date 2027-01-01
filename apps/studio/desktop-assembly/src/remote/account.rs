//! This device signed in: the account's other devices are known, and let in,
//! by themselves (`account-devices` says how they're asked for).
//!
//! A sign-in's tokens are never written down. They're held for the moment it
//! takes to put this device's own key on the account, which asks for itself
//! from then on; what's kept is the account's name and address, with the
//! machines. The person's teams ([`teams`]) are asked for with the login
//! itself, held in memory for at most an hour after.

use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use account_devices::{Ask, Clock, Devices, Me, Refused, Sign, answered, asking};
use drive_access::SignIn;
use home_link::hello;
use home_machine::machines::Machines;
use iroh::EndpointId;
use tokio::{runtime::Runtime, task::JoinHandle};
use web_drive_access::{
    native::{self, Native, Safe, Turn},
    sign_in::{self, Login},
};

use super::{MACHINES, Remote, alone, write};

pub mod teams;

/// Where this device's person may sign in, and how that goes.
pub(super) struct Account {
    server: SignIn,
    held: Held,
    /// Whose turn it is to ask the server, one at a time: each request is
    /// said to be made later than the one before.
    turn: tokio::sync::Mutex<Clock>,
    talk: Mutex<Talk>,
}

#[derive(Default)]
struct Talk {
    asked: Option<Instant>,
    heard: Option<Instant>,
    /// When the machines were last written down.
    kept: Option<Instant>,
    every_minute: Option<JoinHandle<()>>,
    signing_in: bool,
    /// Logged in then, to an account that takes no devices until its
    /// person has confirmed the address: that login is held on to.
    unconfirmed: Option<Instant>,
    /// What the person's teams are asked for with.
    login: Option<teams::Login>,
    problem: Option<String>,
}

/// The account, as a screen shows it.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct Signed {
    pub signed_in: bool,
    /// Whose it is, for this device's own screen and nothing else.
    #[serde(skip)]
    pub address: Option<String>,
    /// The account server's name for whose it is, and their own.
    #[serde(skip)]
    pub me: Option<(String, Option<String>)>,
    /// The browser is open for it.
    pub signing_in: bool,
    /// The page to confirm the account's mail address on. Until that's done
    /// the account takes no devices, and signing in here goes no further.
    pub confirm_at: Option<String>,
    /// The server hasn't answered for so long that the account's devices
    /// aren't let in.
    pub lapsed: bool,
    pub problem: Option<String>,
}

/// How the person is shown the account server's page, and comes back.
#[derive(Clone, Copy)]
pub enum Page {
    /// In the system's browser, which comes back to this program: opens it.
    Browser(fn(&str) -> Result<(), String>),
    /// Over the app, as a phone's system does it: shows it, waits, and
    /// answers the address it ended at, which begins with `back`.
    Sheet {
        back: &'static str,
        show: fn(&str) -> Result<String, String>,
    },
}

/// How seldom the machines are written down when only the time has changed.
const KEPT_EVERY: Duration = Duration::from_secs(60 * 60);

/// How long the server takes a login for one of now.
const LOGIN_LASTS: Duration = Duration::from_secs(10 * 60);

impl Remote {
    /// This device's person may sign in at `server`. If they had, its other
    /// devices are asked for from now on.
    ///
    /// # Errors
    ///
    /// `server` isn't one to send a sign-in to, in words.
    pub fn on_account(&self, server: SignIn) -> Result<(), String> {
        if !is_safe(&server.issuer) {
            return Err("an account server is an https address".into());
        }
        let held = Held::default();
        native::start(Native {
            safe: Box::new(held.clone()),
            spawn: |work| pollster::block_on(work),
            copies: None,
        });
        let account = Account {
            server,
            held,
            turn: tokio::sync::Mutex::default(),
            talk: Mutex::default(),
        };
        if self.0.account.set(account).is_ok() {
            self.ask_if_signed_in();
        }
        Ok(())
    }

    /// The account's devices are asked for from now on, if there's one; also
    /// when another program on this computer was signed in.
    pub(super) fn ask_if_signed_in(&self) {
        let has_one = {
            let now = self.now();
            now.machines.account.is_some() || now.machines.leaving
        };
        if has_one
            && self.0.account.get().is_some()
            && let Err(why) = self.ask_every_minute()
        {
            tracing::warn!(%why, "the account's devices aren't asked for");
        }
    }

    /// None where nobody can sign in.
    pub(super) fn signed(&self) -> Option<Signed> {
        let at = self.0.account.get()?;
        let talk = at.talk();
        let (signing_in, problem) = (talk.signing_in, talk.problem.clone());
        let confirm_at = talk
            .unconfirmed
            .map(|_| format!("{}/account/profile", at.server.issuer.trim_end_matches('/')));
        drop(talk);
        let now = self.now();
        let account = now.machines.account.as_ref();
        Some(Signed {
            signed_in: account.is_some(),
            address: account.and_then(|account| account.address.clone()),
            me: account.map(|account| (account.id.clone(), account.name.clone())),
            signing_in,
            confirm_at,
            lapsed: account.is_some_and(|account| account.lapsed),
            problem,
        })
    }

    /// Sign in on the account server's `page`, and put this device on the account; `offers` is whether the account's
    /// others may open its projects. Takes until the person has logged in
    /// there, or five minutes. When only the address had to be confirmed
    /// ([`Signed::confirm_at`]), the login of before still does.
    ///
    /// # Errors
    ///
    /// Why this device isn't on the account, in words.
    pub fn sign_in(&self, page: Page, offers: bool) -> Result<(), String> {
        let account = self.account()?;
        let runtime = self.runtime()?;
        let waited = {
            let mut talk = account.talk();
            talk.problem = None;
            talk.signing_in = talk.unconfirmed.is_none();
            talk.unconfirmed.is_some()
        };
        let done = runtime.block_on(async {
            if waited {
                let done = self.introduce().await;
                if done != Err(Refused::LogInAgain) {
                    return done;
                }
                let mut talk = account.talk();
                (talk.signing_in, talk.unconfirmed) = (true, None);
            }
            let shown = show(account, page, Login::Afresh).await;
            shown.map_err(|why| Refused::NotAsked { why })?;
            self.introduce().await
        });
        let waits = account.talk().unconfirmed.is_some();
        match &done {
            // The tokens have done what they were for.
            Ok(()) => _ = account.held.clear(),
            Err(_) if waits => {}
            Err(Refused::Unconfirmed) => self.hold_login(account, &runtime),
            Err(_) => sign_in::sign_out(),
        }
        let done = done.map_err(|why| match why {
            Refused::Unconfirmed if waits => "your mail address isn't confirmed yet".into(),
            why => why.to_string(),
        });
        {
            let mut talk = account.talk();
            (talk.signing_in, talk.problem) = (false, done.clone().err());
            if done.is_ok() {
                talk.unconfirmed = None;
            }
        }
        done?;
        self.ask_every_minute()?;
        self.turn_on(offers)
    }

    /// Keep the login made just now for when the address is confirmed, and
    /// no longer than the server takes it.
    fn hold_login(&self, account: &Account, runtime: &Runtime) {
        let since = Instant::now();
        account.talk().unconfirmed = Some(since);
        let remote = self.clone();
        runtime.spawn(async move {
            tokio::time::sleep(LOGIN_LASTS).await;
            let still = move |account: &Account| account.talk().unconfirmed == Some(since);
            // Telling the server waits, for which a task may not.
            _ = tokio::task::spawn_blocking(move || match remote.0.account.get() {
                Some(account) if still(account) => account.let_login_go(),
                _ => {}
            })
            .await;
        });
    }

    async fn introduce(&self) -> Result<(), Refused> {
        let token = sign_in::fresh(0.0).await.ok_or(Refused::LogInAgain)?.token;
        let (address, name) = (sign_in::email().await, sign_in::name().await);
        self.apply(|machines| machines.leaving = false);
        self.ask(Some(token.clone()), |me, sign, at| me.introduce(sign, at))
            .await
            .map_err(Refused::at_introduction)?;
        self.hold_for_teams(token);
        self.apply(|machines| {
            if let Some(account) = &mut machines.account {
                account.address = address;
                account.name = name;
            }
        });
        Ok(())
    }

    /// Off the account: its devices aren't known here any more, at once. The
    /// server is told, and told again until it has heard.
    ///
    /// # Errors
    ///
    /// Why the server can't be told, in words.
    pub fn sign_out(&self) -> Result<(), String> {
        let account = self.account()?;
        let others = self.accounts_homes();
        account.talk().login = None;
        self.apply(|machines| {
            machines.leaving = machines.account.is_some();
            machines.leave_account();
        });
        account.let_login_go();
        let remote = self.clone();
        self.runtime()?.spawn(async move {
            remote.ask_again().await;
            remote.tell(others).await;
        });
        self.ask_every_minute()
    }

    /// Take the device whose key is `key` off the account: no other lets it
    /// in once it has heard, and each is told to ask now.
    ///
    /// # Errors
    ///
    /// It's still on it, and why, in words.
    pub fn remove(&self, key: &str) -> Result<(), String> {
        let runtime = self.runtime()?;
        runtime
            .block_on(self.ask(None, |me, sign, at| me.remove(key, sign, at)))
            .map_err(|why| format!("it's still on your account: {why}"))?;
        let remote = self.clone();
        let mut others = self.accounts_homes();
        others.push(key.into());
        runtime.spawn(async move { remote.tell(others).await });
        Ok(())
    }

    /// The person here has been told of the devices that came.
    pub fn seen(&self) {
        self.apply(Machines::seen);
    }

    /// Before the caller whose key is `who` is answered: what the account
    /// says of it now, if that isn't known well enough.
    pub(super) async fn look_first(&self, who: &str) {
        let remote = self.clone();
        let who = who.to_owned();
        let looking = tokio::spawn(async move {
            let Some(account) = remote.0.account.get() else { return };
            // Whoever comes while it's being asked waits for that answer.
            let turn = account.turn.lock().await;
            let known = {
                let now = remote.now();
                if now.machines.account.is_none() {
                    return;
                }
                now.machines.known.iter().any(|machine| machine.key == who)
            };
            let (asked, heard) = {
                let talk = account.talk();
                (talk.asked.map(|at| at.elapsed()), talk.heard.map(|at| at.elapsed()))
            };
            if asking::first(known, asked, heard) {
                _ = remote.ask_in(account, turn, None, |me, sign, at| me.list(sign, at)).await;
            }
        });
        // An answer that takes longer is still heard, and ends the line then.
        _ = tokio::time::timeout(asking::WAITS, looking).await;
    }

    /// One of the account's devices says it has changed.
    pub(super) async fn look_again(&self) {
        let lately = self.0.account.get().and_then(|account| account.talk().asked);
        if let Some(rest) = lately.and_then(|at| Duration::from_secs(1).checked_sub(at.elapsed())) {
            tokio::time::sleep(rest).await;
        }
        self.ask_again().await;
    }

    fn account(&self) -> Result<&Account, String> {
        self.0.account.get().ok_or_else(|| "this app has no account to sign in with".into())
    }

    /// The account's machines whose projects can be opened from here.
    fn accounts_homes(&self) -> Vec<String> {
        let now = self.now();
        let homes = now.machines.homes().filter(|home| home.by_account.is_some());
        homes.map(|home| home.key.clone()).collect()
    }

    /// Tell `others` that the account's devices have changed.
    async fn tell(&self, others: Vec<String>) {
        let remote = self.clone();
        // Opening the line waits, for which a task may not.
        let device = tokio::task::spawn_blocking(move || remote.device()).await;
        let Ok(Ok((_, endpoint))) = device else { return };
        for other in others {
            let Some(there) = other.parse().ok().and_then(|key: EndpointId| self.address(key).ok()) else {
                continue;
            };
            let endpoint = endpoint.clone();
            tokio::spawn(async move { hello::call(&endpoint, there, true).await });
        }
    }

    fn ask_every_minute(&self) -> Result<(), String> {
        let (account, runtime) = (self.account()?, self.runtime()?);
        let mut talk = account.talk();
        if talk.every_minute.as_ref().is_none_or(JoinHandle::is_finished) {
            let remote = self.clone();
            talk.every_minute = Some(runtime.spawn(async move {
                let mut every = tokio::time::interval(asking::EVERY);
                every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                loop {
                    every.tick().await;
                    remote.ask_again().await;
                }
            }));
        }
        Ok(())
    }

    /// What's due now: the account's devices, or leaving it.
    async fn ask_again(&self) {
        let (signed_in, leaving) = {
            let now = self.now();
            (now.machines.account.is_some(), now.machines.leaving)
        };
        let mut late = self.now().machines.clone();
        if late.keep_time(now_ms().unsigned_abs()) {
            self.apply(|machines| _ = machines.keep_time(now_ms().unsigned_abs()));
        }
        if leaving {
            _ = self.ask(None, |me, sign, at| me.remove(&me.key, sign, at)).await;
        } else if signed_in {
            _ = self.ask(None, |me, sign, at| me.list(sign, at)).await;
        }
    }

    async fn ask(&self, token: Option<String>, what: impl FnOnce(&Me, Sign<'_>, i64) -> Ask) -> Result<(), Refused> {
        let account = self.account().map_err(|why| Refused::Other { why })?;
        let turn = account.turn.lock().await;
        self.ask_in(account, turn, token, what).await
    }

    /// Ask the server, in this one's `turn`, and take in what it answers.
    async fn ask_in(
        &self,
        account: &Account,
        mut turn: tokio::sync::MutexGuard<'_, Clock>,
        token: Option<String>,
        what: impl FnOnce(&Me, Sign<'_>, i64) -> Ask,
    ) -> Result<(), Refused> {
        let key = self.key().map_err(|why| Refused::Other { why })?;
        let me = Me {
            server: account.server.issuer.clone(),
            key: key.public().to_string(),
            name: self.0.name.clone(),
            kind: std::env::consts::OS.into(),
            relay: self.0.relay.clone(),
        };
        let ask = what(&me, &|text| key.sign(text).to_bytes(), turn.next(now_ms()));
        account.talk().asked = Some(Instant::now());
        let answer = answered(sign_in::ask_server(&account.server.issuer, ask.path, token, &ask.body).await);
        self.hear(account, &me.key, &answer);
        answer.map(drop)
    }

    /// The server's answer to this device, whose key is `me`.
    fn hear(&self, account: &Account, me: &str, answer: &Result<Devices, Refused>) {
        let leaving = self.now().machines.leaving;
        let mut problem = None;
        match answer {
            Ok(devices) if devices.listed.iter().any(|one| one.key == me) => {
                account.talk().heard = Some(Instant::now());
                // One asked before the person signed out says nothing now.
                if !leaving {
                    let now = now_ms().unsigned_abs();
                    self.apply(|machines| _ = machines.hear_account(me, &devices.account, &devices.listed, now));
                }
            }
            Ok(_) | Err(Refused::NotOnAccount) => {
                let was_on = self.now().machines.account.is_some();
                self.apply(|machines| {
                    machines.leave_account();
                    machines.leaving = false;
                });
                problem = was_on.then(|| Refused::NotOnAccount.to_string());
            }
            Err(why) => {
                tracing::info!(%why, "the account's devices aren't known now");
                problem = Some(why.to_string());
            }
        }
        account.talk().problem = problem;
    }

    /// Change what's known, whether or not it can be written down: who isn't
    /// let in any more is sent away in any case.
    fn apply(&self, change: impl FnOnce(&mut Machines)) {
        let mut now = self.now();
        let _alone = alone(&self.0.folder);
        self.read_anew(&mut now);
        let before = now.machines.clone();
        change(&mut now.machines);
        if !now.unreadable
            && let Some(account) = self.0.account.get()
        {
            let mut talk = account.talk();
            let lately = talk.kept.is_some_and(|at| at.elapsed() < KEPT_EVERY);
            if !(lately && same_but_for_time(&before, &now.machines)) {
                match write(&self.0.folder.join(MACHINES), &now.machines) {
                    Ok(file) => {
                        now.file = file;
                        talk.kept = Some(Instant::now());
                    }
                    Err(why) => now.problem = Some(format!("your devices couldn't be kept: {why}")),
                }
            }
        }
        now.send_away();
    }
}

impl Account {
    fn talk(&self) -> MutexGuard<'_, Talk> {
        self.talk.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The login that waited for its address isn't waited for any more.
    fn let_login_go(&self) {
        let waited = {
            let mut talk = self.talk();
            talk.problem = None;
            talk.unconfirmed.take().is_some()
        };
        if waited {
            sign_in::sign_out();
        }
    }
}

fn same_but_for_time(before: &Machines, now: &Machines) -> bool {
    let mut before = before.clone();
    if let (Some(before), Some(now)) = (&mut before.account, &now.account) {
        before.heard = now.heard;
    }
    before == *now
}

/// Show the person `page` until they've logged in there, as `login` says.
async fn show(account: &Account, page: Page, login: Login) -> Result<(), String> {
    match page {
        Page::Browser(open) => sign_in::by_browser_with(&account.server, login, open).await,
        Page::Sheet { back, show } => {
            let show = |page: String| async move { show(&page) };
            sign_in::by_sheet_with(&account.server, back, login, show).await
        }
    }
}

/// Whether a sign-in may be sent there: nobody on the way can read it.
fn is_safe(server: &str) -> bool {
    let here = |rest: &str| {
        let host = rest.split(['/', ':']).next().unwrap_or_default();
        matches!(host, "127.0.0.1" | "localhost")
    };
    server.starts_with("https://") || server.strip_prefix("http://").is_some_and(here)
}

/// Now, ms since 1970.
fn now_ms() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
}

/// Holds a sign-in while it's in use, and never on the disk.
#[derive(Clone, Default)]
struct Held(Arc<Mutex<Option<String>>>);

impl Held {
    fn held(&self) -> MutexGuard<'_, Option<String>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Safe for Held {
    fn get(&self) -> Option<String> {
        self.held().clone()
    }

    fn put(&self, text: &str) -> bool {
        *self.held() = Some(text.into());
        true
    }

    fn clear(&self) -> bool {
        *self.held() = None;
        true
    }

    fn turn(&self) -> Option<Turn> {
        Some(Turn::alone())
    }
}

#[cfg(test)]
mod tests;
