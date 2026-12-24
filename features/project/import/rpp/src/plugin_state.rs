//! A plug-in's own saved state, out of the chunk REAPER wrote it in.
//!
//! REAPER keeps a plug-in's state inside its FX block as base64 lines.
//! Each line is a whole number of base64 quanta (REAPER breaks every
//! segment at a fixed width and pads its last line), so the lines decode
//! one by one and their bytes, joined, are what REAPER wrote:
//!
//! - **VST2 and VST3** (`<VST …>`): a header, then the plug-in's bytes,
//!   then REAPER's trailer (the program name). The header (`0xfeed5eee`
//!   or `0xfeed5eef`): the plug-in's id (4 bytes), the magic (4), the
//!   input count `n` (4) and `n` pin masks (8 each), the output count `m`
//!   (4) and `m` masks (8 each), the size of the plug-in's bytes (4), and
//!   8 bytes more. A VST3's bytes are its component's state and its
//!   controller's, each after a length (4 bytes) and 4 bytes more:
//!   `[len][?][component][len][?][controller]`.
//! - **CLAP** (`<CLAP …>`): the plug-in's stream, in a `<STATE …>` block
//!   of its own.
//!
//! Settled by the Coco mix (REAPER 7.86, macOS): every VST3 in it (Pro-Q 4,
//! Pro-C 3, Valhalla Room and others: 4 inputs or 2) reads so to the last
//! byte, the controller's state ending exactly where the size says.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;

use crate::types::fx_chain::{FxPlugin, PluginType};

/// The magic of a VST block's header: with, and without, a preset bank.
const MAGICS: [u32; 2] = [0xfeed_5eee, 0xfeed_5eef];

/// The pins REAPER's pin connector names on a plug-in ([`FxPlugin::pin_maps`]):
/// for each, (pin, channel mask), bit `c` being track channel `c + 1`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PinMaps {
    pub inputs: Vec<(u32, u64)>,
    pub outputs: Vec<(u32, u64)>,
}

/// A plug-in's saved state, as its own format has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SavedState {
    /// A VST3's component state and controller state.
    Vst3 { component: Vec<u8>, controller: Vec<u8> },
    /// A VST2's chunk.
    Vst2(Vec<u8>),
    /// A CLAP's stream.
    Clap(Vec<u8>),
    /// A JS effect's slider line (its values, `-` for a slider it lacks)
    /// and what its `@serialize` wrote (the `<JS_SER` block after it).
    Js { sliders: String, serialized: Vec<u8> },
}

impl FxPlugin {
    /// Its state, as the plug-in saved it; `None` when it has none, or
    /// what's there isn't what REAPER writes.
    pub fn saved_state(&self) -> Option<SavedState> {
        let lines = self.block_lines();
        match self.plugin_type {
            PluginType::Vst3 => {
                let (component, controller) = vst3_parts(&vst_payload(&lines)?)?;
                Some(SavedState::Vst3 { component, controller })
            }
            PluginType::Vst => vst_payload(&lines).map(SavedState::Vst2),
            PluginType::Clap => clap_stream(&lines).map(SavedState::Clap),
            PluginType::Js => {
                let sliders = self.state_data.first()?.trim().to_string();
                let serialized = decode_lines(self.js_serialized.iter().map(String::as_str))?;
                Some(SavedState::Js { sliders, serialized })
            }
            _ => None,
        }
    }

    /// A VST3's class id, as REAPER's header names it (`…{ED57BD72…}`):
    /// 32 hex digits, upper case, in the order VST3's `FUID` prints them.
    pub fn vst3_class_id(&self) -> Option<String> {
        if self.plugin_type != PluginType::Vst3 {
            return None;
        }
        let tail = &self.header_extra.as_ref()?.tail;
        let inside = tail.split_once('{')?.1.split_once('}')?.0;
        (inside.len() == 32 && inside.chars().all(|c| c.is_ascii_hexdigit())).then(|| inside.to_ascii_uppercase())
    }

