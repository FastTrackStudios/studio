//! What a strip's input field says. Moved from old `daw-ui`
//! (`controls/combo.rs` `record_input_name`, `controls/pan.rs`
//! `RecordInputLabel`), on the `mixer` contract's [`Input`]: no input is
//! `None` now, and REAPER's raw code (`RecordInput::Raw`) is gone (the
//! contract refuses an input it can't name).

use mixer::Input;

/// The input's name in the strip's dropdown: `No input`, `Input 3`,
/// `MIDI 2 ch 10`. Audio channels count from 0; MIDI channels are 1 to 16.
pub fn record_input_name(input: Option<Input>) -> String {
    match input {
        None => "No input".to_string(),
        Some(Input::Audio { channel }) => format!("Input {}", channel + 1),
        Some(Input::Midi { device, channel }) => match (device, channel) {
            (Some(d), Some(c)) => format!("MIDI {d} ch {c}"),
            (Some(d), None) => format!("MIDI {d}"),
            (None, Some(c)) => format!("MIDI all ch {c}"),
            (None, None) => "MIDI".to_string(),
        },
    }
}

/// The input's short label under the pan knob: `in —`, `in 3`, `midi 2/10`.
pub fn record_input_label(input: Option<Input>) -> String {
    match input {
        None => "in —".to_string(),
        Some(Input::Audio { channel }) => format!("in {}", channel + 1),
        Some(Input::Midi { device, channel }) => {
            let dev = device.map(|d| d.to_string()).unwrap_or_else(|| "all".into());
            let ch = channel.map(|c| c.to_string()).unwrap_or_else(|| "all".into());
            format!("midi {dev}/{ch}")
        }
    }
}

/// What a track's input list offers, in order: no input, then each of the
/// sound card's open input channels, by the name the card gives it
/// (`Galaxy 32 3`), or `Input 3` when it gives none. `names` are the open
/// channels' names, the first being the engine's input 1.
pub fn input_choices(names: &[String]) -> Vec<(String, Option<Input>)> {
    let channels = names.iter().enumerate().map(|(channel, name)| {
        let input = Input::Audio { channel: channel as u32 };
        let shown = if name.trim().is_empty() { record_input_name(Some(input)) } else { name.clone() };
        (shown, Some(input))
    });
    core::iter::once((record_input_name(None), None)).chain(channels).collect()
}
