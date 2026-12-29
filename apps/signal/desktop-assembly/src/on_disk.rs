//! The instruments that play from sound packs on this computer: what a
//! browser's rig hasn't (its own `on_disk.rs` says so).

use std::sync::Arc;

use signal::Block;
use signal_engine::patches::{MadeBlock, Making, Values};
use sound_layers_engine::{Follower, Setup, Trouble, on_this_computer};

/// A kit, or a keyboard, of layered sounds: the instrument in `block`'s
/// state, followed as it is edited. Its packs are read beside the music, so
/// it's silent until they're in.
pub fn layers(block: &Block, making: Making) -> Result<MadeBlock, String> {
    let setup = Setup {
        rate: making.rate.hz(),
        max_frames: making.max_frames,
        find: on_this_computer(),
    };
    let id = block.id.clone();
    let tell = move |troubles: &[Trouble]| {
        for trouble in troubles {
            tracing::warn!(block = %id, layer = trouble.layer.0, why = %trouble.why, "a layer of a kit doesn't sound as it should");
        }
    };
    let state = block.state.as_deref().filter(|_| !making.far);
    let (follower, processor) = Follower::new(setup, state, false, Box::new(tell)).map_err(|why| why.to_string())?;
    let follower = Arc::new(follower);
    let (takes, frees, most_latency) = (follower.clone(), follower.clone(), follower.most_latency());
    Ok(MadeBlock {
        processor: Box::new(processor),
        // Everything it can be set to is in its state.
        parameters: Box::new(move |_: &Values| Some(follower.latency())),
        most_latency,
        collect: Box::new(move || frees.collect()),
        state: Some(Box::new(move |state| takes.take(state))),
    })
}
