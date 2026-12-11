//! How much engine this device runs: its mode, Control · Synced · Follow ·
//! Full, with the settings that ride inside it
//! (`docs/devices-and-modes.md`, section 3, "Mode"). Each device has its
//! own; changing it never changes the loaded set, the roles, Signal or
//! Ignition.
//!
//! Today's selector (`apps/studio/src/link_mode.rs`) names four link modes
//! and a Reference toggle; Remote Ableton and Detached become settings
//! inside Follow and Full ([`DeviceMode::from_link`], [`DeviceMode::link`]).

/// The four modes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Mode {
    /// No audio device opened, no sound: drives the Tracks holder.
    Control,
    /// A small engine playing the set's references, in time with the show
    /// when there is one.
    Synced,
    /// Follows Ableton's transport.
    Follow,
    /// The whole audio and video engine, its own transport.
    #[default]
    Full,
}

impl Mode {
    /// Every mode, in the switch's order.
    pub const ALL: [Mode; 4] = [Mode::Control, Mode::Synced, Mode::Follow, Mode::Full];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Mode::Control => "Control",
            Mode::Synced => "Synced",
            Mode::Follow => "Follow",
            Mode::Full => "Full",
        }
    }

    /// The switch sheet's one line on what it runs.
    #[must_use]
    pub fn runs(self) -> &'static str {
        match self {
            Mode::Control => "No sound: drives the others",
            Mode::Synced => "The references, in time with the show",
            Mode::Follow => "Follows Ableton's transport",
            Mode::Full => "The whole engine: stems, video, its own transport",
        }
    }
}

/// Today's link modes, by the selector's names (`link_mode::Mode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkMode {
    Local,
    FollowAbleton,
    RemoteAbleton,
    Detached,
}

/// A device's mode and the settings inside it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DeviceMode {
    pub mode: Mode,
    /// Follow: Ableton is controlled from here too (today's Remote Ableton).
    pub control_ableton: bool,
    /// Full: the Ableton link kept while Studio runs its own transport
    /// (today's Detached).
    pub keep_ableton_link: bool,
    /// Follow and Full: each song heard by its references (Synced always is).
    pub reference: bool,
}

impl DeviceMode {
    /// The mode today's selector stands for: `link` with the Reference
    /// toggle `reference`.
    #[must_use]
    pub fn from_link(link: LinkMode, reference: bool) -> DeviceMode {
        let full = DeviceMode {
            mode: Mode::Full,
            reference,
            ..DeviceMode::default()
        };
        match link {
            LinkMode::Local => full,
            LinkMode::Detached => DeviceMode {
                keep_ableton_link: true,
                ..full
            },
            LinkMode::FollowAbleton => DeviceMode {
                mode: Mode::Follow,
                ..full
            },
            LinkMode::RemoteAbleton => DeviceMode {
                mode: Mode::Follow,
                control_ableton: true,
                ..full
            },
        }
    }

    /// Today's link mode and Reference toggle for this mode, nearest first:
    /// Synced is Local heard by its references; Control has none yet.
    #[must_use]
    pub fn link(self) -> Option<(LinkMode, bool)> {
        match self.mode {
            Mode::Control => None,
            Mode::Synced => Some((LinkMode::Local, true)),
            Mode::Follow if self.control_ableton => Some((LinkMode::RemoteAbleton, self.reference)),
            Mode::Follow => Some((LinkMode::FollowAbleton, self.reference)),
            Mode::Full if self.keep_ableton_link => Some((LinkMode::Detached, self.reference)),
            Mode::Full => Some((LinkMode::Local, self.reference)),
        }
    }

    /// Whether this mode opens an audio device.
    #[must_use]
    pub fn opens_audio(self) -> bool {
        self.mode != Mode::Control
    }

    /// Whether songs are heard by their references in this mode.
    #[must_use]
    pub fn hears_references(self) -> bool {
        match self.mode {
            Mode::Control => false,
            Mode::Synced => true,
            Mode::Follow | Mode::Full => self.reference,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn todays_link_modes_map_onto_the_four() {
        assert_eq!(DeviceMode::from_link(LinkMode::Local, false).mode, Mode::Full);
        assert_eq!(DeviceMode::from_link(LinkMode::FollowAbleton, false).mode, Mode::Follow);
        let remote = DeviceMode::from_link(LinkMode::RemoteAbleton, false);
        assert_eq!(
            (remote.mode, remote.control_ableton),
            (Mode::Follow, true),
            "Remote Ableton: a setting inside Follow"
        );
        let detached = DeviceMode::from_link(LinkMode::Detached, false);
        assert_eq!(
            (detached.mode, detached.keep_ableton_link),
            (Mode::Full, true),
            "Detached: a setting inside Full"
        );
    }

    #[test]
    fn the_reference_toggle_rides_in_follow_and_full() {
        for link in [
            LinkMode::Local,
            LinkMode::FollowAbleton,
            LinkMode::RemoteAbleton,
            LinkMode::Detached,
        ] {
            assert!(DeviceMode::from_link(link, true).hears_references());
            assert!(!DeviceMode::from_link(link, false).hears_references());
        }
    }

    #[test]
    fn every_link_mode_comes_back_as_it_went() {
        for link in [
            LinkMode::Local,
            LinkMode::FollowAbleton,
            LinkMode::RemoteAbleton,
            LinkMode::Detached,
        ] {
            for reference in [false, true] {
                assert_eq!(DeviceMode::from_link(link, reference).link(), Some((link, reference)));
            }
        }
    }

    #[test]
    fn synced_hears_references_and_control_opens_no_audio() {
        let synced = DeviceMode {
            mode: Mode::Synced,
            ..DeviceMode::default()
        };
        assert!(synced.hears_references() && synced.opens_audio());
        assert_eq!(synced.link(), Some((LinkMode::Local, true)));
        let control = DeviceMode {
            mode: Mode::Control,
            reference: true,
            ..DeviceMode::default()
        };
        assert!(!control.opens_audio() && !control.hears_references());
        assert_eq!(control.link(), None, "not built yet");
    }

    #[test]
    fn the_switch_names_each_mode() {
        assert_eq!(Mode::ALL.map(Mode::name), ["Control", "Synced", "Follow", "Full"]);
        assert!(Mode::ALL.iter().all(|mode| !mode.runs().is_empty()));
        assert_eq!(Mode::default(), Mode::Full);
    }
}
