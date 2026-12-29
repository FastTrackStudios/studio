//! The processor contract's promises.

use super::support::setup;
use crate::SoundLayers;

processor_conformance::suite!(|| SoundLayers::new(setup(std::path::PathBuf::new(), processor_conformance::FORMAT.max_frames)).1);
