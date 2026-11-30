//! The fake keeps the contract's promises.

use sync::Update;
use sync_fake::FakeDocument;

/// Fake copies, each edit's value its number.
#[derive(Default)]
struct Fake;

impl sync_conformance::Rig for Fake {
    type Copy = FakeDocument;
    type State = std::collections::BTreeMap<(u64, u64), u64>;

    fn copy(&mut self, peer: u64) -> FakeDocument {
        FakeDocument::new(peer)
    }

    fn edit(&mut self, copy: &FakeDocument, n: u64) -> Update {
        copy.edit(n)
    }

    fn state(&self, copy: &FakeDocument) -> Self::State {
        copy.state()
    }
}

sync_conformance::suite!(Fake::default);
