//! What a new rig starts as.

use alloc::{string::String, vec, vec::Vec};

use signal::Chain;

use crate::{Patch, PatchId, Playing, Profile, SWITCHES, Stack, StackId, Switch, SwitchBank, worship_bass, worship_guitar};

/// A starting point for a new rig.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Template {
    /// Clean to lead, with its delays and reverbs ([`worship_guitar`]).
    #[default]
    Guitar,
    /// Clean, drives and a synth ([`worship_bass`]).
    Bass,
    /// One patch with nothing in it.
    Empty,
}

impl Template {
    pub const ALL: [Template; 3] = [Template::Guitar, Template::Bass, Template::Empty];

    /// What it's called on screen.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Template::Guitar => "Guitar",
            Template::Bass => "Bass",
            Template::Empty => "Empty",
        }
    }

    /// A rig called `name` made from it, its captures in the folder
    /// `captures`.
    #[must_use]
    pub fn rig(self, name: &str, captures: &str) -> Profile {
        let start = match self {
            Template::Guitar => worship_guitar(captures),
            Template::Bass => worship_bass(captures),
            Template::Empty => empty(),
        };
        Profile {
            name: name.trim().into(),
            ..start
        }
    }
}

/// One stack of one patch, its chain passing the instrument as it is; the
/// tuner and tap tempo under the outer switches.
fn empty() -> Profile {
    let id = StackId("clean".into());
    let mut main = [const { Switch::Empty }; SWITCHES];
    let mut hold = [const { Switch::Empty }; SWITCHES];
    main[0] = Switch::Stack(id.clone());
    hold[0] = Switch::Tuner;
    hold[SWITCHES - 1] = Switch::TapTempo;
    let patch = Patch {
        id: PatchId("clean".into()),
        name: "Clean".into(),
        chain: Chain::serial("Clean", Vec::new()),
        variations: Vec::new(),
        modules: Vec::new(),
    };
    let stack = Stack {
        id: id.clone(),
        name: "Clean".into(),
        colour: String::from("#22a559"),
        patches: vec![patch],
        playing_patch: 0,
    };
    let bass = worship_bass("");
    Profile {
        name: String::new(),
        stacks: vec![stack],
        switches: SwitchBank { main, hold },
        playing: Playing { stack: id, ..bass.playing },
        tempo_bpm: bass.tempo_bpm,
        layout: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_template_makes_a_rig_that_can_be_played() {
        for template in Template::ALL {
            let rig = template.rig(" Sunday ", "captures");
            assert_eq!(rig.name, "Sunday");
            assert_eq!(rig.validate(), Ok(()), "{}", template.name());
            assert_eq!(rig.rig_patches().patches.is_empty(), false, "{}", template.name());
            assert!(rig.tempo_bpm > 0.0);
        }
    }

    #[test]
    fn an_empty_rig_has_one_patch_with_nothing_in_it() {
        let rig = Template::Empty.rig("Mine", "");
        let patches = rig.rig_patches().patches;
        assert_eq!(patches.len(), 1);
        assert!(patches[0].1.lanes.iter().all(|lane| lane.blocks.is_empty()));
    }
}
