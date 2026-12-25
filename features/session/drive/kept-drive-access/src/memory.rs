//! A device that keeps things while the page is open, for tests.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use crate::{Claim, Device};

/// A store in memory; clones share it.
#[derive(Debug, Clone, Default)]
pub struct Memory {
    pub things: Rc<RefCell<BTreeMap<String, Vec<u8>>>>,
    /// It waits for nothing.
    pub impatient: Rc<Cell<bool>>,
    /// Whoever was signed in signed out.
    pub left: Rc<Cell<bool>>,
    /// Whose sign-in is here.
    pub sign_in: Rc<RefCell<String>>,
    /// It has no room: nothing more is kept.
    pub full: Rc<Cell<bool>>,
    claimed: Rc<RefCell<BTreeSet<String>>>,
}

impl Memory {
    /// Every page open on it is killed: what each had claimed is free again.
    pub fn close_pages(&self) {
        self.claimed.borrow_mut().clear();
    }
}

impl Device for Memory {
    async fn get(&self, key: &str) -> Option<Vec<u8>> {
        self.things.borrow().get(key).cloned()
    }

    async fn put(&self, key: &str, bytes: Vec<u8>) -> bool {
        let room = !self.full.get();
        if room {
            self.things.borrow_mut().insert(key.to_owned(), bytes);
        }
        room
    }

    async fn remove(&self, key: &str) {
        self.things.borrow_mut().remove(key);
    }

    async fn clear(&self) {
        self.things.borrow_mut().clear();
    }

    async fn patience(&self) {
        if !self.impatient.get() {
            std::future::pending::<()>().await;
        }
    }

    fn signed_in(&self) -> Option<String> {
        (!self.left.get()).then(|| self.sign_in.borrow().clone())
    }

    async fn claim(&self, key: &str) -> Option<Claim> {
        let (claimed, key) = (self.claimed.clone(), key.to_owned());
        let free = claimed.borrow_mut().insert(key.clone());
        free.then(|| {
            Claim::new(move || {
                claimed.borrow_mut().remove(&key);
            })
        })
    }
}
