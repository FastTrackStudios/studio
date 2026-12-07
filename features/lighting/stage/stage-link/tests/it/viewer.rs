//! The viewer's keeper: one process for any number of panels, its frames,
//! the lights in its picture, its universes routed and unrouted, its death
//! reported and recovered from, and nothing left when it's not wanted.

use std::net::UdpSocket;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use dmx_out::{DmxOut as _, OutputKind};
use stage_link::fake::DIE_ENV;
use stage_link::route::loopback;
use stage_link::viewer::{Details, Program, Report, Status, Viewer, Want};

/// Long enough for a busy machine to start a process; only a hang waits it.
const WITHIN: Duration = Duration::from_secs(30);

fn stand_in(env: &[(&str, String)]) -> Program {
    Program {
        path: std::env::current_exe().expect("this test binary"),
        args: vec!["--exact".into(), "stand_in".into(), "--nocapture".into()],
        env: env.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect(),
        details: Details::Env,
    }
}

fn room(name: &str) -> Want {
    Want { venue: PathBuf::from("/venues").join(name), universes: vec![1, 2] }
}

fn running(report: &Report) -> bool {
    matches!(report.status, Status::Running { .. })
}

/// Whether a process is there (a reaped one isn't).
fn alive(pid: u32) -> bool {
    // SAFETY: signal 0 checks the process exists; it sends nothing.
    unsafe { libc::kill(i32::try_from(pid).unwrap_or(i32::MAX), 0) == 0 }
}

/// An sACN data packet (E1.31) for `universe` with `levels` first.
fn sacn(universe: u16, levels: &[u8]) -> Vec<u8> {
    let mut packet = vec![0_u8; 126 + 512];
    packet[4..16].copy_from_slice(b"ASC-E1.17\0\0\0");
    packet[113..115].copy_from_slice(&universe.to_be_bytes());
    packet[126..126 + levels.len()].copy_from_slice(levels);
    packet
}

#[test]
fn panels_wanting_the_viewer_start_exactly_one_and_its_frames_arrive_at_the_panels_size() {
    let viewer = Viewer::new(stand_in(&[]), None);
    viewer.want(Some(room("room138-cbu")));
    // A second panel, on the same room.
    viewer.want(Some(room("room138-cbu")));
    let report = viewer.wait_until(WITHIN, running).expect("the viewer runs");
    assert!(matches!(&report.status, Status::Running { venue, .. } if venue == "room138-cbu"), "{report:?}");
    assert!(viewer.feed().wait_for_frames(2, WITHIN), "frames arrive");
    viewer.feed().want_size(40, 24);
    let mut shown = None;
    for _ in 0..400 {
        let (received, _) = viewer.feed().counts();
        assert!(viewer.feed().wait_for_frames(received + 1, WITHIN), "frames keep coming");
        shown = viewer.feed().take(|pixels, taken| (taken.layout, pixels.len())).filter(|(layout, _)| layout.width == 40);
        if shown.is_some() {
            break;
        }
    }
    let (layout, len) = shown.expect("a frame at the panel's size");
    assert_eq!((layout.width, layout.height, len), (40, 24, 40 * 24 * 4));
    assert_eq!(viewer.report().started, 1, "one viewer for both panels");
    let pid = viewer.report().pid.expect("its process");
    assert!(viewer.close(WITHIN), "it stops when Studio closes it");
    assert!(!alive(pid), "and its process is gone");
}

#[test]
fn the_shows_dmx_is_in_the_picture() {
    let viewer = Viewer::new(stand_in(&[]), None);
    viewer.want(Some(room("room138-cbu")));
    let Some(Report { status: Status::Running { sacn_port, .. }, .. }) = viewer.wait_until(WITHIN, running) else { panic!("the viewer runs") };
    let send = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
    let mut colour_of = |levels: [u8; 3]| {
        for at_least in 1..400 {
            send.send_to(&sacn(1, &levels), ("127.0.0.1", sacn_port)).unwrap();
            let (received, _) = viewer.feed().counts();
            assert!(viewer.feed().wait_for_frames(received + 1, WITHIN), "frames keep coming ({at_least})");
            if let Some(pixel) = viewer.feed().take(|pixels, _| [pixels[0], pixels[1], pixels[2]])
                && pixel == levels
            {
                return pixel;
            }
        }
        panic!("the picture never showed {levels:?}");
    };
    assert_eq!(colour_of([255, 128, 0]), [255, 128, 0]);
    assert_eq!(colour_of([0, 0, 200]), [0, 0, 200], "a change in the DMX changes the picture");
    assert!(viewer.close(WITHIN));
}