    /// Its input pins' maps, as REAPER's header has them: for each of the
    /// plug-in's inputs, the track channels (bit `c`, channel `c + 1`) it
    /// hears. `None` for a format with no such header (a CLAP, a JS).
    pub fn input_pins(&self) -> Option<Vec<u64>> {
        if !matches!(self.plugin_type, PluginType::Vst3 | PluginType::Vst) {
            return None;
        }
        let bytes = vst_header(&self.block_lines())?;
        let inputs = u32_at(&bytes, 8)? as usize;
        (0..inputs).map(|pin| u64_at(&bytes, 12 + 8 * pin)).collect()
    }

    /// Its output pins' maps, as its VST header has them (the track channels
    /// each writes); `None` for a format with no such header.
    pub fn output_pins(&self) -> Option<Vec<u64>> {
        if !matches!(self.plugin_type, PluginType::Vst3 | PluginType::Vst) {
            return None;
        }
        let bytes = vst_header(&self.block_lines())?;
        let inputs = u32_at(&bytes, 8)? as usize;
        let at = 12 + 8 * inputs;
        let outputs = u32_at(&bytes, at)? as usize;
        (0..outputs).map(|pin| u64_at(&bytes, at + 4 + 8 * pin)).collect()
    }

    /// Its pins REAPER's pin connector names, inputs and outputs, as
    /// (pin, channel mask): a VST's header names every pin; a CLAP's
    /// `<IN_PINS` and `<OUT_PINS` blocks name the pins it moved off their
    /// own channel (`PIN 4 2 3`: pin 4 on channels 3 and 4; `PIN 2`: on
    /// none). `None` for a plug-in whose pins REAPER keeps where they are.
    pub fn pin_maps(&self) -> Option<PinMaps> {
        let numbered = |pins: Vec<u64>| {
            pins.into_iter()
                .enumerate()
                .map(|(pin, mask)| (pin as u32, mask))
                .collect::<Vec<_>>()
        };
        if let (Some(inputs), Some(outputs)) = (self.input_pins(), self.output_pins()) {
            return Some(PinMaps {
                inputs: numbered(inputs),
                outputs: numbered(outputs),
            });
        }
        if self.plugin_type != PluginType::Clap {
            return None;
        }
        let block = |name: &str| -> Vec<(u32, u64)> {
            let mut lines = self.state_data.iter().map(|line| line.trim());
            if !lines.any(|line| line == name) {
                return Vec::new();
            }
            lines
                .take_while(|line| *line != ">")
                .filter_map(|line| {
                    let mut fields = line.split_whitespace();
                    (fields.next() == Some("PIN")).then_some(())?;
                    let pin = fields.next()?.parse::<u32>().ok()?;
                    let mask = fields
                        .filter_map(|channel| channel.parse::<u32>().ok())
                        .filter(|channel| *channel < 64)
                        .fold(0u64, |mask, channel| mask | 1 << channel);
                    Some((pin, mask))
                })
                .collect()
        };
        let (inputs, outputs) = (block("<IN_PINS"), block("<OUT_PINS"));
        (!inputs.is_empty() || !outputs.is_empty()).then_some(PinMaps { inputs, outputs })
    }

    /// The lines inside its block, its header and its closing `>` left out.
    pub(crate) fn block_lines(&self) -> Vec<&str> {
        if self.raw_block.is_empty() {
            return self.state_data.iter().map(|line| line.trim()).collect();
        }
        let mut lines: Vec<&str> = self.raw_block.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
        if lines.first().is_some_and(|line| line.starts_with('<')) {
            lines.remove(0);
        }
        if lines.last() == Some(&">") {
            lines.pop();
        }
        lines
    }
}

/// `lines` decoded one by one and joined; `None` when one isn't base64.
fn decode_lines<'a>(lines: impl IntoIterator<Item = &'a str>) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    for line in lines {
        bytes.extend(B64.decode(line).ok()?);
    }
    Some(bytes)
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

/// A VST block's bytes, header first: its first run of lines (what
/// follows them, a PRESETNAME or nothing, isn't base64), `None` without
/// REAPER's magic.
fn vst_header(lines: &[&str]) -> Option<Vec<u8>> {
    let base64: Vec<&str> = lines
        .iter()
        .copied()
        .take_while(|line| !line.contains(' ') && !line.starts_with('<'))
        .collect();
    let bytes = decode_lines(base64)?;
    MAGICS.contains(&u32_at(&bytes, 4)?).then_some(bytes)
}

