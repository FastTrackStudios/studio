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

/// `file` in the place of `missing` in every block of every patch of
/// `profile` that plays from it, those kept to go back to too.
pub(crate) fn stand_in(profile: &mut Profile, missing: &str, file: &str) {
    let patches = profile.stacks.iter_mut().flat_map(|stack| &mut stack.patches);
    let blocks = patches.flat_map(|patch| {
        let playing = patch.chain.lanes.iter_mut().flat_map(|lane| &mut lane.blocks);
        playing.chain(patch.variations.iter_mut().map(|variation| &mut variation.block))
    });
    for block in blocks {
        if !files_of(block).iter().any(|each| each == missing) {
            continue;
        }
        if let Some(asset) = block.asset.as_mut().filter(|asset| asset.path == missing) {
            file.clone_into(&mut asset.path);
        }
        let Some(state) = &mut block.state else { continue };
        if state == missing {
            file.clone_into(state);
        } else if let Ok(mut held) = serde_json::from_str::<serde_json::Value>(state) {
            let each: Vec<&mut serde_json::Value> = match &mut held {
                serde_json::Value::Object(named) => named.iter_mut().map(|(_, value)| value).collect(),
                serde_json::Value::Array(listed) => listed.iter_mut().collect(),
                _ => continue,
            };
            for value in each.into_iter().filter(|value| value.as_str() == Some(missing)) {
                *value = file.into();
            }
            *state = held.to_string();
        }
    }
}

/// Where a page names the factory's captures: they come with the desktop
/// app, never with the page.
pub const FACTORY_CAPTURES: &str = "factory/captures";

/// Whether `path`, as a page's profile names it, is one of the factory's
/// captures ([`FACTORY_CAPTURES`]).
#[must_use]
pub fn in_the_desktop_app(path: &str) -> bool {
    path.trim_start_matches('/')
        .strip_prefix(FACTORY_CAPTURES)
        .is_some_and(|rest| rest.starts_with('/'))
}

/// A block of the playing patch that plays without its file: that isn't
/// on this machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Missing {
    /// The block's id, and what it's called.
    pub block: String,
    pub name: String,
    /// The file's own name, and where the block looks for it.
    pub file: String,
    pub path: String,
}

impl Missing {
    /// [`says`](Self::says), short enough for a tile.
    #[must_use]
    pub fn says_short(&self) -> &'static str {
        if in_the_desktop_app(&self.path) {
            "Not on the web"
        } else {
            self.says()
        }
    }

    /// Why the block plays without it, as the screens say it.
    #[must_use]
    pub fn says(&self) -> &'static str {
        if in_the_desktop_app(&self.path) {
            "Not available on the web"
        } else {
            "File missing"
        }
    }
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
            path,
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
            path: format!("/c/Deluxe + AC30/{clean}"),
        };
        assert_eq!(gone, [amp]);
    }

    #[test]
    fn a_factory_capture_on_a_page_isnt_available_there_and_any_other_file_is_missing() {
        let profile = signal_performance::worship_guitar(FACTORY_CAPTURES);
        let gone = missing(&profile, |_| false);
        assert!(!gone.is_empty());
        assert!(gone.iter().all(|each| each.says() == "Not available on the web"), "{gone:?}");
        assert!(gone.iter().all(|each| each.says_short() == "Not on the web"));
        let elsewhere = missing(&signal_performance::worship_guitar("/home/me/factory/captures"), |_| false);
        assert!(elsewhere.iter().all(|each| each.says() == "File missing"), "{elsewhere:?}");
        assert!(!in_the_desktop_app("factory/captures-of-mine/a.nam"));
    }

    /// Every patch that plays the amp plays the file chosen for it.
    #[test]
    fn a_file_stands_in_for_the_missing_one_in_every_patch() {
        let mut profile = signal_performance::worship_guitar("/c");
        let missing = "/c/Deluxe + AC30/CLEAN - Fender Deluxe Reverb 1965 _Hyper Accuracy_.nam";
        let named = |profile: &Profile, file: &str| {
            let patches = profile.stacks.iter().flat_map(|stack| &stack.patches);
            let blocks = patches.flat_map(|patch| patch.chain.lanes.iter().flat_map(|lane| &lane.blocks));
            blocks.flat_map(files_of).filter(|path| path == file).count()
        };
        let (before, others) = (named(&profile, missing), profile.clone());
        assert!(before > 1);
        stand_in(&mut profile, missing, "/c/My captures/mine.nam");
        assert_eq!((named(&profile, missing), named(&profile, "/c/My captures/mine.nam")), (0, before));
        stand_in(&mut profile, "/c/My captures/mine.nam", missing);
        assert_eq!(profile, others, "nothing else changed");

        let patch = &mut profile.stacks[0].patches[0].chain.lanes[0].blocks;
        let mut amp = Block::signal("sim", "amp-sim");
        amp.state = Some(r#"{"amp": "/c/amp.nam", "cab": "/c/cab.wav"}"#.into());
        patch.push(amp);
        stand_in(&mut profile, "/c/cab.wav", "/c/mine.wav");
        let sim = profile.stacks[0].patches[0].chain.lanes[0].blocks.last().unwrap();
        assert_eq!(files_of(sim), ["/c/amp.nam", "/c/mine.wav"]);

        let kept = sim.clone();
        profile.stacks[0].patches[0].variations = vec![signal_performance::blocks::Variation {
            name: "Before".into(),
            block: kept,
        }];
        stand_in(&mut profile, "/c/amp.nam", "/c/mine.nam");
        let before = &profile.stacks[0].patches[0].variations[0].block;
        assert_eq!(files_of(before), ["/c/mine.nam", "/c/mine.wav"], "one kept to go back to as well");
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
