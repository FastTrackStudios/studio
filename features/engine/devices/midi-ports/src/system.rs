//! The computer's own MIDI through midir: CoreMIDI, ALSA, WinMM.

use midi_device::MidiDeviceError;
use midir::{Ignore, MidiInput, MidiInputPort, MidiOutput, MidiOutputConnection, MidiOutputPort};

use crate::driver::{Driver, Found, Hear, InputPort, Listing, OpenInput, OpenOutput, OutputPort};
use crate::{driver_error, naming};

pub(crate) struct System;

impl Driver for System {
    /// Our own client's ports (ALSA lists the ones midir makes to connect)
    /// aren't devices and aren't listed.
    fn list(&self, client: &str) -> Result<Listing, MidiDeviceError> {
        let input = MidiInput::new(client).map_err(driver_error)?;
        let output = MidiOutput::new(client).map_err(driver_error)?;
        let names = naming::Names::open()?;
        let named = |handle: String, full: Result<String, midir::PortInfoError>| {
            full.ok()
                .and_then(|full| names.naming(&handle, &full, client))
                .map(|naming| (handle, naming))
        };
        let inputs = input
            .ports()
            .into_iter()
            .filter_map(|port| {
                let (handle, naming) = named(port.id(), input.port_name(&port))?;
                let port: Box<dyn InputPort> = Box::new(In(port));
                Some(Found { handle, naming, port })
            })
            .collect();
        let outputs = output
            .ports()
            .into_iter()
            .filter_map(|port| {
                let (handle, naming) = named(port.id(), output.port_name(&port))?;
                let port: Box<dyn OutputPort> = Box::new(Out(port));
                Some(Found { handle, naming, port })
            })
            .collect();
        Ok(Listing { inputs, outputs })
    }
}

struct In(MidiInputPort);

impl InputPort for In {
    fn open(&self, client: &str, connection: &str, hear: Hear) -> Result<OpenInput, MidiDeviceError> {
        let mut input = MidiInput::new(client).map_err(driver_error)?;
        input.ignore(Ignore::None);
        let open = input
            .connect(&self.0, connection, |_, bytes, hear: &mut Hear| hear(bytes), hear)
            .map_err(driver_error)?;
        Ok(Box::new(open))
    }
}

struct Out(MidiOutputPort);

impl OutputPort for Out {
    fn open(&self, client: &str, connection: &str) -> Result<Box<dyn OpenOutput>, MidiDeviceError> {
        let output = MidiOutput::new(client).map_err(driver_error)?;
        Ok(Box::new(output.connect(&self.0, connection).map_err(driver_error)?))
    }
}

impl OpenOutput for MidiOutputConnection {
    fn send(&mut self, message: &[u8]) -> Result<(), MidiDeviceError> {
        MidiOutputConnection::send(self, message).map_err(driver_error)
    }
}