/// The plug-in's own bytes in a VST block's lines: past REAPER's header,
/// as many as it says.
fn vst_payload(lines: &[&str]) -> Option<Vec<u8>> {
    let bytes = vst_header(lines)?;
    let inputs = u32_at(&bytes, 8)? as usize;
    let outputs_at = 12 + 8 * inputs;
    let outputs = u32_at(&bytes, outputs_at)? as usize;
    let size_at = outputs_at + 4 + 8 * outputs;
    let size = u32_at(&bytes, size_at)? as usize;
    let start = size_at + 12;
    bytes.get(start..start + size).map(<[u8]>::to_vec)
}

/// A VST3's payload as its component's and its controller's states.
fn vst3_parts(payload: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let component_size = u32_at(payload, 0)? as usize;
    let component = payload.get(8..8 + component_size)?;
    let rest = &payload[8 + component_size..];
    let controller_size = u32_at(rest, 0)? as usize;
    let controller = rest.get(8..8 + controller_size)?;
    (rest.len() == 8 + controller_size).then(|| (component.to_vec(), controller.to_vec()))
}

/// A CLAP block's stream: the lines of its `<STATE` block.
fn clap_stream(lines: &[&str]) -> Option<Vec<u8>> {
    let start = lines.iter().position(|line| line.starts_with("<STATE"))? + 1;
    let length = lines[start..].iter().position(|line| *line == ">")?;
    decode_lines(lines[start..start + length].iter().copied())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::fx_chain::{FxChain, FxChainNode};

    /// A REAPER VST3 block around `component` and `controller`, `inputs`
    /// and `outputs` pins (pin `n` on channel `n`, REAPER's default), lines of `width` base64 characters, each
    /// segment encoded on its own as REAPER does.
    fn vst3_block(component: &[u8], controller: &[u8], inputs: u32, outputs: u32, width: usize) -> String {
        let mut payload = Vec::new();
        for part in [component, controller] {
            payload.extend((part.len() as u32).to_le_bytes());
            payload.extend([u8::from(part == component), 0, 0, 0]);
            payload.extend(part);
        }
        let mut header = Vec::new();
        header.extend(0x37b3_ed96u32.to_le_bytes());
        header.extend(0xfeed_5eeeu32.to_le_bytes());
        header.extend(inputs.to_le_bytes());
        header.extend((0..inputs).flat_map(|pin| (1u64 << pin).to_le_bytes()));
        header.extend(outputs.to_le_bytes());
        header.extend((0..outputs).flat_map(|pin| (1u64 << pin).to_le_bytes()));
        header.extend((payload.len() as u32).to_le_bytes());
        header.extend([1, 0, 0, 0, 0, 0, 16, 0]);
        let mut lines = Vec::new();
        for segment in [header, payload, vec![0u8; 6]] {
            let text = B64.encode(segment);
            lines.extend(
                text.as_bytes()
                    .chunks(width)
                    .map(|chunk| String::from_utf8(chunk.to_vec()).unwrap()),
            );
        }
        format!(
            "<FXCHAIN\n<VST \"VST3: Pro-Q 4 (FabFilter)\" \"FabFilter Pro-Q 4.vst3\" 0 \"\" 934538646{{ED57BD725C60467EA64DD2F400758B6F}} \"\"\n{}\n>\nFXID {{X}}\n>",
            lines.join("\n")
        )
    }

    fn plugin(text: &str) -> FxPlugin {
        match FxChain::parse(text).unwrap().nodes.remove(0) {
            FxChainNode::Plugin(plugin) => plugin,
            FxChainNode::Container(_) => panic!("a plugin"),
        }
    }

    /// REAPER 7 saving two of its own JS effects that serialize
    /// (`dynamics/general_dynamics`, `midi/sequencer_baby` at 3 bars):
    /// each `<JS` block's slider line, then a `<JS_SER` block beside it,
    /// the `@serialize` bytes in base64 (32-bit floats, little-endian).
    const SERIALIZED: &str = include_str!("../tests/fixtures/js-serialize.RPP");

    fn js_states(chain: &FxChain) -> Vec<SavedState> {
        chain
            .nodes
            .iter()
            .filter_map(|node| match node {
                FxChainNode::Plugin(plugin) => plugin.saved_state(),
                FxChainNode::Container(_) => None,
            })
            .collect()
    }

    #[test]
    fn a_js_effects_sliders_and_serialized_data_come_out_as_reaper_wrote_them() {
        let project = crate::io::parse_project_text(SERIALIZED).expect("REAPER's file");
        let chain = project.tracks[0].fx_chain.as_ref().expect("its chain");
        let states = js_states(chain);
        let [
            SavedState::Js {
                sliders: dynamics,
                serialized: curve,
            },
            SavedState::Js {
                sliders: sequencer,
                serialized: steps,
            },
        ] = &states[..]
        else {
            panic!("two JS states: {states:?}");
        };
        assert!(dynamics.starts_with("0 0 0 0 5 250 - - - 0 0 0 -150 - "), "{dynamics}");
        assert!(sequencer.starts_with("3 60 - "), "{sequencer}");
        assert_eq!((curve.len(), steps.len()), (1012, 1024));
        let float = |bytes: &[u8], at: usize| f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        assert_eq!((float(curve, 0), float(curve, 1008)), (250.0, -108.0));

        // Written again, read again: the same state.
        let mut written = String::new();
        crate::RppSerialize::write_rpp(chain, &mut written, "");
        assert_eq!(js_states(&FxChain::parse(&written).expect("its own text")), states);
    }

    #[test]
    fn a_vst3s_component_and_controller_come_out_byte_for_byte() {
        let component: Vec<u8> = (0..=255u8).cycle().take(2424).collect();
        let controller: Vec<u8> = b"FQ4p".iter().copied().cycle().take(319).collect();
        for (inputs, outputs) in [(4, 2), (2, 2)] {
            let found = plugin(&vst3_block(&component, &controller, inputs, outputs, 128));
            assert_eq!(
                found.saved_state(),
                Some(SavedState::Vst3 {
                    component: component.clone(),
                    controller: controller.clone()
                })
            );
        }
    }

    #[test]
    fn a_vst3s_input_pins_are_the_channels_each_hears() {
        let found = plugin(&vst3_block(b"state", b"", 4, 2, 128));
        assert_eq!(found.input_pins(), Some(vec![1, 2, 4, 8]));
        assert_eq!(plugin(&vst3_block(b"state", b"", 2, 2, 128)).input_pins(), Some(vec![1, 2]));
    }

    #[test]
    fn a_vst3_with_no_controller_state_has_an_empty_one() {
        let found = plugin(&vst3_block(b"VstW state", b"", 2, 2, 128));
        assert_eq!(
            found.saved_state(),
            Some(SavedState::Vst3 {
                component: b"VstW state".to_vec(),
                controller: Vec::new()
            })
        );
    }

    #[test]
    fn a_vst3s_class_id_is_read_from_its_header() {
        let found = plugin(&vst3_block(b"x", b"", 2, 2, 128));
        assert_eq!(found.vst3_class_id().as_deref(), Some("ED57BD725C60467EA64DD2F400758B6F"));
    }

    #[test]
    fn a_header_without_reapers_magic_is_no_state() {
        let text = "<FXCHAIN\n<VST \"VST3: X\" x.vst3 0 \"\" 1{ED57BD725C60467EA64DD2F400758B6F} \"\"\nAAAAAAAAAAAAAAAA\n>\n>";
        assert_eq!(plugin(text).saved_state(), None);
    }

    #[test]
    fn a_claps_stream_is_its_state_blocks_bytes() {
        let stream: Vec<u8> = b"FFBS".iter().copied().chain(0..200u8).collect();
        let lines: Vec<String> = B64
            .encode(&stream)
            .as_bytes()
            .chunks(128)
            .map(|chunk| String::from_utf8(chunk.to_vec()).unwrap())
            .collect();
        let text = format!(
            "<FXCHAIN\n<CLAP \"CLAP: Pro-Q 4 (FabFilter)\" com.FabFilter.Pro-Q.4 \"\"\nCFG 4 760 520 \"\"\n<STATE\n{}\n>\n>\nFXID {{X}}\n>",
            lines.join("\n")
        );
        assert_eq!(plugin(&text).saved_state(), Some(SavedState::Clap(stream)));
    }
}
