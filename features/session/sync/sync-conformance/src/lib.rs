//! The sync contract's promises, as tests any [`SharedDocument`] can run.
//!
//! A document is checked through a [`Rig`]: a way to make an empty copy, to
//! make an edit on one (whatever an edit is for that document), and to read
//! what a copy holds so two can be compared. That's where an implementation
//! hides what it is: the fake numbers its edits, a project document adds a
//! marker. No promise knows which it was given. Nothing sleeps, and nothing
//! touches a network: messages are handed from copy to copy, and lost on
//! purpose.
//!
//! An implementation runs them all with one line in a test file:
//!
//! ```ignore
//! sync_conformance::suite!(MyRig::default);
//! ```

use sync::{SharedDocument, SyncError, Update, Version};

/// One kind of shared document under test.
pub trait Rig {
    type Copy: SharedDocument;
    /// What a copy holds, to compare two.
    type State: PartialEq + std::fmt::Debug;

    /// A new, empty copy. `peer` is different for every copy.
    fn copy(&mut self, peer: u64) -> Self::Copy;

    /// Make an edit on `copy`, different for every `n`, and give the update
    /// to send to the others.
    fn edit(&mut self, copy: &Self::Copy, n: u64) -> Update;

    /// What `copy` holds now.
    fn state(&self, copy: &Self::Copy) -> Self::State;
}

/// Copies that have taken in the same updates hold the same thing, whatever
/// order the updates came in, late, or twice.
pub fn copies_that_took_in_the_same_updates_agree<R: Rig>(mut rig: R) {
    let (laptop, phone, tablet) = (rig.copy(1), rig.copy(2), rig.copy(3));
    let first = rig.edit(&laptop, 1);
    phone.receive(vec![first.clone()]).expect("an update");
    // Apart: each edits its own copy, and nothing is sent.
    let from_laptop = rig.edit(&laptop, 2);
    let from_phone = rig.edit(&phone, 3);
    assert_ne!(rig.state(&laptop), rig.state(&phone), "apart, they differ");
    // Together again: in either order, one of them twice, and the tablet
    // gets everything backwards, one update at a time.
    laptop.receive(vec![from_phone.clone()]).expect("an update");
    phone
        .receive(vec![from_laptop.clone(), from_laptop.clone()])
        .expect("an update, twice");
    for update in [&from_phone, &from_laptop, &first] {
        tablet.receive(vec![update.clone()]).expect("an update");
    }
    assert_eq!(rig.state(&laptop), rig.state(&phone));
    assert_eq!(rig.state(&tablet), rig.state(&laptop), "the tablet, out of order");
}

/// `updates_since` sends another copy exactly what it lacks, then has
/// nothing more to send, either way.
pub fn updates_since_sends_what_is_missing_then_nothing<R: Rig>(mut rig: R) {
    let (cody, carter) = (rig.copy(1), rig.copy(2));
    carter.receive(vec![rig.edit(&cody, 1)]).expect("an update");
    rig.edit(&cody, 2);
    rig.edit(&cody, 3);
    let missing = cody
        .updates_since(carter.version())
        .expect("a version")
        .expect("carter lacks two edits");
    carter.receive(vec![missing]).expect("an update");
    assert_eq!(rig.state(&carter), rig.state(&cody));
    assert_eq!(cody.updates_since(carter.version()), Ok(None), "nothing more to send");
    assert_eq!(carter.updates_since(cody.version()), Ok(None), "nor the other way");
}

/// A newcomer's version is [`Version::NOTHING`], and the answer to it brings
/// them up to date.
pub fn a_newcomer_gets_everything_from_nothing<R: Rig>(mut rig: R) {
    let cody = rig.copy(1);
    for n in 1..=3 {
        rig.edit(&cody, n);
    }
    let newcomer = rig.copy(2);
    let everything = cody
        .updates_since(Version::NOTHING)
        .expect("nothing is a version")
        .expect("cody has edits");
    newcomer.receive(vec![everything]).expect("an update");
    assert_eq!(rig.state(&newcomer), rig.state(&cody));
    let empty = rig.copy(3);
    assert_eq!(empty.updates_since(Version::NOTHING), Ok(None), "an empty copy has nothing to give");
}

