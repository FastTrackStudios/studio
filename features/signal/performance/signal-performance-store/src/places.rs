//! Where a profile's files are on this machine. A profile names its
//! captures and IRs (a NAM block's `state`, any block's `asset`) relative to
//! Signal's home (`captures/King of Tone/Boost.nam`), or under the user's
//! home as `~/…` (the NAM library, `~/.config/signal/nam`), so the same
//! profile plays on every machine it is synced to. A path written by an
//! older build, absolute in another machine's home, is re-rooted here, and
//! one in a folder the built-in rigs no longer name ([`MOVED`]) is found
//! where the factory library has it.

use std::path::{Path, PathBuf};

use signal::{Block, BlockKind};
use signal_performance::Profile;

/// Signal's home under a user's home, on every system.
pub(crate) const HOME_UNDER_USER: &str = "Library/Application Support/Signal/Studio";

/// The NAM library under a user's home.
const NAM_LIBRARY: &str = ".config/signal/nam";

/// Folders the built-in rigs named and the factory library never had, each
/// with the one it has the same files in: a rig or a song saved with the
/// old name plays on a machine that has only the install.
const MOVED: [(&str, &str); 1] = [("captures/Fender Deluxe Reverb 1965", "captures/Deluxe + AC30")];

/// Signal's home and the user's home on this machine: what a saved path is
/// relative to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Places {
    /// Signal's home: a relative path is under it.
    pub home: PathBuf,
    /// The user's home: `~/` is it.
    pub user: PathBuf,
}

impl Places {
    /// Signal's home `home`, the user's home from `HOME`.
    #[must_use]
    pub fn with_home(home: PathBuf) -> Places {
        Places {
            home,
            user: crate::user_home(),
        }
    }

    /// The path `saved` names on this machine: a relative one under Signal's
    /// home, `~/…` under the user's, an absolute one in another machine's
    /// Signal home or NAM library re-rooted to this machine's; any other as
    /// written (for the error to name).
    #[must_use]
    pub fn resolve(&self, saved: &str) -> String {
        if let Some(rest) = saved.strip_prefix("~/") {
            return shown(&self.user.join(rest));
        }
        if !Path::new(saved).has_root() {
            return if saved.is_empty() { String::new() } else { self.at_home(saved) };
        }
        if let Some(rest) = after(saved, HOME_UNDER_USER) {
            return self.at_home(rest);
        }
        if let Some(rest) = after(saved, NAM_LIBRARY) {
            return shown(&self.user.join(NAM_LIBRARY).join(rest));
        }
        saved.to_owned()
    }

    /// The file `rest` under Signal's home: where it says, unless it isn't
    /// there and the folder it moved to has it.
    fn at_home(&self, rest: &str) -> String {
        let here = self.home.join(rest);
        let moved = MOVED.iter().find_map(|(was, now)| {
            let file = Path::new(rest).strip_prefix(was).ok()?;
            Some(self.home.join(now).join(file)).filter(|moved| !here.exists() && moved.is_file())
        });
        shown(&moved.unwrap_or(here))
    }

    /// The path `here` as a profile keeps it: relative to Signal's home
    /// when under it, `~/…` when under the user's home, else as it is.
    #[must_use]
    pub fn portable(&self, here: &str) -> String {
        let path = Path::new(here);
        if let Ok(rest) = path.strip_prefix(&self.home) {
            return shown(rest);
        }
        match path.strip_prefix(&self.user) {
            Ok(rest) if !self.user.as_os_str().is_empty() => format!("~/{}", shown(rest)),
            _ => here.to_owned(),
        }
    }

    /// Every file path in `profile` through `each` ([`Places::resolve`],
    /// [`Places::portable`]).
    pub fn map_profile(&self, profile: &mut Profile, each: impl Fn(&Places, &str) -> String) {
        for patch in profile.stacks.iter_mut().flat_map(|stack| &mut stack.patches) {
            let playing = patch.chain.lanes.iter_mut().flat_map(|lane| &mut lane.blocks);
            // And the blocks it keeps to go back to.
            let kept = patch.variations.iter_mut().map(|variation| &mut variation.block);
            self.map_blocks(playing.chain(kept), &each);
        }
    }

    /// Every file path in `blocks` through `each`: a NAM block's capture
    /// (its `state`), any block's asset.
    pub fn map_blocks<'a>(&self, blocks: impl IntoIterator<Item = &'a mut Block>, each: impl Fn(&Places, &str) -> String) {
        for block in blocks {
            if let Some(asset) = &mut block.asset {
                asset.path = each(self, &asset.path);
            }
            if is_capture_block(block)
                && let Some(state) = &mut block.state
            {
                *state = each(self, state);
            }
        }
    }
}

/// A NAM block: its `state` is the capture's path.
fn is_capture_block(block: &Block) -> bool {
    matches!(&block.kind, BlockKind::Signal(kind) if kind == "nam")
}

/// What follows `/<anchor>/` in `path`, the last time it appears.
fn after<'a>(path: &'a str, anchor: &str) -> Option<&'a str> {
    let marker = format!("/{anchor}/");
    path.rfind(&marker)
        .map(|at| &path[at + marker.len()..])
        .filter(|rest| !rest.is_empty())
}

