//! What a face has of the window it is in. For its header: the track the
//! effect is on, its preset, undo, the two settings compared. For all of it:
//! whether less motion is wanted ([`LESS_MOTION`]), and whether the effect
//! is running at all ([`MISSING`]). A document binds these
//! addresses as it does a control's; the window fills and answers them, and
//! where no window does ([`HERE`] is 0) the face leaves its header's out and
//! moves as it is drawn. They are no part of the effect: nothing here is a
//! parameter, nothing is saved.

/// 1 where a window answers what is asked here.
pub const HERE: &str = "host/here";
/// Whether the chain has another effect in each direction.
pub const HAS_BEFORE: &str = "host/has_before";
pub const HAS_AFTER: &str = "host/has_after";
/// The name of the track the effect is on, and of its preset.
pub const TRACK: &str = "host/track";
pub const PRESET: &str = "host/preset";
/// Which of the two settings compared is heard: 0 is A, 1 is B.
pub const ON_B: &str = "host/on_b";
/// 1 where whoever looks at it has asked their system for less motion: what
/// only decorates stands still then, what tells something goes on. A face
/// that doesn't read it moves as before.
pub const LESS_MOTION: &str = "host/less_motion";
/// 1 where the effect isn't running for want of something this computer
/// hasn't got (a microphone's model). A face with a place for it says so.
pub const MISSING: &str = "host/missing";

/// 1 while the highest reading of level `stream` that is shown is over 0 dB:
/// it stands in the warning colour then.
#[must_use]
pub fn over(stream: &str) -> String {
    format!("{stream}/over")
}

/// Something a header asks of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    EffectBefore,
    EffectAfter,
    PresetBefore,
    PresetAfter,
    /// The presets there are, to pick from or save to.
    Presets,
    Undo,
    Redo,
    CompareA,
    CompareB,
    /// Everything else the window has: its other views, its routing.
    More,
}

impl Ask {
    pub const ALL: [Ask; 10] = [
        Ask::EffectBefore,
        Ask::EffectAfter,
        Ask::PresetBefore,
        Ask::PresetAfter,
        Ask::Presets,
        Ask::Undo,
        Ask::Redo,
        Ask::CompareA,
        Ask::CompareB,
        Ask::More,
    ];

    /// The action a document binds for it.
    #[must_use]
    pub const fn address(self) -> &'static str {
        match self {
            Ask::EffectBefore => "host/effect_before",
            Ask::EffectAfter => "host/effect_after",
            Ask::PresetBefore => "host/preset_before",
            Ask::PresetAfter => "host/preset_after",
            Ask::Presets => "host/presets",
            Ask::Undo => "host/undo",
            Ask::Redo => "host/redo",
            Ask::CompareA => "host/compare_a",
            Ask::CompareB => "host/compare_b",
            Ask::More => "host/more",
        }
    }

    /// What it is called where it is said in words.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Ask::EffectBefore => "The effect before",
            Ask::EffectAfter => "The effect after",
            Ask::PresetBefore => "The preset before",
            Ask::PresetAfter => "The preset after",
            Ask::Presets => "Presets",
            Ask::Undo => "Undo",
            Ask::Redo => "Redo",
            Ask::CompareA => "Setting A",
            Ask::CompareB => "Setting B",
            Ask::More => "More",
        }
    }

    #[must_use]
    pub fn at(address: &str) -> Option<Ask> {
        Ask::ALL.into_iter().find(|ask| ask.address() == address)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_ask_is_found_by_its_address() {
        for ask in Ask::ALL {
            assert_eq!(Ask::at(ask.address()), Some(ask));
        }
        assert_eq!(Ask::at(TRACK), None);
    }
}
