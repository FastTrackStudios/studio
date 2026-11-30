//! Builds the engine. The one crate that names implementations: it makes
//! each one, hands it what it needs, and wraps every service in `Traced`.
//! No logic lives here, so an implementation edit recompiles this crate and
//! the apps, and this crate compiles in a moment.

use std::sync::Arc;

use architect::Traced;
use time::ClockRef;

/// Everything the engine is made of, as the contracts' handles.
pub struct Engine {
    pub clock: ClockRef,
}

/// Build the engine.
pub fn build() -> Engine {
    Engine {
        clock: Arc::new(Traced(system_clock::SystemClock::new())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engine_starts_and_its_clock_keeps_its_promises() {
        let engine = build();
        time::conformance::clock(&engine.clock);
    }
}
