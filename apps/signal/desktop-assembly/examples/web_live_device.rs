//! Signal as a Remote device with no sound card, for trying live mode from
//! a browser (`docs/web.md`, "Live mode"): the rig is a fake (it plays
//! nothing), the gateway is on 127.0.0.1, and the rig link's pass is
//! printed. Runs until stopped.
//!
//!   cargo run -p signal-assembly --example web_live_device -- [rig port, 0: any]

use std::{sync::Arc, time::Duration};

use signal_assembly::{Desktop, Made, Plan};
use signal_pages::{Mode, SignalHost as _};
use signal_performance::Profile;

fn main() {
    let port = std::env::args().nth(1).and_then(|port| port.parse().ok()).unwrap_or(0);
    let root = tempfile::tempdir().expect("a folder");
    let desktop = Desktop::open(Plan {
        mode: Mode::Device { session: None },
        songs: root.path().join("songs"),
        setlists: root.path().join("setlists"),
        home: root.path().join("signal-home"),
        profile: "Worship Guitar".to_owned(),
        setlist: None,
        make_rig: Arc::new(|profile: &Profile| {
            println!("load: {}", profile.name);
            Ok(Made {
                rig: Arc::new(signal_performance_fake::FakeRig::new(&profile.rig_patches())),
                device: "No sound card".to_owned(),
                block: 128,
            })
        }),
        session_pass: None,
        song: None,
        rig_pass_file: root.path().join("rig-link.pass"),
        rig_pass: None,
        rig_port: port,
        load: false,
        into_rig: false,
    })
    .expect("Signal opens as a Remote device");
    let gateway = desktop.web_gateway().expect("a gateway");
    let pass = std::fs::read_to_string(root.path().join("rig-link.pass")).expect("the pass");
    println!("gateway ws://{gateway}  pass {}", pass.trim());
    loop {
        desktop.tick();
        std::thread::sleep(Duration::from_millis(16));
    }
}
