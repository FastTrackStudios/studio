//! What a page keeps on its own device beside Drive: things by key, each
//! page's own while it's open.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

/// Where things are kept, by key. A device that can't keep something doesn't:
/// it is then not there the next time.
#[allow(async_fn_in_trait, reason = "used generically, on one thread")]
pub trait Device {
    async fn get(&self, key: &str) -> Option<Vec<u8>>;
    /// Whether it is kept.
    async fn put(&self, key: &str, bytes: Vec<u8>) -> bool;
    async fn remove(&self, key: &str);
    /// Everything kept goes.
    async fn clear(&self);
    /// Returns when Drive has been waited for long enough, given that what it
    /// was asked is kept here.
    async fn patience(&self);
    /// Which sign-in is here, also while it can't be renewed; none once
    /// whoever it was has signed out.
    fn signed_in(&self) -> Option<String>;
    /// `key` this page's own, until the claim is dropped or the page closed;
    /// none while another page has it.
    async fn claim(&self, key: &str) -> Option<Claim>;
}

/// A key only one page has at a time ([`Device::claim`]).
pub struct Claim(Option<Box<dyn FnOnce()>>);

impl Claim {
    pub fn new(let_go: impl FnOnce() + 'static) -> Claim {
        Claim(Some(Box::new(let_go)))
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        if let Some(let_go) = self.0.take() {
            let_go();
        }
    }
}
