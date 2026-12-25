//! The foot controller on a desktop: its MIDI port found by name and
//! listened to on a thread of its own (looked for again every couple of
//! seconds, so a pedal that connects late or drops out comes back), each
//! message it sends handed on as a switch's edge (`signal_cues::PedalMap`).
//! What the edges do is the desktop's ([`crate::Desktop`]): the stacks'
//! switches handed to the rig's pages as presses, the step switch moving
//! through the set's sections, whose patches are handed on as actions.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use signal_cues::{Edge, PedalMap};
use signal_performance::PerformAction;

/// How often the ports are looked through for the pedal: more often than a
/// plug takes to go out and in again. One gone and back between two looks
/// has the same name and is no longer heard, and nothing says so.
const LOOK_EVERY: Duration = Duration::from_millis(500);

/// The pedal: its edges as they came, and what the desktop made of them
/// for the rig's pages to take.
pub(crate) struct Pedal {
    edges: Mutex<Option<Receiver<(Instant, Edge)>>>,
    connected: Arc<Mutex<Option<String>>>,
    /// The presses and what the songs' sections play, in the order they
    /// came, each with when it did.
    actions: Mutex<Vec<(PerformAction, Instant)>>,
    /// What the followed show's changes play.
    programmed: Mutex<Vec<PerformAction>>,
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
            actions: Mutex::new(Vec::new()),
            programmed: Mutex::new(Vec::new()),
        }
    }

    /// The edges since the last take, each with when it came.
    pub(crate) fn take_edges(&self) -> Vec<(Instant, Edge)> {
        lock(&self.edges)
            .as_ref()
            .map(|edges| edges.try_iter().collect())
            .unwrap_or_default()
    }

    /// A press for the rig's pages, made at `at`.
    pub(crate) fn press(&self, switch: usize, hold: bool, at: Instant) {
        lock(&self.actions).push((PerformAction::Press { switch, hold }, at));
    }

    /// A followed show's change for the rig's pages.
    pub(crate) fn program(&self, action: PerformAction) {
        lock(&self.programmed).push(action);
    }

    /// An action for the rig's pages.
    pub(crate) fn act(&self, action: PerformAction) {
        lock(&self.actions).push((action, Instant::now()));
    }
}

impl signal_performance::FootController for Pedal {
    fn take_presses(&self) -> Vec<(usize, bool)> {
        Vec::new()
    }
    fn connected(&self) -> Option<String> {
        lock(&self.connected).clone()
    }
    fn take_programmed(&self) -> Vec<PerformAction> {
        std::mem::take(&mut *lock(&self.programmed))
    }
    fn take_actions(&self) -> Vec<PerformAction> {
        self.take_aged().into_iter().map(|(action, _)| action).collect()
    }
    fn take_aged(&self) -> Vec<(PerformAction, Duration)> {
        std::mem::take(&mut *lock(&self.actions))
            .into_iter()
            .map(|(action, at)| (action, at.elapsed()))
            .collect()
    }
}

/// Look for the port every [`LOOK_EVERY`], listen while it's there, hand
/// on its edges; stop when no one takes them.
fn listen(wanted: &str, edges: &Sender<(Instant, Edge)>, connected: &Mutex<Option<String>>) {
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
                if edges.send((Instant::now(), Edge::Lost)).is_err() {
                    return;
                }
            }
            _ => {}
        }
        let until = Instant::now() + LOOK_EVERY;
        loop {
            let left = until.saturating_duration_since(Instant::now());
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
                        if edges.send((Instant::now(), edge)).is_err() {
                            return;
                        }
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => break,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    heard = None;
                    *lock(connected) = None;
                    if edges.send((Instant::now(), Edge::Lost)).is_err() {
                        return;
                    }
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use signal_performance::FootController as _;

    use super::*;

    /// A press just after a section changed the patch is done after it, and
    /// each says how long ago it was.
    #[test]
    fn what_the_pedal_and_the_song_do_is_taken_in_the_order_it_came() {
        let pedal = Pedal::new(None);
        let section = PerformAction::PlayStack {
            stack: signal_performance::StackId("verse".into()),
        };
        pedal.act(section.clone());
        pedal.press(
            2,
            false,
            Instant::now().checked_sub(Duration::from_millis(80)).expect("a time before"),
        );
        assert!(pedal.take_presses().is_empty(), "with the rest");
        let taken = pedal.take_aged();
        let actions: Vec<PerformAction> = taken.iter().map(|(action, _)| action.clone()).collect();
        assert_eq!(actions, [section, PerformAction::Press { switch: 2, hold: false }]);
        assert!(taken[1].1 >= Duration::from_millis(80));
        assert!(pedal.take_aged().is_empty());
    }
}