/// Bytes that aren't an update are refused and change nothing; the updates
/// beside them in the batch are still taken in.
pub fn bytes_that_are_not_updates_are_refused_and_change_nothing<R: Rig>(mut rig: R) {
    let (cody, carter) = (rig.copy(1), rig.copy(2));
    let good = rig.edit(&cody, 1);
    let before = rig.state(&carter);
    assert_eq!(
        carter.receive(vec![Update(vec![0xff, 0xfe, 0xfd])]),
        Err(SyncError::NotAnUpdate { index: 0 })
    );
    assert_eq!(rig.state(&carter), before, "nothing changed");
    assert_eq!(
        carter.receive(vec![good, Update(vec![7; 3])]),
        Err(SyncError::NotAnUpdate { index: 1 })
    );
    assert_eq!(rig.state(&carter), rig.state(&cody), "the good update was taken in");
}

/// Bytes that aren't a version are refused, not read as "nothing".
pub fn bytes_that_are_not_a_version_are_refused<R: Rig>(mut rig: R) {
    let cody = rig.copy(1);
    rig.edit(&cody, 1);
    assert_eq!(cody.updates_since(Version(vec![0xff, 0xfe, 0xfd])), Err(SyncError::NotAVersion));
}

/// The testing page's shared-state test: many copies, random edits, a fifth
/// of the messages lost; then rounds of repair (each copy asks the next one
/// round the ring for what it lacks) until a round brings nothing new.
/// Every copy ends identical, and holds every edit.
pub fn many_copies_converge_over_a_lossy_network<R: Rig>(mut rig: R) {
    const COPIES: usize = 40;
    const EDITS: u64 = 240;
    let mut random = Random(0x5EED);
    let copies: Vec<R::Copy> = (0..COPIES).map(|n| rig.copy(n as u64 + 1)).collect();
    let (mut sent, mut lost) = (0, 0);
    for n in 1..=EDITS {
        let who = random.below(COPIES);
        let update = rig.edit(&copies[who], n);
        // Gossip to four copies at random; one message in five never arrives.
        for _ in 0..4 {
            sent += 1;
            if random.below(5) == 0 {
                lost += 1;
                continue;
            }
            copies[random.below(COPIES)].receive(vec![update.clone()]).expect("an update");
        }
    }
    let mut rounds = 0;
    loop {
        rounds += 1;
        let versions: Vec<Version> = copies.iter().map(SharedDocument::version).collect();
        for n in 0..COPIES {
            let next = (n + 1) % COPIES;
            if let Some(missing) = copies[next].updates_since(versions[n].clone()).expect("a version") {
                copies[n].receive(vec![missing]).expect("an update");
            }
        }
        if copies.iter().map(SharedDocument::version).eq(versions) {
            break;
        }
        assert!(rounds < 2 * COPIES, "repair finishes");
    }
    let first = rig.state(&copies[0]);
    for (n, copy) in copies.iter().enumerate() {
        assert_eq!(rig.state(copy), first, "copy {n}");
    }
    assert!(lost > sent / 10, "messages really were lost: {lost} of {sent}");
    // Every edit is there: one more copy, given everything, holds what each does.
    let all = rig.copy(COPIES as u64 + 1);
    for copy in &copies {
        if let Some(theirs) = copy.updates_since(all.version()).expect("a version") {
            all.receive(vec![theirs]).expect("an update");
        }
    }
    assert_eq!(rig.state(&all), first, "nothing anyone made was lost");
}

/// A small deterministic random number generator, so the test repeats.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`. Give it a way to make a rig: `Fn() -> impl Rig`. One call
/// per test file.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The sync contract's promises (`sync-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn copies_that_took_in_the_same_updates_agree() {
                $crate::copies_that_took_in_the_same_updates_agree(($new)());
            }

            #[test]
            fn updates_since_sends_what_is_missing_then_nothing() {
                $crate::updates_since_sends_what_is_missing_then_nothing(($new)());
            }

            #[test]
            fn a_newcomer_gets_everything_from_nothing() {
                $crate::a_newcomer_gets_everything_from_nothing(($new)());
            }

            #[test]
            fn bytes_that_are_not_updates_are_refused_and_change_nothing() {
                $crate::bytes_that_are_not_updates_are_refused_and_change_nothing(($new)());
            }

            #[test]
            fn bytes_that_are_not_a_version_are_refused() {
                $crate::bytes_that_are_not_a_version_are_refused(($new)());
            }

            #[test]
            fn many_copies_converge_over_a_lossy_network() {
                $crate::many_copies_converge_over_a_lossy_network(($new)());
            }
        }
    };
}
