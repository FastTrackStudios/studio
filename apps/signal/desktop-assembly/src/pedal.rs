//! The foot controller on a desktop: its MIDI port found by name and
//! listened to on a thread of its own (looked for again every couple of
//! seconds, so a pedal that connects late or drops out comes back), each
//! message it sends handed on as a switch's edge (`signal_cues::PedalMap`).
//! What the edges do is the desktop's ([`crate::Desktop`]): the stacks'
//! switches handed to the rig's pages as presses, the step switch moving
//! through the set's sections, whose patches are handed on as actions.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use signal_cues::{Edge, PedalMap};
use signal_performance::PerformAction;

/// How often the ports are looked through for the pedal.
const LOOK_EVERY: Duration = Duration::from_secs(2);

/// The pedal: its edges as they came, and what the desktop made of them
/// for the rig's pages to take.
pub(crate) struct Pedal {
    edges: Mutex<Option<Receiver<Edge>>>,
    connected: Arc<Mutex<Option<String>>>,
    presses: Mutex<Vec<(usize, bool)>>,
    actions: Mutex<Vec<PerformAction>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Pedal {
    /// A pedal listened for on a port whose name holds `port` (none: no
    /// MIDI, only the screen's choices handed on).
    pub(crate) fn new(port: Option<&str>) -> Pedal {
        let connected = Arc::new(Mutex::new(None));
        let edges = port.and_then(|port| {
            let (to, from) = mpsc::channel();
            let wanted = port.to_lowercase();
            let shown = connected.clone();
            std::thread::Builder::new()
                .name("pedal".into())
                .spawn(move || listen(&wanted, &to, &shown))
                .ok()
                .map(|_| from)
        });
        Pedal {
            edges: Mutex::new(edges),
            connected,
            presses: Mutex::new(Vec::new()),
            actions: Mutex::new(Vec::new()),
        }
    }

    /// The edges since the last take.
    pub(crate) fn take_edges(&self) -> Vec<Edge> {
        lock(&self.edges)
            .as_ref()
            .map(|edges| edges.try_iter().collect())
            .unwrap_or_default()
    }

    /// A press for the rig's pages.
    pub(crate) fn press(&self, switch: usize, hold: bool) {
        lock(&self.presses).push((switch, hold));
    }

    /// An action for the rig's pages.
    pub(crate) fn act(&self, action: PerformAction) {
        lock(&self.actions).push(action);
    }
}

impl signal_performance::FootController for Pedal {
    fn take_presses(&self) -> Vec<(usize, bool)> {
        std::mem::take(&mut *lock(&self.presses))
    }
    fn connected(&self) -> Option<String> {
        lock(&self.connected).clone()
    }
    fn take_actions(&self) -> Vec<PerformAction> {
        std::mem::take(&mut *lock(&self.actions))
    }
}

/// Look for the port every [`LOOK_EVERY`], listen while it's there, hand
/// on its edges; stop when no one takes them.
fn listen(wanted: &str, edges: &Sender<Edge>, connected: &Mutex<Option<String>>) {
    let ports = match midi_ports::MidiPorts::new("Signal", midi_ports::Clock::monotonic()) {
        Ok(ports) => ports,
        Err(why) => {
            tracing::warn!(%why, "signal: the pedal can't be heard: MIDI didn't open");
            return;
        }
    };
    let map = PedalMap::default();
    type Heard = (midi_device::PortId, Receiver<(u64, Vec<u8>)>);
    let mut heard: Option<Heard> = None;
    loop {
        let _ = ports.rescan();
        let found = ports
            .listed()
            .ports
            .into_iter()
            .find(|port| port.direction == midi_device::Direction::Input && port.name.to_lowercase().contains(wanted));
        match (&found, &heard) {
            (Some(port), None) => {
                let (to, from) = mpsc::channel();
                if ports.listen(&port.id, to).is_ok() {
                    tracing::info!(port = %port.name, "signal: the pedal is heard");
                    *lock(connected) = Some(port.name.clone());
                    heard = Some((port.id.clone(), from));
                }
            }
            (None, Some((id, _))) => {
                tracing::info!(port = %id.0, "signal: the pedal is gone");
                ports.unlisten(id);
                *lock(connected) = None;
                heard = None;
            }
            _ => {}
        }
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
                    if let Some(edge) = map.edge(&bytes) {
                        tracing::debug!(?edge, "signal: the pedal");
                        if edges.send(edge).is_err() {
                            return;
                        }
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => break,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    heard = None;
                    *lock(connected) = None;
                    break;
                }
            }
        }
    }
}
