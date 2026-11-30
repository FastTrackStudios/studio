//! The parts of today's `signal-rig-host` that start no engine: the rig's
//! styx config folders ([`store`]), footswitch gestures ([`gestures`]), MIDI
//! learn ([`midi_learn`]), mixer levels ([`mixer`]), poison-tolerant locking
//! ([`lock`]) and the rig thread ([`thread`]). Moved as they were. The host
//! itself (`RigProject`, `RigHost`, `engine`, `tempo`) runs on the old daw
//! engine and stays behind, as does the Loro `book` (it stores through the
//! session area's `session-format`).

pub mod gestures;
pub mod lock;
pub mod midi_learn;
pub mod mixer;
pub mod store;
#[cfg(not(target_arch = "wasm32"))]
pub mod thread;

/// Stand-in for the old `midi` crate's `note_name` (the rewrite's `midi`
/// contract has none), copied as it was: MIDI key 60 is `C4`.
pub(crate) mod midi {
    pub const NOTE_NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    pub fn note_name(key: u8) -> String {
        format!(
            "{}{}",
            NOTE_NAMES[usize::from(key % 12)],
            i32::from(key / 12) - 1
        )
    }
}
