//! The profile as the screen names it: patch ids, the playing patch's
//! blocks, what a block is called.

use signal::{Block, BlockKind};
use signal_performance::Profile;

/// The rig's id for a patch: `stack/patch`.
#[must_use]
pub fn patch_id(stack: &str, patch: &str) -> String {
    signal_performance::patch_id(stack, patch)
}

/// The playing patch's blocks, in order.
#[must_use]
pub fn blocks(profile: &Profile) -> Vec<Block> {
    profile.blocks()
}

/// What a block is called on screen.
#[must_use]
pub fn block_name(block: &Block) -> String {
    if !block.name.is_empty() {
        return block.name.clone();
    }
    match &block.kind {
        BlockKind::Signal(kind) => capitalised(kind),
        BlockKind::Plugin(plugin) => plugin.name.clone(),
    }
}

/// The files `block` plays from: a capture, an amp's capture and cabinet,
/// a bass channel's microphones, an impulse response.
#[must_use]
pub fn files_of(block: &Block) -> Vec<String> {
    let state = block.state.as_deref().unwrap_or_default();
    let of_state = match &block.kind {
        BlockKind::Signal(kind) if kind == "nam" => vec![state.to_owned()],
        BlockKind::Signal(kind) if kind == "amp-sim" => {
            let rig = serde_json::from_str::<serde_json::Value>(state).unwrap_or_default();
            let named = |key: &str| rig[key].as_str().map(str::to_owned);
            named("amp").into_iter().chain(named("cab")).collect()
        }
        BlockKind::Signal(kind) if kind == "bass-channel" => {
            // Else a pack's name.
            let microphones = serde_json::from_str::<[Option<String>; 2]>(state).unwrap_or_default();
            microphones.into_iter().flatten().collect()
        }
        _ => Vec::new(),
    };
    let asset = block.asset.iter().map(|asset| asset.path.clone());
    of_state.into_iter().chain(asset).filter(|path| !path.is_empty()).collect()
}

/// A block of the playing patch that plays without its file: that isn't
/// on this machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Missing {
    /// The block's id, and what it's called.
    pub block: String,
    pub name: String,
    /// The file's own name.
    pub file: String,
}

/// The playing patch's blocks with a file that isn't here (`has` says which
/// are), each once.
#[must_use]
pub fn missing(profile: &Profile, has: impl Fn(&str) -> bool) -> Vec<Missing> {
    let blocks = blocks(profile);
    let gone = blocks.iter().filter_map(|block| {
        let path = files_of(block).into_iter().find(|path| !has(path))?;
        Some(Missing {
            block: block.id.clone(),
            name: block_name(block),
            file: path.rsplit(['/', '\\']).next().unwrap_or(&path).to_owned(),
        })
    });
    gone.collect()
}

/// What kind of block it is, small.
#[must_use]
pub fn block_kind(block: &Block) -> String {
    match &block.kind {
        BlockKind::Signal(kind) => kind.to_uppercase(),
        BlockKind::Plugin(_) => "PLUG-IN".into(),
    }
}

fn capitalised(word: &str) -> String {
    let mut letters = word.chars();
    letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_whose_file_isnt_here_is_told_by_its_name_and_the_files() {
        let profile = signal_performance::worship_guitar("/c");
        let clean = "CLEAN - Fender Deluxe Reverb 1965 _Hyper Accuracy_.nam";
        assert_eq!(missing(&profile, |_| true), []);
        let gone = missing(&profile, |path| path != format!("/c/Deluxe + AC30/{clean}"));
        let amp = Missing {
            block: "amp".into(),
            name: "Deluxe (Clean)".into(),
            file: clean.into(),
        };
        assert_eq!(gone, [amp]);
    }

    #[test]
    fn a_block_plays_from_its_capture_its_cabinet_and_its_response() {
        let mut amp = Block::signal("amp", "amp-sim");
        amp.state = Some(r#"{"amp": "/c/amp.nam", "cab": "/c/cab.wav"}"#.into());
        assert_eq!(files_of(&amp), ["/c/amp.nam", "/c/cab.wav"]);
        let mut bass = Block::signal("bass", "bass-channel");
        bass.state = Some(r#"[null, "/c/room.wav"]"#.into());
        assert_eq!(files_of(&bass), ["/c/room.wav"]);
        bass.state = Some("a pack".into());
        assert_eq!(files_of(&bass), [""; 0]);
        let mut verb = Block::signal("verb", "reverb");
        verb.state = Some("not a path".into());
        assert_eq!(files_of(&verb), [""; 0]);
        verb.asset = Some(signal::AssetRef::path("/c/hall.wav"));
        assert_eq!(files_of(&verb), ["/c/hall.wav"]);
    }
}
