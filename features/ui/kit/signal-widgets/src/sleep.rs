//! Sleep for a while, portably: a stand-in for old architect's
//! `platform::sleep` (FastTrackStudios/architect 7e36656,
//! `crates/architect/src/platform.rs`), which architect `lean` does not carry.
//! Copied as it was.

use std::time::Duration;

/// Sleep for `dur`, portably.
///
/// Native: [`tokio::time::sleep`] (needs a tokio runtime). Wasm: a
/// `setTimeout`-backed `TimeoutFuture`. Sub-millisecond resolution is lost
/// on wasm (the browser timer is millisecond-grained).
pub async fn sleep(dur: Duration) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        tokio::time::sleep(dur).await;
    }
    #[cfg(target_arch = "wasm32")]
    {
        // `as u32` saturates anything past ~49 days, which no sane backoff
        // reaches; round up so a sub-ms delay still yields to the event loop.
        let ms = dur.as_millis().min(u128::from(u32::MAX)) as u32;
        gloo_timers::future::TimeoutFuture::new(ms).await;
    }
}
