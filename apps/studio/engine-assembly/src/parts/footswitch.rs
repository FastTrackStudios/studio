//! The MIDI foot controller, heard through the engine's own MIDI ports:
//! its port found by name (the setup's [`Controller::port`]), listened to
//! on the control side, each message its bindings answer
//! ([`Controller::pressed`], the contract's rule) handed on as a press of
//! a footswitch. Looked for again every couple of seconds, so a
//! controller plugged in late (or again, after a cable is knocked) is
//! heard without a restart. Moved here from `signal-performance`.

use std::sync::{
    Arc, Mutex, PoisonError,
    mpsc::{self, Receiver, Sender},
};
use std::time::Duration;

use midi_device::PortId;
use signal_performance::setup::Controller;

/// How often the ports are looked through for the controller.
const LOOK_EVERY: Duration = Duration::from_secs(2);

/// A footswitch pressed: its place (0..5) and whether on the hold row.
pub type Press = (usize, bool);

/// The controller being listened for.
pub(crate) struct Footswitch {
    /// The presses, in the order they came.
    presses: Mutex<Receiver<Press>>,
    /// The port it's heard on, while it is.
    connected: Arc<Mutex<Option<String>>>,
}

impl signal_performance::FootController for Footswitch {
    fn take_presses(&self) -> Vec<(usize, bool)> {
        self.presses.lock().unwrap_or_else(PoisonError::into_inner).try_iter().collect()
    }

    fn connected(&self) -> Option<String> {
        self.connected.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// Listen for `controller` from now on through `ports`, on a thread of its
/// own (it stops when the presses are no longer taken). `None`: the
/// thread wouldn't start.
pub(crate) fn listen(ports: Arc<midi_ports::MidiPorts>, controller: Controller) -> Option<Footswitch> {
    let (pressed, presses) = mpsc::channel();
    let connected = Arc::new(Mutex::new(None));
    let shown = connected.clone();
    std::thread::Builder::new()
        .name("footswitch".into())
        .spawn(move || look(&ports, &controller, &pressed, &shown))
        .ok()?;
    Some(Footswitch {
        presses: Mutex::new(presses),
        connected,
    })
}

/// Look for the controller's port every [`LOOK_EVERY`]; listen while it's
/// there; forget it when it's gone.
fn look(ports: &midi_ports::MidiPorts, controller: &Controller, pressed: &Sender<Press>, connected: &Mutex<Option<String>>) {
    let wanted = controller.port.to_lowercase();
    type Heard = (PortId, Receiver<(u64, Vec<u8>)>);
    let mut heard: Option<Heard> = None;
    loop {
        // A port list that didn't refresh is looked through as it was.
        let _ = ports.rescan();
        let found = ports
            .listed()
            .ports
            .into_iter()
            .find(|port| port.direction == midi_device::Direction::Input && port.name.to_lowercase().contains(&wanted));
        match (&found, &heard) {
            (Some(port), None) => {
                let (to, from) = mpsc::channel();
                if ports.listen(&port.id, to).is_ok() {
                    tracing::info!(port = %port.name, "footswitch: the controller is heard");
                    *connected.lock().unwrap_or_else(PoisonError::into_inner) = Some(port.name.clone());
                    heard = Some((port.id.clone(), from));
                }
            }
            (None, Some((id, _))) => {
                tracing::info!(port = %id.0, "footswitch: the controller is gone");
                ports.unlisten(id);
                *connected.lock().unwrap_or_else(PoisonError::into_inner) = None;
                heard = None;
            }
            _ => {}
        }
        // Until the next look, hand on what it plays.
        let until = std::time::Instant::now() + LOOK_EVERY;
        loop {
            let left = until.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                break;
            }
            let Some((_, from)) = &heard else {
                std::thread::sleep(left);
                break;
            };
            match from.recv_timeout(left) {
                Ok((_, bytes)) => {
                    if let Some(press) = controller.pressed(controller.channel, &bytes)
                        && pressed.send(press).is_err()
                    {
                        // No one's listening for presses: the app is closing.
                        return;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => break,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    heard = None;
                    *connected.lock().unwrap_or_else(PoisonError::into_inner) = None;
                    break;
                }
            }
        }
    }
}