#[test]
fn each_universe_is_routed_to_the_viewer_and_unrouted_when_it_goes() {
    let outputs = Arc::new(dmx_out_fake::InstantDmxOut::new());
    let viewer = Viewer::new(stand_in(&[]), Some(outputs.clone() as dmx_out::DmxOutRef));
    viewer.want(Some(room("room138-cbu")));
    let Some(Report { status: Status::Running { sacn_port, .. }, .. }) = viewer.wait_until(WITHIN, running) else { panic!("the viewer runs") };
    for universe in [1, 2] {
        let output = outputs.outputs().get(universe).cloned().unwrap_or_else(|| panic!("universe {universe} goes out"));
        let OutputKind::Sacn(sacn) = &output.kinds[0] else { panic!("sACN") };
        assert_eq!(sacn.unicast, [loopback(sacn_port)], "to the viewer's port, on this machine only");
    }
    // The same room with a third universe patched: routed, not restarted.
    viewer.want(Some(Want { universes: vec![1, 2, 3], ..room("room138-cbu") }));
    assert!(viewer.wait_until(WITHIN, |report| report.routed == [1, 2, 3]).is_some(), "universe 3 routed");
    assert!(outputs.outputs().get(3).is_some());
    assert_eq!(viewer.report().started, 1);
    viewer.want(None);
    assert!(viewer.wait_until(WITHIN, |report| report.status == Status::Off && report.pid.is_none()).is_some());
    assert_eq!(outputs.outputs().all().count(), 0, "nothing of the viewer's left in the outputs");
    assert!(viewer.close(WITHIN));
}

#[test]
fn a_viewer_that_dies_is_reported_and_started_again() {
    let folder = std::env::temp_dir().join(format!("stage-link-die-{}", std::process::id()));
    let _ = std::fs::remove_file(&folder);
    let viewer = Viewer::new(stand_in(&[(DIE_ENV, folder.display().to_string())]), None);
    viewer.want(Some(room("room138-cbu")));
    let died = viewer.wait_until(WITHIN, |report| report.died == 1).expect("the first viewer dies");
    match &died.status {
        Status::Stopped { why, restarting } => {
            assert!(why.contains("exited (3)"), "said how: {why}");
            assert!(why.contains("dying on purpose"), "and what it last said: {why}");
            assert!(restarting, "and that it's starting again");
        }
        other => panic!("reported stopped, not {other:?}"),
    }
    let again = viewer.wait_until(WITHIN, |report| report.started == 2 && running(report)).expect("a second viewer runs");
    assert_eq!(again.died, 1);
    assert!(viewer.feed().wait_for_frames(4, WITHIN), "and its frames arrive, past where the first died");
    let _ = std::fs::remove_file(&folder);
    assert!(viewer.close(WITHIN));
}

#[test]
fn the_viewer_stops_when_nothing_wants_it_and_follows_a_new_venue() {
    let viewer = Viewer::new(stand_in(&[]), None);
    viewer.want(Some(room("room138-cbu")));
    let first = viewer.wait_until(WITHIN, running).and_then(|report| report.pid).expect("the viewer runs");
    viewer.want(Some(room("norco")));
    let second = viewer
        .wait_until(WITHIN, |report| report.started == 2 && matches!(&report.status, Status::Running { venue, .. } if venue == "norco"))
        .expect("another venue: another viewer, on it");
    assert!(!alive(first), "the first one's gone");
    viewer.want(None);
    assert!(viewer.wait_until(WITHIN, |report| report.status == Status::Off && report.pid.is_none()).is_some(), "the panel closed: no viewer");
    assert!(!alive(second.pid.expect("its process")));
    assert!(viewer.close(WITHIN));
}

#[test]
fn a_viewer_that_isnt_there_is_said_not_started() {
    let viewer = Viewer::new(Program::stage_viz(PathBuf::from("/nowhere/stage-viz")), None);
    viewer.want(Some(room("room138-cbu")));
    let report = viewer.wait_until(WITHIN, |report| matches!(report.status, Status::Missing { .. })).expect("said missing");
    assert_eq!(report.status, Status::Missing { looked: PathBuf::from("/nowhere/stage-viz") });
    assert_eq!(report.started, 0);
    assert!(viewer.close(WITHIN));
}
