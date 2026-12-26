//! The MIDI foot controller, heard through the engine's own MIDI ports:
//! its port found by name (the setup's [`Controller::port`]), listened to
//! on the control side, each message its bindings answer
//! ([`Controller::pressed`], the contract's rule) handed on as a press of
//! a footswitch. Looked for again every couple of seconds, so a
//! controller plugged in late (or again, after a cable is knocked) is
//! heard without a restart. Moved here from `signal-performance`.

use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, Sender},
};
use std::time::{Duration, Instant};

use midi_device::PortId;
use signal_performance::{PerformAction, setup::Controller};

/// How often the ports are looked through for the controller.
const LOOK_EVERY: Duration = Duration::from_secs(2);

/// How often it's asked whether it's still wanted.
const DONE_EVERY: Duration = Duration::from_millis(100);

/// A footswitch pressed: its place (0..5) and whether on the hold row.
pub type Press = (usize, bool);

/// The controller being listened for.
pub(crate) struct Footswitch {
    /// The presses, in the order they came, each with when it did.
    presses: Mutex<Receiver<(Instant, Press)>>,
    /// The port it's heard on, while it is.
    connected: Arc<Mutex<Option<String>>>,
    /// Said when it's let go of: the thread gives the port up.
    done: Arc<AtomicBool>,
}

impl Drop for Footswitch {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Release);
    }
}

impl signal_performance::FootController for Footswitch {
    fn take_presses(&self) -> Vec<(usize, bool)> {
        let presses = self.presses.lock().unwrap_or_else(PoisonError::into_inner);
        presses.try_iter().map(|(_, press)| press).collect()
    }

    /// Each as long ago as the foot was: a tempo tapped is as steady as it,
    /// not as the window that looks.
    fn take_aged(&self) -> Vec<(PerformAction, Duration)> {
        let presses = self.presses.lock().unwrap_or_else(PoisonError::into_inner);
        presses
            .try_iter()
            .map(|(at, (switch, hold))| (PerformAction::Press { switch, hold }, at.elapsed()))
            .collect()
    }

    fn connected(&self) -> Option<String> {
        self.connected.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// Listen for `controller` from now on through `ports`, on a thread of its
/// own (it stops when the [`Footswitch`] is let go of). `None`: the
/// thread wouldn't start.
pub(crate) fn listen(ports: Arc<midi_ports::MidiPorts>, controller: Controller) -> Option<Footswitch> {
    let (pressed, presses) = mpsc::channel();
    let connected = Arc::new(Mutex::new(None));
    let shown = connected.clone();
    let done = Arc::new(AtomicBool::new(false));
    let stop = done.clone();
    std::thread::Builder::new()
        .name("footswitch".into())
        .spawn(move || look(&ports, &controller, &pressed, &shown, &stop))
        .ok()?;
    Some(Footswitch {
        presses: Mutex::new(presses),
        connected,
        done,
    })
}

/// Look for the controller's port every [`LOOK_EVERY`]; listen while it's
/// there; forget it when it's gone.
fn look(
    ports: &midi_ports::MidiPorts,
    controller: &Controller,
    pressed: &Sender<(Instant, Press)>,
    connected: &Mutex<Option<String>>,
    done: &AtomicBool,
) {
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
        let until = Instant::now() + LOOK_EVERY;
        loop {
            if done.load(Ordering::Acquire) {
                // Let go of: the port is the next listener's, who may have it
                // already (then what's heard here has ended).
                if let Some((id, from)) = &heard
                    && !matches!(from.try_recv(), Err(mpsc::TryRecvError::Disconnected))
                {
                    ports.unlisten(id);
                }
                return;
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let Some((_, from)) = &heard else {
                std::thread::sleep(left.min(DONE_EVERY));
                continue;
            };
            match from.recv_timeout(left.min(DONE_EVERY)) {
                Ok((_, bytes)) => {
                    if let Some(press) = controller.pressed(controller.channel, &bytes)
                        && pressed.send((Instant::now(), press)).is_err()
                    {
                        // No one's listening for presses: the app is closing.
                        return;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    // Another took the port: looked for again at the next
                    // look, not at once.
                    heard = None;
                    *connected.lock().unwrap_or_else(PoisonError::into_inner) = None;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use midi_ports::{Clock, fake::Computer};
    use signal_performance::{
        FootController,
        setup::{Binding, Trigger},
    };

    use super::*;

    fn until(what: &str, mut now: impl FnMut() -> bool) {
        let started = Instant::now();
        while !now() {
            assert!(started.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::yield_now();
        }
    }

    /// Unload, Load: the first listener gives the port up without a press,
    /// and the second hears the next one.
    #[test]
    fn a_listener_let_go_of_leaves_the_port_to_the_next() {
        let computer = Computer::new();
        let mut pedal = computer.source("Pedal", "Pedal");
        let ports = Arc::new(computer.ports("Studio", Clock::monotonic()).expect("ports"));
        let controller = Controller {
            port: "Pedal".into(),
            channel: 0,
            bindings: vec![Binding {
                trigger: Trigger::ControlChange { cc: 80, any: false },
                switch: 2,
                hold: false,
            }],
        };
        let first = listen(ports.clone(), controller.clone()).expect("a thread");
        until("the first hears it", || first.connected().is_some());
        drop(first);
        until("its thread ends", || Arc::strong_count(&ports) == 1);
        let second = listen(ports.clone(), controller).expect("a thread");
        until("the second hears it", || second.connected().is_some());
        pedal.send(&[0xb0, 80, 127]);
        let mut presses = Vec::new();
        until("the press", || {
            presses.extend(second.take_presses());
            !presses.is_empty()
        });
        assert_eq!(presses, [(2, false)]);
        // Looked at late: how long ago it was is said.
        pedal.send(&[0xb0, 80, 127]);
        let sent = Instant::now();
        until("a while", || sent.elapsed() > Duration::from_millis(300));
        let aged = second.take_aged();
        let [(PerformAction::Press { switch: 2, hold: false }, ago)] = aged[..] else {
            panic!("{aged:?}");
        };
        assert!(ago > Duration::from_millis(50), "{ago:?}");
    }
}
