//! A computer's MIDI made in a test: devices plugged into it and out of it,
//! with no driver and no hardware, so it runs where there's no sequencer (a
//! CI runner, a container) and on Windows.
//!
//! [`Computer::ports`] gives the real [`MidiPorts`] over it: the ids,
//! settings, slots, queues and stamps are the ones a show runs on, and the
//! audio thread reads a [`Source`]'s messages as it reads a keyboard's.
//! Only midir and the OS are missing.
//!
//! **Nothing waits.** A message has arrived when [`Source::send`] returns,
//! one sent out has reached its [`Destination`], and a port is listed as
//! soon as it's made and gone as soon as it's dropped. With
//! [`Clock::manual`] a test says when each of those happens.
//!
//! Ports are named as ALSA names them, by client and port, so the ids look
//! like a show's on Linux.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use midi_device::MidiDeviceError;

use crate::driver::{Driver, Found, Hear, InputPort, Listing, OpenInput, OpenOutput, OutputPort};
use crate::{Clock, MidiPorts, naming};

/// A computer to plug MIDI devices into. A clone is the same computer.
#[derive(Clone, Default)]
pub struct Computer(Arc<Mutex<Plugged>>);

#[derive(Default)]
struct Plugged {
    /// The last number given to a port or a connection. None is used twice:
    /// a device plugged in again gets a new handle, as from a driver.
    last: u64,
    inputs: Vec<Input>,
    outputs: Vec<Output>,
}

/// Who hears a port, apart from the computer's lock: it's called with that
/// let go, so what it does may send, plug in or unplug (a device that loops
/// back what it hears).
type Hearer = Arc<Mutex<Hear>>;

fn hearer(hear: Hear) -> Hearer {
    Arc::new(Mutex::new(hear))
}

fn tell(hearer: &Hearer, message: &[u8]) {
    (hearer.lock().unwrap_or_else(PoisonError::into_inner))(message);
}

struct Input {
    number: u64,
    naming: naming::Naming,
    /// Who has it open, by connection.
    open: Vec<(u64, Hearer)>,
}

struct Output {
    number: u64,
    naming: naming::Naming,
    hear: Hearer,
}

impl Plugged {
    fn number(&mut self) -> u64 {
        self.last += 1;
        self.last
    }
}

impl Computer {
    pub fn new() -> Computer {
        Computer::default()
    }

    /// The MIDI ports of this computer, as [`MidiPorts::new`] gives the
    /// real one's: a thread sends the audio thread's messages when due.
    pub fn ports(&self, client: &str, clock: Clock) -> Result<MidiPorts, MidiDeviceError> {
        MidiPorts::on(Box::new(self.clone()), client, clock, true)
    }

    /// The same, sending only when [`MidiPorts::send_due`] is called, as
    /// [`MidiPorts::stepped`].
    pub fn stepped(&self, client: &str, clock: Clock) -> Result<MidiPorts, MidiDeviceError> {
        MidiPorts::on(Box::new(self.clone()), client, clock, false)
    }

    /// A device called `client` plugged in, its port `name` an input of the
    /// ports: what it sends, they hear. Dropping it unplugs it.
    pub fn source(&self, client: &str, name: &str) -> Source {
        let mut plugged = self.lock();
        let number = plugged.number();
        plugged.inputs.push(Input {
            number,
            naming: naming::alsa(client, name),
            open: Vec::new(),
        });
        Source {
            computer: self.clone(),
            number,
        }
    }

