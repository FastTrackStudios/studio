//! The form an instrument is saved in.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Instrument, LayersError};

/// The form this version writes, and the newest it reads. A new field with a
/// default is no new form; one that an older version must not ignore is.
pub const FORMAT: u32 = 1;

/// A saved instrument, not looked at yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Saved {
    format: u32,
    instrument: Instrument,
}

impl Saved {
    #[must_use]
    pub fn new(instrument: Instrument) -> Saved {
        Saved {
            format: FORMAT,
            instrument,
        }
    }

    /// The instrument in it.
    ///
    /// # Errors
    ///
    /// [`LayersError::Newer`] from a version newer than this one, and what
    /// [`Instrument::check`] finds.
    pub fn open(self) -> Result<Instrument, LayersError> {
        if self.format > FORMAT {
            return Err(LayersError::Newer {
                format: self.format,
                newest: FORMAT,
            });
        }
        self.instrument.check()?;
        Ok(self.instrument)
    }
}
