//! Old Signal's opening screen over the window while a rig loads: the
//! remembered rig at a start, and a rig chosen in the rig chooser. The rig
//! here is made only when the test says (as captures and a device take their
//! time), so the screen is seen, then lifts once the rig plays.

use super::common;

use std::time::Duration;

use common::{Gate, Run, desktop_with, library};
use signal_pages::{HostRef, Mode, RigNow};

/// An iPad held sideways: the rig's whole screen.
const SIZE: (u32, u32) = (1194, 834);

fn playing(host: &HostRef) -> Option<String> {
    match host.0.rig() {
        RigNow::Playing { profile, .. } => Some(profile),
        _ => None,
    }
}

#[test]
fn the_remembered_rig_loads_under_the_opening_screen() {
    let root = tempfile::tempdir().expect("a folder");
    let library = library(root.path());
    let gate = Gate::shut();
    let (host, rigs) = desktop_with(root.path(), &library, Mode::Standalone, None, true, gate.clone());
    let opener = gate.opener();
    assert!(host.0.rig().loading(), "the window opens before the rig is in: {:?}", host.0.rig());
    let mut run = Run::open(host.clone(), SIZE);

    run.step = "opening";
    run.frame();
    assert!(run.has("[data-signal-loading]"), "the loading screen is up as the window opens");
    assert!(rigs.borrow().is_empty(), "the rig is still being made");

    run.step = "the rig in";
    drop(opener);
    run.until("the loading screen gone", Duration::from_secs(20), |run| !run.has("[data-signal-loading]"));
    assert_eq!(playing(&host).as_deref(), Some("Worship Guitar"), "the remembered rig plays");
    assert_eq!(*rigs.borrow(), ["Worship Guitar"], "made once");
    assert!(run.has("[data-signal-page=signal]"), "straight into the rig");
}

#[test]
fn a_rig_chosen_loads_under_the_opening_screen() {
    let root = tempfile::tempdir().expect("a folder");
    let library = library(root.path());
    let gate = Gate::shut();
    let (host, rigs) = desktop_with(root.path(), &library, Mode::Standalone, None, false, gate.clone());
    let opener = gate.opener();
    let mut run = Run::open(host.clone(), SIZE);

    run.step = "the rig chooser";
    run.opened();
    assert!(!run.has("[data-signal-loading]"), "nothing loads at a first start");
    // The rig chooser: a panel over the rig, from the foot bar's Rigs.
    run.tap("[data-foot=way-out]");
    run.until("the rig chooser", Duration::from_secs(10), |run| run.has("[data-signal-rigs-back]"));

    run.step = "the first rig (Worship Guitar) chosen";
    run.tap("[data-signal-rig-choice]");
    run.until("the loading screen", Duration::from_secs(5), |run| run.has("[data-signal-loading]"));
    assert!(host.0.rig().loading(), "it loads: {:?}", host.0.rig());
    assert!(rigs.borrow().is_empty(), "the rig is still being made");

    run.step = "the rig in";
    drop(opener);
    run.until("the loading screen gone", Duration::from_secs(20), |run| !run.has("[data-signal-loading]"));
    assert_eq!(playing(&host).as_deref(), Some("Worship Guitar"), "the chosen rig plays");
    assert_eq!(*rigs.borrow(), ["Worship Guitar"], "made once");
}
