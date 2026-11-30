//! The engine process. For now it sets up telemetry, builds the engine,
//! reports how long that took, and exits. Step 1 gives it a sound card and
//! actions over HTTP and MCP.

use std::{process::ExitCode, time::Instant};

use telemetry::metric;
use time::Clock;

fn main() -> ExitCode {
    // An app is where reading the computer's clock is allowed: everything
    // below it is handed a `time::Clock`.
    let began = Instant::now();
    // First, so everything after it is traced.
    let _telemetry = match telemetry::setup::init(env!("CARGO_PKG_NAME")) {
        Ok(telemetry) => telemetry,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::FAILURE;
        }
    };
    let engine = studio_engine::build();
    tracing::info!(
        { metric::ENGINE_STARTS } = 1_u64,
        { metric::ENGINE_START_MS } = began.elapsed().as_secs_f64() * 1_000.0,
        clock_seconds = engine.clock.elapsed().0,
        "engine started"
    );
    ExitCode::SUCCESS
}
