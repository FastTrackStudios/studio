//! The instruments that play from sound packs: files on disk, which a
//! browser hasn't. The desktop's rig has them in its own `on_disk.rs`
//! ([`effects`](crate::effects) is compiled there too).

use signal::Block;
use signal_engine::patches::{MadeBlock, Making};

pub fn layers(_: &Block, _: Making) -> Result<MadeBlock, String> {
    Err("a kit plays from sound packs on disk: only in the desktop app for now".into())
}