/// `path` as a profile writes it: `/` between its parts.
fn shown(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn here() -> Places {
        Places {
            home: PathBuf::from("/home/me/Library/Application Support/Signal/Studio"),
            user: PathBuf::from("/home/me"),
        }
    }

    #[test]
    fn a_relative_path_is_under_signals_home() {
        assert_eq!(
            here().resolve("captures/King of Tone/Boost.nam"),
            "/home/me/Library/Application Support/Signal/Studio/captures/King of Tone/Boost.nam"
        );
    }

    #[test]
    fn a_tilde_path_is_under_the_users_home() {
        assert_eq!(
            here().resolve("~/.config/signal/nam/tone3000/2599/Klon.nam"),
            "/home/me/.config/signal/nam/tone3000/2599/Klon.nam"
        );
    }

    #[test]
    fn another_machines_home_is_re_rooted_here() {
        let mac = "/Users/someone/Library/Application Support/Signal/Studio/captures/Deluxe + AC30/AC30.nam";
        assert_eq!(
            here().resolve(mac),
            "/home/me/Library/Application Support/Signal/Studio/captures/Deluxe + AC30/AC30.nam"
        );
        let library = "/Users/someone/.config/signal/nam/tone3000/Klon.nam";
        assert_eq!(here().resolve(library), "/home/me/.config/signal/nam/tone3000/Klon.nam");
    }

    #[test]
    fn a_file_in_a_folder_the_rigs_no_longer_name_is_found_where_it_ships() {
        let home = std::env::temp_dir().join(format!("signal-places-{}", std::process::id()));
        let places = Places {
            home: home.clone(),
            user: PathBuf::from("/home/me"),
        };
        let (was, now) = ("captures/Fender Deluxe Reverb 1965", "captures/Deluxe + AC30");
        let put = |folder: &str, file: &str| {
            std::fs::create_dir_all(home.join(folder)).unwrap();
            std::fs::write(home.join(folder).join(file), "a capture").unwrap();
        };
        let at = |folder: &str, file: &str| shown(&home.join(folder).join(file));
        put(now, "clean.nam");
        put(now, "both.nam");
        put(was, "both.nam");
        let resolve = |file: &str| places.resolve(&format!("{was}/{file}"));
        assert_eq!(resolve("clean.nam"), at(now, "clean.nam"));
        // Where it was, when it's there; and neither: as written, to say.
        assert_eq!(resolve("both.nam"), at(was, "both.nam"));
        assert_eq!(resolve("gone.nam"), at(was, "gone.nam"));
        // A song saved on another machine.
        let mac = format!("/Users/someone/{HOME_UNDER_USER}/{was}/clean.nam");
        assert_eq!(places.resolve(&mac), at(now, "clean.nam"));
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_path_outside_both_is_left_as_written() {
        assert_eq!(here().resolve("/opt/irs/room.wav"), "/opt/irs/room.wav");
        assert_eq!(here().resolve(""), "");
    }

    #[test]
    fn a_path_is_kept_relative_to_signals_home_or_the_users() {
        let places = here();
        assert_eq!(
            places.portable("/home/me/Library/Application Support/Signal/Studio/captures/a.nam"),
            "captures/a.nam"
        );
        assert_eq!(places.portable("/home/me/.config/signal/nam/b.nam"), "~/.config/signal/nam/b.nam");
        assert_eq!(places.portable("/opt/irs/room.wav"), "/opt/irs/room.wav");
    }

    #[test]
    fn a_kept_path_resolves_to_where_it_was() {
        let places = here();
        for path in [
            "/home/me/Library/Application Support/Signal/Studio/captures/a.nam",
            "/home/me/.config/signal/nam/b.nam",
            "/opt/c.wav",
        ] {
            assert_eq!(places.resolve(&places.portable(path)), path);
        }
    }

    #[test]
    fn a_blocks_kept_variations_are_mapped_too() {
        let mut profile = signal_performance::worship_bass("/c");
        let patch = &mut profile.stacks[0].patches[0];
        let mut block = Block::signal("cab", "cab");
        block.asset = Some(signal::AssetRef::path("captures/ir.wav"));
        patch.variations = vec![signal_performance::blocks::Variation {
            name: "Before".into(),
            block,
        }];
        here().map_profile(&mut profile, Places::resolve);
        let kept = profile.stacks[0].patches[0].variations[0].block.asset.clone();
        let ir = here().resolve("captures/ir.wav");
        assert_eq!(kept, Some(signal::AssetRef::path(&ir)));
    }

    #[test]
    fn only_a_nam_blocks_state_is_a_path() {
        let mut nam = Block::signal("drive", "nam");
        nam.state = Some("/Users/someone/Library/Application Support/Signal/Studio/captures/x.nam".into());
        nam.asset = None;
        let mut plugin = Block::signal("eq", "eq");
        plugin.state = Some("/Users/someone/Library/Application Support/Signal/Studio/blob".into());
        let mut cab = Block::signal("cab", "cab");
        cab.asset = Some(signal::AssetRef::path(
            "/Users/someone/Library/Application Support/Signal/Studio/captures/ir.wav",
        ));
        let mut blocks = vec![nam, plugin, cab];
        here().map_blocks(&mut blocks, Places::resolve);
        assert_eq!(
            blocks[0].state.as_deref(),
            Some("/home/me/Library/Application Support/Signal/Studio/captures/x.nam")
        );
        assert_eq!(
            blocks[1].state.as_deref(),
            Some("/Users/someone/Library/Application Support/Signal/Studio/blob")
        );
        assert_eq!(
            blocks[2].asset.as_ref().map(|a| a.path.as_str()),
            Some("/home/me/Library/Application Support/Signal/Studio/captures/ir.wav")
        );
    }
}
