//! What a strip's input field says. Moved from old `daw-ui`
//! (`controls/combo.rs` `record_input_name`, `controls/pan.rs`
//! `RecordInputLabel`), on the `mixer` contract's [`Input`]: no input is
//! `None` now, and REAPER's raw code (`RecordInput::Raw`) is gone (the
//! contract refuses an input it can't name).

use mixer::{Input, ListedPorts, MidiPort};

use crate::Strip;

/// The input's name in the strip's dropdown: `No input`, `Input 3`,
/// `Input 3/4` (a stereo pair), `MIDI 2 ch 10`. Audio channels count from 0; MIDI channels are 1 to 16.
pub fn record_input_name(input: Option<Input>) -> String {
    match input {
        None => "No input".to_string(),
        Some(Input::Audio { channel }) => format!("Input {}", channel + 1),
        Some(Input::Stereo { channel }) => format!("Input {}/{}", channel + 1, channel + 2),
        Some(Input::Midi { device, channel }) => match (device, channel) {
            (Some(mixer::VIRTUAL_KEYBOARD), Some(c)) => format!("Virtual keyboard ch {c}"),
            (Some(mixer::VIRTUAL_KEYBOARD), None) => "Virtual keyboard".to_string(),
            (Some(d), Some(c)) => format!("MIDI {d} ch {c}"),
            (Some(d), None) => format!("MIDI {d}"),
            (None, Some(c)) => format!("MIDI all ch {c}"),
            (None, None) => "MIDI".to_string(),
        },
    }
}

/// [`record_input_name`], a MIDI device by the name of the port the track
/// keeps rather than its number: `Keystation 61`, `Keystation 61 ch 10`.
pub fn input_name(input: Option<Input>, port: Option<&MidiPort>) -> String {
    match (mixer::input_device(input), port, input) {
        (
            Some(_),
            Some(port),
            Some(Input::Midi {
                channel: Some(channel), ..
            }),
        ) => format!("{} ch {channel}", port.called()),
        (Some(_), Some(port), _) => port.called().to_string(),
        _ => record_input_name(input),
    }
}

/// What a strip's input field says: its input ([`input_name`]), and what
/// of its MIDI isn't there, first, where a narrow field still shows it:
/// `Missing: Keystation 61`, `Missing out: Synth · Input 3`.
pub fn input_text(strip: &Strip) -> String {
    let name = input_name(strip.record_input, strip.input_port.as_ref());
    let input = if strip.input_missing { format!("Missing: {name}") } else { name };
    match strip.midi_output.filter(|_| strip.output_missing) {
        Some(output) => {
            let port = strip
                .output_port
                .as_ref()
                .map_or_else(|| format!("MIDI {}", output.device), |port| port.called().to_string());
            format!("Missing out: {port} · {input}")
        }
        None => input,
    }
}

/// `strips`, each told whether its MIDI input and output are among the
/// computer's ports, `listed`; none missing where nobody knows the ports
/// (`None`: a window with no engine, the ports not open yet).
pub fn mark_missing(strips: &mut [Strip], listed: Option<&ListedPorts>) {
    for strip in strips {
        strip.input_missing = listed.is_some_and(|listed| listed.misses_input(strip.record_input, strip.input_port.as_ref()));
        strip.output_missing = listed.is_some_and(|listed| listed.misses_output(strip.midi_output, strip.output_port.as_ref()));
    }
}

/// The input's short label under the pan knob: `in —`, `in 3`, `midi 2/10`.
pub fn record_input_label(input: Option<Input>) -> String {
    match input {
        None => "in —".to_string(),
        Some(Input::Audio { channel }) => format!("in {}", channel + 1),
        Some(Input::Stereo { channel }) => format!("in {}/{}", channel + 1, channel + 2),
        Some(Input::Midi { device, channel }) => {
            let dev = match device {
                Some(mixer::VIRTUAL_KEYBOARD) => "vkb".into(),
                Some(d) => d.to_string(),
                None => "all".into(),
            };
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
        let shown = if name.trim().is_empty() {
            record_input_name(Some(input))
        } else {
            name.clone()
        };
        (shown, Some(input))
    });
    core::iter::once((record_input_name(None), None)).chain(channels).collect()
}

/// The stereo pairs a track's input list offers, from the open channels
/// (`names`, as [`input_choices`]): 1/2, 3/4… as far as both of a pair
/// are open, each with what it's called.
pub fn stereo_choices(names: &[String]) -> Vec<(String, Input)> {
    (0..names.len() / 2)
        .map(|pair| {
            let input = Input::Stereo { channel: 2 * pair as u32 };
            (record_input_name(Some(input)), input)
        })
        .collect()
}
