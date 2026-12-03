//! The MIDI foot controller, heard: its port found by name (the setup's
//! [`Controller::port`]), listened to on the control side, each message
//! its bindings answer handed on as a press of a footswitch. Looked for
//! again every couple of seconds, so a controller plugged in late (or
//! again, after a cable is knocked) is heard without a restart.

use std::sync::{
    Arc, Mutex, PoisonError,
    mpsc::{self, Receiver, Sender},
};
use std::time::Duration;

use midi_device::{MidiDevice as _, PortId};

use crate::setup::Controller;

/// How often the ports are looked through for the controller.
const LOOK_EVERY: Duration = Duration::from_secs(2);

/// A footswitch pressed: its place (0..5) and whether on the hold row.
pub type Press = (usize, bool);

/// The controller being listened for.
pub struct Footswitch {
    /// The presses, in the order they came.
    pub presses: Receiver<Press>,
    /// The port it's heard on, while it is.
    pub connected: Arc<Mutex<Option<String>>>,
}

impl Footswitch {
    /// The port it's heard on now, if any.
    pub fn connected(&self) -> Option<String> {
        self.connected.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// Listen for `controller` from now on, on threads of its own (they live
/// as long as the process). `None`: the computer's MIDI wouldn't open.
pub fn listen(controller: Controller) -> Option<Footswitch> {
    let ports = midi_ports::MidiPorts::new("Signal Live", midi_ports::Clock::monotonic()).ok()?;
    let (pressed, presses) = mpsc::channel();
    let connected = Arc::new(Mutex::new(None));
    let shown = connected.clone();
    std::thread::Builder::new()
        .name("footswitch".into())
        .spawn(move || look(&ports, &controller, &pressed, &shown))
        .ok()?;
    Some(Footswitch { presses, connected })
}

/// Look for the controller's port every [`LOOK_EVERY`]; listen while it's
/// there; forget it when it's gone.
fn look(ports: &midi_ports::MidiPorts, controller: &Controller, pressed: &Sender<Press>, connected: &Mutex<Option<String>>) {
    let wanted = controller.port.to_lowercase();
    let mut heard: Option<(PortId, Receiver<(u64, Vec<u8>)>)> = None;
    loop {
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
