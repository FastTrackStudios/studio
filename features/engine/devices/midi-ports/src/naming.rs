//! What a port is called on each platform: the name it's shown by, and the
//! lasting name its id is made of ([`crate::ids`]).
//!
//! - **ALSA** (Linux): midir names a port `client:port 24:0`, the numbers
//!   the sequencer's address, which changes when a device is plugged in
//!   again. The names are read from the sequencer by that address instead
//!   (never parsed out of midir's string, since client and port names may
//!   hold colons and spaces): shown by its port name (`Keystation 49 MIDI 1`),
//!   lasting by client and port name (`Keystation 49:Keystation 49 MIDI 1`).
//!   Our own client's ports are skipped: on ALSA, every connection midir
//!   opens makes a port in its client, which would be listed as a device.
//! - **CoreMIDI** (macOS) and **WinMM** (Windows): midir's name is the
//!   endpoint's display name, kept whole for both.

use midi_device::MidiDeviceError;

/// A port's names.
#[derive(Clone, Debug, PartialEq)]
pub struct Naming {
    /// What its id is made of: the same whenever the device is plugged in.
    pub lasting: String,
    /// What it's shown by.
    pub shown: String,
}

/// An ALSA port's names, from its client's name and its own.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn alsa(client: &str, port: &str) -> Naming {
    Naming {
        lasting: format!("{client}:{port}"),
        shown: port.to_string(),
    }
}

/// Where ports' names are read from, for one listing.
#[cfg(target_os = "linux")]
pub struct Names(alsa::Seq);

#[cfg(target_os = "linux")]
impl Names {
    pub fn open() -> Result<Names, MidiDeviceError> {
        alsa::Seq::open(None, None, true).map(Names).map_err(super::driver)
    }

    /// The names of the port midir's `handle` (`24:0`) is, unless it's
    /// gone meanwhile or belongs to a client called `own`.
    pub fn naming(&self, handle: &str, _midir_name: &str, own: &str) -> Option<Naming> {
        let (client, port) = handle.split_once(':')?;
        let addr = alsa::seq::Addr {
            client: client.parse().ok()?,
            port: port.parse().ok()?,
        };
        let port = self.0.get_any_port_info(addr).ok()?;
        let client = self.0.get_any_client_info(addr.client).ok()?;
        let client = client.get_name().ok()?;
        if client == own {
            return None;
        }
        Some(alsa(client, port.get_name().ok()?))
    }
}

/// Where ports' names are read from, for one listing.
#[cfg(not(target_os = "linux"))]
pub struct Names;

#[cfg(not(target_os = "linux"))]
impl Names {
    pub fn open() -> Result<Names, MidiDeviceError> {
        Ok(Names)
    }

    /// midir's name, whole.
    pub fn naming(&self, _handle: &str, midir_name: &str, _own: &str) -> Option<Naming> {
        Some(Naming {
            lasting: midir_name.to_string(),
            shown: midir_name.to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_alsa_port_is_shown_by_its_name_and_lasts_by_its_client_s_too() {
        assert_eq!(
            alsa("Keystation 49", "Keystation 49 MIDI 1"),
            Naming {
                lasting: "Keystation 49:Keystation 49 MIDI 1".into(),
                shown: "Keystation 49 MIDI 1".into()
            }
        );
    }
}
