//! The machines this one knows. Kept by whoever has a disk; a key is as a
//! person's network writes it, in hexadecimal.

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
    /// What it may do here.
    #[serde(default)]
    pub may: Rights,
    /// Whether its projects can be opened from here.
    #[serde(default)]
    pub offers: bool,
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
    pub known: Vec<Machine>,
}

impl Default for Machines {
    fn default() -> Machines {
        Machines {
            on: false,
            quiet_here: true,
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
        self.known
            .iter()
            .find(|machine| machine.key == key)
            .map_or_else(Rights::default, |machine| machine.may)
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
        self.known(key, name).may = may;
    }

    /// Its projects can be opened from here, from now on.
    pub fn offered_by(&mut self, key: &str, name: &str) {
        self.known(key, name).offers = true;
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
                may: Rights::default(),
                offers: false,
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
