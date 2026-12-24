//! The MIDI keyboards plugged into this computer, heard for note input: a
//! thread of its own listens to every input port, and looks again every
//! [`LOOK_EVERY`] for one plugged in later. Nothing is ever sent out, and
//! what goes wrong is only logged, once.

use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use keyflow_pages::keyboard_in::MidiKeys;
use midi_device::{Direction, PortId, PortInfo};
use midi_ports::{Clock, MidiPorts};

/// How often a keyboard plugged in or out is looked for.
const LOOK_EVERY: Duration = Duration::from_secs(2);

/// "All notes off": told the window when a keyboard is unplugged, whose
/// keys held then are never let go.
const ALL_NOTES_OFF: [u8; 3] = [0xb0, 123, 0];

/// What every MIDI keyboard plays, from now on; silent on a computer with
/// no MIDI.
#[must_use]
pub fn keyboards() -> MidiKeys {
    let (to, played) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("keyflow-keyboards".into())
        .spawn(move || listen(&to));
    if let Err(why) = spawned {
        tracing::warn!(%why, "keyflow: the MIDI keyboards' thread didn't start");
    }
    MidiKeys(Rc::new(played))
}

/// Every input port heard and passed on to the window, until it's gone.
fn listen(window: &Sender<Vec<u8>>) {
    // Stepped, and never stepped: no thread to send messages, as none are.
    let ports = match MidiPorts::stepped("Keyflow", Clock::monotonic()) {
        Ok(ports) => ports,
        Err(why) => {
            tracing::warn!(%why, "keyflow: no MIDI keyboard can be heard: MIDI didn't open");
            return;
        }
    };
    let (heard, messages) = mpsc::channel();
    let mut keyboards = Keyboards {
        ports,
        heard,
        known: BTreeSet::new(),
        failed: false,
    };
    loop {
        let unplugged = keyboards.look();
        if unplugged && window.send(ALL_NOTES_OFF.to_vec()).is_err() {
            return;
        }
        if !pass_on(&messages, window) {
            return;
        }
    }
}

/// What's heard until the next look sent to the window; false once it's gone.
fn pass_on(messages: &Receiver<(u64, Vec<u8>)>, window: &Sender<Vec<u8>>) -> bool {
    let until = Instant::now() + LOOK_EVERY;
    while let Ok((_, message)) = messages.recv_timeout(until.saturating_duration_since(Instant::now())) {
        if window.send(message).is_err() {
            return false;
        }
        // Someone playing without a pause: still time to look.
        if Instant::now() >= until {
            break;
        }
    }
    true
}

/// The input ports, and those listened to.
struct Keyboards {
    ports: MidiPorts,
    heard: Sender<(u64, Vec<u8>)>,
    /// The ports plugged in at the last look: each is opened once, and one
    /// that didn't open isn't tried again until it's plugged in again.
    known: BTreeSet<PortId>,
    /// The ports couldn't be listed, and it's been said.
    failed: bool,
}

impl Keyboards {
    /// Those plugged in since the last look listened to, those gone let go.
    /// Whether any went.
    fn look(&mut self) -> bool {
        if let Err(why) = self.ports.rescan() {
            if !self.failed {
                tracing::warn!(%why, "keyflow: the MIDI ports couldn't be listed");
            }
            self.failed = true;
            return false;
        }
        self.failed = false;
        let here = self.inputs();
        let gone: Vec<PortId> = self
            .known
            .iter()
            .filter(|id| here.iter().all(|port| port.id != **id))
            .cloned()
            .collect();
        for id in &gone {
            self.ports.unlisten(id);
            self.known.remove(id);
        }
        for port in here {
            self.open(&port);
        }
        !gone.is_empty()
    }

    /// The input ports of the devices plugged in.
    fn inputs(&self) -> Vec<PortInfo> {
        let mut ports = self.ports.listed().ports;
        ports.retain(|port| port.direction == Direction::Input && !port.is_virtual_keyboard());
        ports
    }

    /// `port` listened to, unless it was tried already.
    fn open(&mut self, port: &PortInfo) {
        if !self.known.insert(port.id.clone()) {
            return;
        }
        match self.ports.listen(&port.id, self.heard.clone()) {
            Ok(()) => tracing::info!(keyflow.keyboard = %port.name, "keyflow: a MIDI input is heard"),
            Err(why) => tracing::warn!(keyflow.keyboard = %port.name, %why, "keyflow: a MIDI input can't be heard"),
        }
    }
}
