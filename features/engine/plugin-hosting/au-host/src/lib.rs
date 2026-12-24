//! Hosting Audio Units (macOS): [`AuHost`] does `plugin_host::PluginHost`'s
//! job for the `au:` format, through AudioToolbox, on the `objc2` bindings
//! (MIT; the AudioToolbox, CoreAudio types and CoreFoundation crates are
//! Zlib OR Apache-2.0 OR MIT). Only an assembly depends on it; off macOS
//! it's empty.
//!
//! - **Finding plug-ins.** AudioToolbox's component list: effects
//!   (`aufx`), instruments (`aumu`) and MIDI-controlled effects (`aumf`),
//!   AUv2 and AUv3 alike (a v3 one is made out of process by the system).
//!   Each is `au:<type>.<subtype>.<manufacturer>`, its four-character codes.
//! - **An instance** is a component instance: stereo 32-bit float, not
//!   interleaved, on its main input and output; its longest block; an input
//!   callback (an effect's sound) and the host callbacks (beat and tempo,
//!   musical time, transport) answering from the song position of the call
//!   being rendered ([`audio`]).
//! - **Parameters** in the AU's own units and range, the global scope's.
//!   What its own UI does to them (a gesture's begin and end, each value)
//!   reaches the host through an event listener ([`listener`]): its
//!   `changes`.
//!   **State** is its class info, as a binary property list. **Latency**
//!   and **tail** from its properties, in frames.
//! - **Editors** (`Setup::editors`): the view an AU offers, its Cocoa view,
//!   shown in a window made on the main loop (`Setup::shown`, the sandbox
//!   child's on macOS; [`editor`]). An AU with no view, or a host with no
//!   windows, gives its parameters for the host to draw. AUv3 views
//!   (`requestViewController`) are not yet shown.
//! - **Not yet:** a component's bundle path (AudioToolbox doesn't say it, so
//!   reloading by path refuses), MIDI out, and side-chain inputs.

#[cfg(target_os = "macos")]
mod audio;
#[cfg(target_os = "macos")]
mod editor;
#[cfg(target_os = "macos")]
mod listener;
#[cfg(target_os = "macos")]
mod mac;

#[cfg(target_os = "macos")]
pub use crate::{audio::AuProcessor, mac::AuHost};

use std::sync::Arc;

use plugin_host::{EditorWindows, MainLoop};

/// How the host is set up (by the assembly).
#[derive(Debug, Clone, Default)]
pub struct Setup {
    /// Whether plug-ins' editors are opened.
    pub editors: bool,
    /// Where their views are shown; with none, an editor is its parameters.
    pub shown: Option<Shown>,
}

/// Windows on the process's main loop, where an AU's view is made and
/// shown (AppKit's views live on the main thread only).
#[derive(Clone)]
pub struct Shown {
    pub windows: Arc<dyn EditorWindows>,
    pub main_loop: Arc<dyn MainLoop>,
}

impl std::fmt::Debug for Shown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Shown")
    }
}

/// An AU's id text from its three four-character codes:
/// `aufx.dely.appl`.
#[must_use]
pub fn id_text(kind: u32, subtype: u32, manufacturer: u32) -> String {
    [kind, subtype, manufacturer].map(four_chars).join(".")
}

/// The three codes an id text names, if it's three four-character words.
#[must_use]
pub fn codes_of(text: &str) -> Option<(u32, u32, u32)> {
    let mut parts = text.split('.');
    let mut code = || -> Option<u32> {
        let bytes: [u8; 4] = parts.next()?.as_bytes().try_into().ok()?;
        Some(u32::from_be_bytes(bytes))
    };
    let codes = (code()?, code()?, code()?);
    parts.next().is_none().then_some(codes)
}

fn four_chars(code: u32) -> String {
    code.to_be_bytes()
        .iter()
        .map(|byte| {
            if byte.is_ascii_graphic() || *byte == b' ' {
                *byte as char
            } else {
                '?'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    mod apple;

    use super::*;

    #[test]
    fn an_id_is_its_three_codes_and_reads_back() {
        let id = id_text(0x6175_6678, 0x6465_6c79, 0x6170_706c);
        assert_eq!(id, "aufx.dely.appl");
        assert_eq!(codes_of(&id), Some((0x6175_6678, 0x6465_6c79, 0x6170_706c)));
        assert_eq!(codes_of("aufx.dely"), None);
        assert_eq!(codes_of("aufx.dely.appl.more"), None);
        assert_eq!(codes_of("aufx.de.appl"), None);
    }
}
