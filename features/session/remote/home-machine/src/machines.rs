//! The machines this one knows. Kept by whoever has a disk; a key is as a
//! person's network writes it, in hexadecimal.
//!
//! Two things fill the list: a code, typed once ([`Machines::let_in`],
//! [`Machines::offered_by`]), and the account a person is signed in with
//! ([`Machines::hear_account`]). Whichever it was, [`Machines::may`] is the
//! one question there is about whoever calls.

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// What a machine may do here. Each on its own, for later: someone may be let
/// in to record who may not edit, and a link's holder only listens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Rights {
    pub listen: bool,
    pub edit: bool,
    pub record: bool,
}

impl Rights {
    /// One's own machine: everything there is so far.
    pub const OWN: Rights = Rights {
        listen: true,
        edit: true,
        record: false,
    };
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Machine {
    pub key: String,
    pub name: String,
    /// It said its name itself, when it last called: the account has the one
    /// from when it signed in.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub named_itself: bool,
    /// What it may do here.
    #[serde(default)]
    pub may: Rights,
    /// Whether its projects can be opened from here.
    #[serde(default)]
    pub offers: bool,
    /// What the account says of it; none: only a code made it known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_account: Option<ByAccount>,
}

/// A machine that's signed in with the same account as this one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ByAccount {
    /// `linux`, `macos`, `ios`, `web`…
    pub kind: String,
    /// When it came on the account, ms since 1970.
    pub since: u64,
    /// It came while this machine was on the account, and nobody here has
    /// been told of it yet.
    #[serde(default)]
    pub unseen: bool,
    /// What a code had given it: what's left when this machine signs out.
    #[serde(default)]
    pub paired: Option<Paired>,
}

/// What a code gave a machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Paired {
    pub may: Rights,
    pub offers: bool,
}

/// The account this machine is signed in with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// The account server's name for it.
    pub id: String,
    /// When the server last answered, ms since 1970.
    pub heard: u64,
    /// Not for [`GOOD_FOR`] now: its machines aren't let in any more.
    #[serde(default)]
    pub lapsed: bool,
    /// The address it's shown by. Kept on this machine only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    /// The person's own name: whoever is in a song with them sees it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// How long the account's machines are let in after the server's last answer.
pub const GOOD_FOR: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// One of the account's machines, as the server lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub key: String,
    pub name: String,
    pub kind: String,
    pub since: u64,
}

impl Listed {
    /// What it's shown as. A phone from before it knew its own name said the
    /// one iOS has for every computer.
    fn called(&self) -> &str {
        if self.kind == "ios" && self.name == "localhost" {
            "iPhone or iPad"
        } else {
            &self.name
        }
    }

    /// Whether it can be a home: a computer, not a phone or a page.
    #[must_use]
    pub fn can_be_home(&self) -> bool {
        matches!(self.kind.as_str(), "linux" | "macos" | "windows")
    }
}

/// Every machine this one knows, and whether any may come in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Machines {
    /// Whether this machine's projects can be opened from the others: off
    /// until a person turns it on, and nothing listens before that.
    pub on: bool,
    /// Whether it's silent in this room while someone listens elsewhere.
    pub quiet_here: bool,
    /// None: signed out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<Account>,
    /// Signed out here, and the account's server hasn't been told yet.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub leaving: bool,
    pub known: Vec<Machine>,
}

impl Default for Machines {
    fn default() -> Machines {
        Machines {
            on: false,
            quiet_here: true,
            account: None,
            leaving: false,
            known: Vec::new(),
        }
    }
}

impl Machines {
    /// What the machine whose key is `key` may do here now.
    #[must_use]
    pub fn may(&self, key: &str) -> Rights {
        if !self.on {
            return Rights::default();
        }
        let Some(machine) = self.known.iter().find(|machine| machine.key == key) else {
            return Rights::default();
        };
        match &machine.by_account {
            Some(by_account) if self.account.as_ref().is_none_or(|account| account.lapsed) => by_account.paired.unwrap_or_default().may,
            _ => machine.may,
        }
    }

    /// The account's server has listed its machines, `me` among them: they
    /// are let in here, and theirs can be opened from here. One it had listed
    /// and doesn't any more is forgotten, a code it was paired by included:
    /// it was removed, and may be the one that was lost. Those that came
    /// since the last answer.
    pub fn hear_account(&mut self, me: &str, account: &str, listed: &[Listed], now: u64) -> Vec<Machine> {
        if self.account.as_ref().is_some_and(|before| before.id != account) {
            self.leave_account();
        }
        let first = self.account.is_none();
        self.known
            .retain(|machine| machine.by_account.is_none() || listed.iter().any(|one| one.key == machine.key));
        let mut came = Vec::new();
        for one in listed.iter().filter(|one| one.key != me) {
            let itself = self.known.iter().find(|machine| machine.key == one.key && machine.named_itself);
            let name = itself.map_or_else(|| one.called().to_owned(), |machine| machine.name.clone());
            let machine = self.known(&one.key, &name);
            let (unseen, paired, new) = match &machine.by_account {
                Some(before) => (before.unseen, before.paired, false),
                None => {
                    let paired = Paired {
                        may: machine.may,
                        offers: machine.offers,
                    };
                    (!first, Some(paired).filter(|paired| *paired != Paired::default()), true)
                }
            };
            machine.may = Rights::OWN;
            machine.offers = one.can_be_home() || paired.is_some_and(|paired| paired.offers);
            machine.by_account = Some(ByAccount {
                kind: shown(&one.kind),
                since: one.since,
                unseen,
                paired,
            });
            if new && !first {
                came.push(machine.clone());
            }
        }
        let before = self.account.take();
        self.account = Some(Account {
            id: account.into(),
            heard: before.as_ref().map_or(now, |before| before.heard.max(now)),
            lapsed: false,
            name: before.as_ref().and_then(|before| before.name.clone()),
            address: before.and_then(|before| before.address),
        });
        came
    }

