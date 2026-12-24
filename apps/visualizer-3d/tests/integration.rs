//! `visualizer-3d --process-view`, the real viewer, as Studio's pane starts it
//! (`architect_process_view::host`): it takes the hello, serves frames at
//! the pane's size, and its process is gone once the session ends.
//!
//! It draws on the GPU, which this binary's other tests never do, so it's
//! ignored by default: `cargo test -p visualizer-3d --test integration -- --ignored process_view`.

use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use architect_process_view::host::{self, Program, Status};
use architect_process_view::wire::Adapter;

/// A cold start compiles the viewer's pipelines; only a hang waits this.
const WITHIN: Duration = Duration::from_secs(180);

#[test]
#[ignore = "integration: draws on the GPU: cargo test -p visualizer-3d --test integration -- --ignored process_view"]
fn process_view_the_real_viewer_serves_the_panes_frames_and_ends_with_its_session() {
    let port = std::net::UdpSocket::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
    let venue = lighting_data::root().join("data/venues/room138-cbu");
    let program = Program::new(env!("CARGO_BIN_EXE_visualizer-3d")).args([
        "--process-view".to_owned(),
        "--venue".to_owned(),
        venue.display().to_string(),
        "--sacn-port".to_owned(),
        port.to_string(),
    ]);
    let session = host::session("stage 3d#test", &program);
    let (woke, wakes) = mpsc::channel::<()>();
    session.attach_wake(Some(Arc::new(move || {
        let _ = woke.send(());
    })));
    session.greet_without_window(320, 200, Adapter::default());
    let until = Instant::now() + WITHIN;
    let mut taken = 0;
    while taken < 5 {
        let left = until.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "frames never came: {:?}", session.snapshot());
        if let Status::Stopped(why) = session.snapshot().status {
            panic!("the viewer stopped: {why}");
        }
        let _ = wakes.recv_timeout(left.min(Duration::from_secs(1)));
        session.greet_without_window(320, 200, Adapter::default());
        taken += session.take_frames_without_window();
    }
    let snapshot = session.snapshot();
    eprintln!(
        "process view: {taken} frames, size {:?}, transport {:?}",
        snapshot.size, snapshot.transport
    );
    let pid = snapshot.pid.expect("its process");
    host::end("stage 3d#test");
    let gone = |pid: u32| {
        !std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    };
    let until = Instant::now() + Duration::from_secs(10);
    while !gone(pid) {
        assert!(Instant::now() < until, "the viewer outlived its session");
        let _ = wakes.recv_timeout(Duration::from_millis(100));
    }
}
