//! A Pro Tools plug-in's saved state as the same plug-in's in REAPER, for
//! the plug-ins that write their whole patch the same way in every format:
//! those bytes go into REAPER's plug-in block as they are, with no list of
//! parameters between. Each plug-in is a [`Template`]: what a block REAPER
//! saved has around the patch.
//!
//! Moved from old Studio's `daw-reaper` (`plugin_bridge`).

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use daw_convert_rpp::ConvertedFx;
use pro_tools::{PluginInstanceState, PluginStateKind};

/// What a block REAPER saved has around a plug-in's patch. The block is
/// three base64 parts; only the patch, in the second, and the sizes that
/// count it differ from song to song.
struct Template {
    /// Its first line: the plug-in's name, file and class.
    header: &'static str,
    /// The first part: the pins, and at [`Self::size_at`] the second's length.
    pins: &'static str,
    size_at: usize,
    /// The second part before the patch, between and after its two sizes.
    between: &'static str,
    after: &'static str,
    /// The second part after the patch.
    trailer: &'static str,
    /// The third: the program's name.
    program: &'static str,
    /// What the two sizes count beside the patch.
    counted: [u32; 2],
    preset: &'static str,
}

/// Its state is one XML document, the same in every format. From a block
/// REAPER itself saved.
const OMNISPHERE: Template = Template {
    header: "<VST \"VST3i: Omnisphere (Spectrasonics)\" Omnisphere.vst3 0 \"\" 103502701{84E8DE5F9255222296FAE4133C935A18} \"\"",
    pins: "bVMrBu5e7f4AAAAAEgAAAAEAAAAAAAAAAgAAAAAAAAAEAAAAAAAAAAgAAAAAAAAAEAAAAAAAAAAgAAAAAAAAAEAAAAAAAAAAgAAAAAAAAAAAAQAAAAAAAAACAAAAAAAAAAQAAAAAAAAACAAAAAAAAAAQAAAAAAAAACAAAAAAAAAAQAAAAAAAAACAAAAAAAAAAAABAAAAAAAAAAIAAAAAAFLCBQABAAAAAAAAAA==",
    size_at: 160,
    between: "AQAAAP/JmjsAAAAAAQAAAAAAAAA=",
    after: "AAAAAA==",
    trailer: "CiAAAAAAAAAAAAAAAAAAAAAAAAAAAABKVUNFUHJpdmF0ZURhdGEAAAAAAAAAAA==",
    program: "AFByb2dyYW0gMQAAAAAA",
    counted: [62, 3],
    preset: "Program 1",
};

/// `state` as REAPER's block; `None` for a patch too long for one.
#[must_use]
pub fn convert(state: &PluginInstanceState) -> Option<ConvertedFx> {
    let template = match state.kind {
        PluginStateKind::Omnisphere => &OMNISPHERE,
    };
    Some(ConvertedFx {
        raw_block: block(template, &state.state)?,
        preset_name: template.preset.to_owned(),
    })
}

/// `patch` in `template`'s block. Its lines have no indentation: whoever
/// writes the project gives them theirs.
fn block(template: &Template, patch: &[u8]) -> Option<String> {
    let known = |text: &str| BASE64.decode(text).expect("the template is base64");
    let long = u32::try_from(patch.len()).ok()?;
    let mut state = Vec::with_capacity(patch.len() + 96);
    state.extend(long.checked_add(template.counted[0])?.to_le_bytes());
    state.extend(known(template.between));
    state.extend(long.checked_add(template.counted[1])?.to_le_bytes());
    state.extend(known(template.after));
    state.extend_from_slice(patch);
    state.extend(known(template.trailer));

    // A length that isn't this one's, and the plug-in is handed half its patch.
    let mut pins = known(template.pins);
    let size = u32::try_from(state.len()).ok()?;
    pins[template.size_at..template.size_at + 4].copy_from_slice(&size.to_le_bytes());

    let mut out = format!("{}\n", template.header);
    for part in [pins, state, known(template.program)] {
        let text = BASE64.encode(part);
        for line in text.as_bytes().chunks(128) {
            out.extend(line.iter().map(|byte| char::from(*byte)));
            out.push('\n');
        }
    }
    out.push('>');
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rpp::{FxChainNode, plugin_state::SavedState};

    /// The patch comes back whole from the block, read as REAPER's own are.
    #[test]
    fn a_patch_is_in_reapers_block_as_it_was() {
        for long in [1, 127, 128, 5000] {
            let patch: Vec<u8> = (0..long).map(|n| b'a' + (n % 26) as u8).collect();
            let made = convert(&PluginInstanceState {
                track_name: "Keys".to_owned(),
                kind: PluginStateKind::Omnisphere,
                state: patch.clone(),
            })
            .expect("a block");
            assert_eq!(made.preset_name, "Program 1");
            let song = format!(
                "<REAPER_PROJECT 0.1 \"7.0\" 0\n<TRACK\nNAME Keys\n<FXCHAIN\nBYPASS 0 0 0\n{}\n>\n>\n>\n",
                made.raw_block
            );
            let song = rpp::parse_project_text(&song).expect("a project");
            let chain = song.tracks[0].fx_chain.as_ref().expect("its effects");
            let FxChainNode::Plugin(plugin) = &chain.nodes[0] else {
                panic!("a plug-in: {:?}", chain.nodes[0]);
            };
            assert_eq!(plugin.vst3_class_id().as_deref(), Some("84E8DE5F9255222296FAE4133C935A18"));
            let Some(SavedState::Vst3 { component, .. }) = plugin.saved_state() else {
                panic!("a state: {long}");
            };
            assert!(component.windows(patch.len()).any(|part| part == patch), "{long} long");
        }
    }
}
