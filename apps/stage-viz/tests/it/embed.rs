//! `stage-viz --embed`, the real viewer, run by Studio's keeper
//! (`stage_link::viewer`): it connects, sends frames at the panel's size,
//! the picture brightens when the DMX it's sent lights the rig, and its
//! process is gone once the keeper closes it.
//!
//! It draws on the GPU, which this binary's other tests never do, so it's
//! ignored by default: `cargo test -p stage-viz --test it -- --ignored embed`.

use std::path::PathBuf;
use std::time::Duration;

use stage_link::viewer::{Program, Report, Status, Viewer, Want};

/// A cold start compiles the viewer's pipelines; only a hang waits this.
const WITHIN: Duration = Duration::from_secs(180);

/// An sACN data packet (E1.31) for `universe`, every level `level`.
fn sacn(universe: u16, level: u8) -> Vec<u8> {
    let mut packet = vec![0_u8; 126 + 512];
    packet[0..2].copy_from_slice(&0x0010_u16.to_be_bytes());
    packet[4..16].copy_from_slice(b"ASC-E1.17\0\0\0");
    packet[16..18].copy_from_slice(&(0x7000_u16 | (638 - 16)).to_be_bytes());
    packet[18..22].copy_from_slice(&0x0000_0004_u32.to_be_bytes());
    packet[38..40].copy_from_slice(&(0x7000_u16 | (638 - 38)).to_be_bytes());
    packet[40..44].copy_from_slice(&0x0000_0002_u32.to_be_bytes());
    packet[44..50].copy_from_slice(b"a test");
    packet[108] = 100;
    packet[113..115].copy_from_slice(&universe.to_be_bytes());
    packet[115..117].copy_from_slice(&(0x7000_u16 | (638 - 115)).to_be_bytes());
    packet[117] = 0x02;
    packet[118] = 0xa1;
    packet[121..123].copy_from_slice(&1_u16.to_be_bytes());
    packet[123..125].copy_from_slice(&513_u16.to_be_bytes());
    packet[126..].fill(level);
    packet
}

/// The brightest of the next frames' mean levels, the rig sent `level` on
/// every channel of `universes` before each.
fn brightness(viewer: &Viewer, port: u16, universes: &[u16], level: u8) -> f64 {
    let send = std::net::UdpSocket::bind(("127.0.0.1", 0)).unwrap();
    let mut brightest: f64 = 0.0;
    for frame in 0..40 {
        for universe in universes {
            send.send_to(&sacn(*universe, level), ("127.0.0.1", port)).unwrap();
        }
        let (received, _) = viewer.feed().counts();
        assert!(viewer.feed().wait_for_frames(received + 1, WITHIN), "frame {frame} never came");
        // The first frames still show what came before.
        if frame < 20 {
            let _ = viewer.feed().take(|_, _| ());
            continue;
        }
        if let Some(mean) = viewer.feed().take(|pixels, taken| {
            let layout = taken.layout;
            let mut sum = 0_u64;
            for row in pixels.chunks(layout.stride as usize).take(layout.height as usize) {
                for pixel in row[..layout.width as usize * 4].chunks_exact(4) {
                    sum += u64::from(pixel[0]) + u64::from(pixel[1]) + u64::from(pixel[2]);
                }
            }
            sum as f64 / f64::from(layout.width * layout.height * 3)
        }) {
            brightest = brightest.max(mean);
        }
    }
    brightest
}

fn gone(pid: u32) -> bool {
    !std::process::Command::new("kill").args(["-0", &pid.to_string()]).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success())
}

#[test]
#[ignore = "draws on the GPU: cargo test -p stage-viz --test it -- --ignored embed"]
fn embed_the_real_viewer_serves_a_panel_lit_by_the_dmx_it_is_sent() {
    let viewer = Viewer::new(Program::stage_viz(PathBuf::from(env!("CARGO_BIN_EXE_stage-viz"))), None);
    viewer.feed().want_size(320, 200);
    let universes = vec![1, 2, 3, 4];
    viewer.want(Some(Want { venue: lighting_data::root().join("data/venues/room138-cbu"), universes: universes.clone() }));
    let Some(Report { status: Status::Running { sacn_port, .. }, pid: Some(pid), .. }) =
        viewer.wait_until(WITHIN, |report| matches!(report.status, Status::Running { .. }) || matches!(report.status, Status::Stopped { .. }))
    else {
        panic!("the viewer runs: {:?}", viewer.report());
    };
    assert!(viewer.feed().wait_for_frames(2, WITHIN), "frames arrive");
    let size = viewer.feed().take(|_, taken| (taken.layout.width, taken.layout.height));
    let dark = brightness(&viewer, sacn_port, &universes, 0);
    let lit = brightness(&viewer, sacn_port, &universes, 255);
    eprintln!("embed: {size:?}, dark {dark:.1}, lit {lit:.1}");
    assert!(lit > dark + 5.0, "the rig lit brightens the picture: dark {dark:.1}, lit {lit:.1}");
    assert_eq!(viewer.report().started, 1);
    assert!(viewer.close(WITHIN), "the keeper closes it");
    assert!(gone(pid), "and its process is gone");
}