    /// A device called `client` plugged in, its port `name` an output of
    /// the ports: `hear` is handed what reaches it. Dropping it unplugs it.
    pub fn destination(&self, client: &str, name: &str, hear: impl FnMut(&[u8]) + Send + 'static) -> Destination {
        let mut plugged = self.lock();
        let number = plugged.number();
        plugged.outputs.push(Output {
            number,
            naming: naming::alsa(client, name),
            hear: hearer(Box::new(hear)),
        });
        Destination {
            computer: self.clone(),
            number,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Plugged> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A device that plays into the ports, unplugged when dropped.
pub struct Source {
    computer: Computer,
    number: u64,
}

impl Source {
    /// Send one message: whoever has the port open has heard it when this
    /// returns.
    pub fn send(&mut self, message: &[u8]) {
        let open: Vec<Hearer> = {
            let plugged = self.computer.lock();
            let input = plugged.inputs.iter().find(|input| input.number == self.number);
            input
                .into_iter()
                .flat_map(|input| &input.open)
                .map(|(_, hear)| hear.clone())
                .collect()
        };
        for hear in &open {
            tell(hear, message);
        }
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        // Dropped after the lock: what a connection holds is the ports'.
        let _gone: Vec<Input> = self
            .computer
            .lock()
            .inputs
            .extract_if(.., |input| input.number == self.number)
            .collect();
    }
}

/// A device the ports play to, unplugged when dropped.
pub struct Destination {
    computer: Computer,
    number: u64,
}

impl Drop for Destination {
    fn drop(&mut self) {
        let _gone: Vec<Output> = self
            .computer
            .lock()
            .outputs
            .extract_if(.., |output| output.number == self.number)
            .collect();
    }
}

impl Driver for Computer {
    fn list(&self, _: &str) -> Result<Listing, MidiDeviceError> {
        let plugged = self.lock();
        let port = |number: u64| Port {
            computer: self.clone(),
            number,
        };
        let inputs = plugged
            .inputs
            .iter()
            .map(|input| {
                let port: Box<dyn InputPort> = Box::new(port(input.number));
                Found {
                    handle: input.number.to_string(),
                    naming: input.naming.clone(),
                    port,
                }
            })
            .collect();
        let outputs = plugged
            .outputs
            .iter()
            .map(|output| {
                let port: Box<dyn OutputPort> = Box::new(port(output.number));
                Found {
                    handle: output.number.to_string(),
                    naming: output.naming.clone(),
                    port,
                }
            })
            .collect();
        Ok(Listing { inputs, outputs })
    }
}

fn unplugged() -> MidiDeviceError {
    MidiDeviceError::Driver {
        why: "the port was unplugged".into(),
    }
}

/// A port as a listing gives it, and an output held open.
struct Port {
    computer: Computer,
    number: u64,
}

impl InputPort for Port {
    fn open(&self, _: &str, _: &str, hear: Hear) -> Result<OpenInput, MidiDeviceError> {
        let mut plugged = self.computer.lock();
        let connection = plugged.number();
        let input = plugged
            .inputs
            .iter_mut()
            .find(|input| input.number == self.number)
            .ok_or_else(unplugged)?;
        input.open.push((connection, hearer(hear)));
        Ok(Box::new(Hearing {
            computer: self.computer.clone(),
            connection,
        }))
    }
}

/// An input held open.
struct Hearing {
    computer: Computer,
    connection: u64,
}

impl Drop for Hearing {
    fn drop(&mut self) {
        for input in &mut self.computer.lock().inputs {
            input.open.retain(|(connection, _)| *connection != self.connection);
        }
    }
}

impl OutputPort for Port {
    fn open(&self, _: &str, _: &str) -> Result<Box<dyn OpenOutput>, MidiDeviceError> {
        let there = self.computer.lock().outputs.iter().any(|output| output.number == self.number);
        if there {
            Ok(Box::new(Port {
                computer: self.computer.clone(),
                number: self.number,
            }))
        } else {
            Err(unplugged())
        }
    }
}

impl OpenOutput for Port {
    fn send(&mut self, message: &[u8]) -> Result<(), MidiDeviceError> {
        let hear = {
            let plugged = self.computer.lock();
            let output = plugged.outputs.iter().find(|output| output.number == self.number);
            output.ok_or_else(unplugged)?.hear.clone()
        };
        tell(&hear, message);
        Ok(())
    }
}