    /// Signed out, or taken off the account: none of its machines is known
    /// any more but by a code of its own. With nobody left who may come in,
    /// this machine isn't open to others either.
    pub fn leave_account(&mut self) {
        let was_on_it = self.account.take().is_some();
        self.known.retain_mut(|machine| match machine.by_account.take() {
            None => true,
            Some(ByAccount { paired: None, .. }) => false,
            Some(ByAccount { paired: Some(paired), .. }) => {
                (machine.may, machine.offers) = (paired.may, paired.offers);
                true
            }
        });
        if was_on_it {
            self.on &= self.known.iter().any(|machine| machine.may != Rights::default());
        }
    }

    /// It's `now` (ms since 1970). Whether that has changed who is let in: the
    /// account's machines are for [`GOOD_FOR`] after the server's last answer.
    /// A clock set back to before that answer counts as too late, and once it
    /// is too late only the server's next answer changes that, not a clock.
    pub fn keep_time(&mut self, now: u64) -> bool {
        const CLOCKS: u64 = 60 * 60 * 1000;
        let Some(account) = &mut self.account else { return false };
        let good = u64::try_from(GOOD_FOR.as_millis()).unwrap_or(u64::MAX);
        let lapsed = account.lapsed || now > account.heard.saturating_add(good) || now.saturating_add(CLOCKS) < account.heard;
        std::mem::replace(&mut account.lapsed, lapsed) != lapsed
    }

    /// These were read from the disk, and `before` is what was known until
    /// then: an answer of the server that wasn't written down still counts.
    pub fn heard_already(&mut self, before: &Machines) {
        if let (Some(account), Some(before)) = (&mut self.account, &before.account)
            && account.id == before.id
            && account.heard < before.heard
        {
            (account.heard, account.lapsed) = (before.heard, before.lapsed);
        }
    }

    /// The person here has been told of the machines that came.
    pub fn seen(&mut self) {
        self.known
            .iter_mut()
            .filter_map(|machine| machine.by_account.as_mut())
            .for_each(|by_account| by_account.unseen = false);
    }

    /// Those whose projects can be opened from here.
    pub fn homes(&self) -> impl Iterator<Item = &Machine> {
        self.known.iter().filter(|machine| machine.offers)
    }

    /// Those that may come here.
    pub fn guests(&self) -> impl Iterator<Item = &Machine> {
        self.known.iter().filter(|machine| machine.may != Rights::default())
    }

    /// It's called `name` and may do `may` here, from now on.
    pub fn let_in(&mut self, key: &str, name: &str, may: Rights) {
        let machine = self.known(key, name);
        machine.may = may;
        if let Some(by_account) = &mut machine.by_account {
            by_account.paired.get_or_insert_default().may = may;
        }
    }

    /// Its projects can be opened from here, from now on.
    pub fn offered_by(&mut self, key: &str, name: &str) {
        let machine = self.known(key, name);
        machine.offers = true;
        if let Some(by_account) = &mut machine.by_account {
            by_account.paired.get_or_insert_default().offers = true;
        }
    }

    /// The machine whose key is `key` calls, and says it's called `name`.
    /// Whether that's news.
    pub fn calls_itself(&mut self, key: &str, name: &str) -> bool {
        let machine = self.known.iter_mut().find(|machine| machine.key == key);
        let Some(machine) = machine.filter(|_| !name.trim().is_empty()) else {
            return false;
        };
        let name = shown(name);
        let is_news = !(machine.named_itself && machine.name == name);
        (machine.name, machine.named_itself) = (name, true);
        is_news
    }

    /// Know nothing of it any more. Whether it was known.
    pub fn forget(&mut self, key: &str) -> bool {
        let before = self.known.len();
        self.known.retain(|machine| machine.key != key);
        self.known.len() != before
    }

    fn known(&mut self, key: &str, name: &str) -> &mut Machine {
        let at = self.known.iter().position(|machine| machine.key == key).unwrap_or_else(|| {
            self.known.push(Machine {
                key: key.into(),
                name: String::new(),
                named_itself: false,
                may: Rights::default(),
                offers: false,
                by_account: None,
            });
            self.known.len() - 1
        });
        let machine = &mut self.known[at];
        machine.name = shown(name);
        machine
    }
}

/// A name another machine gave, as it can be shown.
#[must_use]
pub fn shown(name: &str) -> String {
    let name: String = name.chars().filter(|letter| !letter.is_control()).take(40).collect();
    let name = name.trim();
    if name.is_empty() { "A computer".into() } else { name.into() }
}
