//! The messages between Studio and the viewer: one JSON object a line on
//! the Unix socket Studio listens on.
//!
//! Studio says the panel's size, the pointer and the keys in it, and which
//! frames it is done with. The viewer says it's ready (and where it hears
//! sACN), where its frames are, and each new frame. Lines, not datagrams:
//! a message is small (the frames are in [`crate::ring`]), and a line is
//! what a person reads in a log when the two disagree.

use serde::{Deserialize, Serialize};

/// The protocol's version; Studio refuses a viewer with another.
pub const VERSION: u32 = 1;

/// The argument `stage-viz` takes the socket's path with.
pub const EMBED_FLAG: &str = "--embed";

/// Which button a pointer event is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    Primary,
    Secondary,
    Middle,
}

/// What a pointer did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Down,
    Move,
    Up,
}

/// From Studio to the viewer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "say", rename_all = "snake_case")]
pub enum ToViewer {
    /// The panel's size in physical pixels: what the viewer renders at.
    Size { width: u32, height: u32 },
    /// The pointer in the panel, in its CSS pixels from the top left.
    Pointer { phase: Phase, x: f32, y: f32, button: Button, shift: bool },
    /// The wheel over the panel: negative comes closer.
    Wheel { dy: f32, shift: bool },
    /// A key in the panel, by its name (`"1"`, `"Shift"`); `save` when a
    /// modifier that saves a view was held (Alt, Ctrl or the platform key).
    Key { key: String, down: bool, save: bool },
    /// Studio is done with `slot` of buffers `buffers`: draw into it again.
    Release { buffers: u64, slot: u8 },
}

/// From the viewer to Studio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "say", rename_all = "snake_case")]
pub enum ToStudio {
    /// Connected, the venue loaded, and listening for sACN on
    /// `127.0.0.1:sacn_port` (a port the viewer bound, so always free).
    Ready { version: u32, sacn_port: u16 },
    /// A new set of buffers: the shared-memory object `name`, `slots`
    /// frames of `height` rows `stride` bytes apart, RGBA, 8 bits a
    /// channel, sRGB. Every earlier set is gone.
    Buffers { id: u64, name: String, width: u32, height: u32, stride: u32, slots: u8 },
    /// A picture in `slot` of buffers `buffers`, Studio's until it sends
    /// [`ToViewer::Release`]. `render_us`: from the frame's start to its
    /// pixels being in the slot.
    Frame { buffers: u64, slot: u8, seq: u64, render_us: u32 },
    /// The viewer can't go on, and why (it exits after saying so).
    Failed { why: String },
}

/// A message as its line, newline included.
pub fn line<T: Serialize>(message: &T) -> String {
    // A message of strings and numbers always serialises.
    let mut text = serde_json::to_string(message).unwrap_or_default();
    text.push('\n');
    text
}

/// A line as a message.
///
/// # Errors
/// The line isn't one of `T`'s messages.
pub fn read<'a, T: Deserialize<'a>>(line: &'a str) -> Result<T, String> {
    serde_json::from_str(line.trim_end()).map_err(|why| format!("not a stage-link message ({why}): {}", line.trim_end()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_message_reads_back_as_itself() {
        let to_viewer = [
            ToViewer::Size { width: 1280, height: 720 },
            ToViewer::Pointer { phase: Phase::Move, x: 10.5, y: 3.0, button: Button::Secondary, shift: true },
            ToViewer::Wheel { dy: -120.0, shift: false },
            ToViewer::Key { key: "3".into(), down: true, save: false },
            ToViewer::Release { buffers: 2, slot: 1 },
        ];
        for message in to_viewer {
            assert_eq!(read::<ToViewer>(&line(&message)).unwrap(), message);
        }
        let to_studio = [
            ToStudio::Ready { version: VERSION, sacn_port: 50_123 },
            ToStudio::Buffers { id: 1, name: "/svz1.0".into(), width: 4, height: 2, stride: 16, slots: 3 },
            ToStudio::Frame { buffers: 1, slot: 2, seq: 99, render_us: 8_000 },
            ToStudio::Failed { why: "no venue".into() },
        ];
        for message in to_studio {
            assert_eq!(read::<ToStudio>(&line(&message)).unwrap(), message);
        }
    }

    #[test]
    fn a_line_that_isnt_a_message_says_so() {
        assert!(read::<ToStudio>("{\"say\":\"hello\"}").unwrap_err().contains("not a stage-link message"));
        assert!(line(&ToViewer::Size { width: 1, height: 1 }).ends_with('\n'), "one line each");
    }
}
