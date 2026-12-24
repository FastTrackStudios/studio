//! What Ignition's pages share, kept by the app over them: the busk and
//! where its presses go (here, or a lights machine's), the groups picked,
//! what the Rig page shows and tests, and the stage picture's shape.

use dioxus::prelude::*;
use launcher_model::busk::{Busk, BuskPress};
use launcher_model::live_fx::LightAsk;

/// The busk, shared by Ignition's tabs (and read by the app's clock);
/// none: a page's own.
#[derive(Clone, Copy)]
pub struct BuskShared(pub Signal<Busk>);

/// The shared busk, else this component's own.
pub fn use_busk() -> Signal<Busk> {
    let own = use_signal(Busk::default);
    try_use_context::<BuskShared>().map_or(own, |shared| shared.0)
}

/// Presses go to a busk on another machine (`ignition-link`): given, the
/// pages press nothing here and the shared busk is the copy that machine
/// sends back.
#[derive(Clone, Copy)]
pub struct RemoteBusk(pub Callback<BuskPress>);

/// The link to the busk's machine as the Console's chip shows it: its
/// words, its dot (green, amber, red, grey), and what a press on it does
/// (the phone's connect sheet); none: the busk is this machine's own.
#[derive(Clone, Copy)]
pub struct LinkChip(pub Signal<Option<(String, String)>>, pub Option<Callback<()>>);

// layout:allow(static) the busk machine's clock less this one's, set by the app's link (one clock per process)
static CLOCK_OFFSET: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Put the busk's clock `offset` ms from this machine's: a controller's,
/// so the times in its presses and what it draws are the busk machine's.
pub fn set_clock_offset(offset: f64) {
    CLOCK_OFFSET.store(offset.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

/// Milliseconds on the clock the busk and the app share (the busk
/// machine's, on a controller: [`set_clock_offset`]).
#[must_use]
pub fn now_ms() -> f64 {
    let here = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map_or(0.0, |since| since.as_secs_f64() * 1000.0);
    here + f64::from_bits(CLOCK_OFFSET.load(std::sync::atomic::Ordering::Relaxed))
}

/// A press on the busk, what it asks handed to the app.
#[must_use]
pub fn use_send(on_light: Callback<LightAsk>) -> Callback<BuskPress> {
    let busk = use_busk();
    let remote = try_use_context::<RemoteBusk>();
    use_callback(move |press: BuskPress| {
        if let Some(RemoteBusk(remote)) = remote {
            remote.call(press);
            return;
        }
        let mut busk = busk;
        let drives = busk.write().press(press);
        if !drives.is_empty() {
            on_light.call(LightAsk::Drives(drives));
        }
    })
}

/// The groups picked on the phone's desk, shared by its Looks and FX tabs
/// (indexes into [`PhoneDesk::groups`]).
#[derive(Clone, Copy)]
pub struct Picked(pub Signal<Vec<usize>>);

/// Whether the Rig tab shows the addresses (else the desk), kept by the
/// launcher so it stays as it was.
#[derive(Clone, Copy)]
pub struct RigAddresses(pub Signal<bool>);

/// The fixture the Rig tab tests (the Address editor's Test), kept by the
/// app so it can light the stage's feed close on it; none: not testing.
#[derive(Clone, Copy)]
pub struct RigTest(pub Signal<Option<u32>>);

/// The feed's shape: 16:9.
pub const FEED_ASPECT: (u32, u32) = (16, 9);

/// The feed's height for a panel `width` wide (a phone's 402 pt, 226 pt).
#[must_use]
pub fn feed_height(width: f64) -> f64 {
    (width * f64::from(FEED_ASPECT.1) / f64::from(FEED_ASPECT.0)).round()
}
