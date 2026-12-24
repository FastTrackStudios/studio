//! A device that keeps things while the page is open, for tests.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use crate::Device;

/// A store in memory; clones share it.
#[derive(Debug, Clone, Default)]
pub struct Memory {
    pub things: Rc<RefCell<BTreeMap<String, Vec<u8>>>>,
    /// It waits for nothing.
    pub impatient: Rc<Cell<bool>>,
    /// Whoever was signed in signed out.
    pub left: Rc<Cell<bool>>,
}

impl Device for Memory {
    async fn get(&self, key: &str) -> Option<Vec<u8>> {
        self.things.borrow().get(key).cloned()
    }

    async fn put(&self, key: &str, bytes: Vec<u8>) {
        self.things.borrow_mut().insert(key.to_owned(), bytes);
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

    fn left(&self) -> bool {
        self.left.get()
    }
}
