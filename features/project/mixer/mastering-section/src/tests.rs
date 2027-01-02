extern crate alloc;

use alloc::vec;

use effect_chains::{EffectChains, OwnedChain, Owner};
use signal::{Block, Chain};

use crate::{Heard, MasteringAction, Refused, after, is_used};

fn with(owner: Owner, blocks: alloc::vec::Vec<Block>) -> EffectChains {
    let chain = Chain::serial("mastering", blocks);
    EffectChains::from_parts([OwnedChain { owner, chain }], |_| true)
}

#[test]
fn an_empty_section_is_refused_and_the_masters_own_effects_are_not_it() {
    let hear = MasteringAction::HearMastering { mastering: true };
    let on_the_master = with(Owner::Master, vec![Block::signal("1", "eq")]);
    let mut unloaded = Block::signal("1", "eq");
    unloaded.unloaded = true;
    for effects in [EffectChains::default(), on_the_master, with(Owner::Mastering, vec![unloaded])] {
        assert!(!is_used(&effects));
        assert_eq!(after(false, &effects, hear), Err(Refused::NothingInIt));
        assert_eq!(after(false, &effects, MasteringAction::SwapMastering), Err(Refused::NothingInIt));
        assert_eq!(after(true, &effects, MasteringAction::SwapMastering), Ok(false), "always off again");
    }
}

#[test]
fn it_is_switched_and_swapped() {
    let effects = with(Owner::Mastering, vec![Block::signal("1", "eq")]);
    assert_eq!(after(false, &effects, MasteringAction::HearMastering { mastering: true }), Ok(true));
    assert_eq!(after(true, &effects, MasteringAction::HearMastering { mastering: true }), Ok(true));
    assert_eq!(
        after(true, &effects, MasteringAction::HearMastering { mastering: false }),
        Ok(false)
    );
    assert_eq!(after(false, &effects, MasteringAction::SwapMastering), Ok(true));
}

#[test]
fn as_json_it_reads_as_it_is_written() {
    let hear: MasteringAction = serde_json::from_str(r#"{"action":"hear_mastering","mastering":true}"#).unwrap();
    assert_eq!(hear, MasteringAction::HearMastering { mastering: true });
    assert_eq!(serde_json::to_string(&Heard::default()).unwrap(), r#"{"on":false}"#);
    assert_eq!(serde_json::to_string(&Owner::Mastering).unwrap(), r#""mastering""#);
}
