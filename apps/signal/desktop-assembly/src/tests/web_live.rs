//! Live mode: a web page controls this machine's rig (`docs/web.md`). A
//! Remote device serves its rig, and its gateway lets a page in with the
//! rig link's pass. The page here is `web-carrier`'s native client, as a
//! browser's socket would be. Its Load with no profile of its own plays the
//! device's library profile, and its presses play on the device. A wrong
//! pass is turned away. Waits are on a condition, bounded.

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use crate::{Desktop, Made, Plan};
use carrier::PeerId;
use signal_pages::{Mode, SignalHost as _};
use signal_performance::{LiveRig as _, Profile};
use signal_rig_link::{Dialled, RigDial};

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::yield_now();
    }
}

type Made_ = Arc<Mutex<Vec<Arc<signal_performance_fake::FakeRig>>>>;

fn device(root: &std::path::Path) -> (Desktop, Made_) {
    let made: Made_ = Arc::default();
    let kept = made.clone();
    let desktop = Desktop::open(Plan {
        mode: Mode::Device { session: None },
        songs: root.join("songs"),
        setlists: root.join("setlists"),
        home: root.join("signal-home"),
        profile: "Worship Guitar".to_owned(),
        setlist: None,
        make_rig: Arc::new(move |profile: &Profile| {
            let rig = Arc::new(signal_performance_fake::FakeRig::new(&profile.rig_patches()));
            kept.lock().expect("not poisoned").push(rig.clone());
            Ok(Made {
                rig,
                device: "Test rig".to_owned(),
                block: 128,
            })
        }),
        session_pass: None,
        song: None,
        rig_pass_file: root.join("rig-link.pass"),
        rig_pass: None,
        rig_port: 0,
        load: false,
        into_rig: false,
    })
    .expect("Signal opens as a Remote device");
    (desktop, made)
}

#[test]
fn a_page_loads_the_devices_own_rig_and_plays_it() {
    let root = tempfile::tempdir().expect("a folder");
    let (desktop, made) = device(root.path());
    let gateway = desktop.web_gateway().expect("a Remote device lets web pages in");
    assert!(gateway.ip().is_loopback(), "only this machine: a TLS front faces the network");
    let pass = std::fs::read_to_string(root.path().join("rig-link.pass")).expect("the rig link's pass");
    let (carrier, _link) = web_carrier::connect(gateway, PeerId(1 << 40), pass.trim()).expect("the page is let in");
    let mut dial = RigDial::new(Arc::new(carrier), Arc::new(signal_rig_link::builtin_parameters));

    until("the device says it plays nothing", || {
        desktop.tick();
        dial.poll();
        *dial.state() == Dialled::NoRig { failed: None }
    });
    assert!(dial.load(serde_json::Value::Null), "Load, with no profile of the page's own");
    until("the device's rig, mirrored on the page", || {
        desktop.tick();
        dial.poll();
        *dial.state() == Dialled::Rig
    });
    let (linked, value) = dial.linked().expect("a linked rig");
    assert_eq!(value["name"], "Worship Guitar", "the device's library profile");

    let rig = made.lock().expect("not poisoned")[0].clone();
    let other = linked
        .patches()
        .into_iter()
        .find(|patch| *patch != rig.playing())
        .expect("a second patch");
    assert!(linked.play(&other));
    until("the press played on the device", || {
        dial.poll();
        desktop.tick();
        rig.playing() == other
    });
}

#[test]
fn a_page_with_the_wrong_pass_is_turned_away() {
    let root = tempfile::tempdir().expect("a folder");
    let (desktop, _made) = device(root.path());
    let gateway = desktop.web_gateway().expect("a gateway");
    let refused = web_carrier::connect(gateway, PeerId(1 << 40), "not-the-pass")
        .err()
        .expect("refused");
    assert!(refused.contains("pass"), "said why: {refused}");
}
