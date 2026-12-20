//! How this instance plays live input (`docs/specs/clap-timeline-notes.md`,
//! "Two inputs, two versions"): on the patch's live version or not, and its
//! own word on the version's transition length and legato interval, over
//! the patch's and its articulations'. Saved with the plug-in's state as a
//! word (`on`, `off`, `on transition 60 interval 3`), handed to the audio
//! thread packed in one atomic, and changed from the editor.

use sampler_dsp::LiveOverride;

/// The shortest and longest live transition an instance may set (ms).
pub const TRANSITION_MS: std::ops::RangeInclusive<u32> = 10..=300;
/// A step of the editor's transition length (ms).
pub const TRANSITION_STEP_MS: u32 = 10;
/// The widest live legato interval an instance may set (semitones).
pub const INTERVAL_MAX: u8 = 12;

/// An instance's live setting. The default: the live version on, the
/// patch's own numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveSetting {
    pub on: bool,
    pub over: LiveOverride,
}

impl Default for LiveSetting {
    fn default() -> Self {
        LiveSetting {
            on: true,
            over: LiveOverride::default(),
        }
    }
}

impl LiveSetting {
    /// The saved word read: `on` or `off` (on when absent), then `transition
    /// <ms>` and `interval <semitones>`, each optional. Empty is the
    /// default; a word it can't read is `None`.
    #[must_use]
    pub fn parse(word: &str) -> Option<LiveSetting> {
        let mut setting = LiveSetting::default();
        let mut words = word.split_whitespace();
        while let Some(one) = words.next() {
            match one {
                "on" => setting.on = true,
                "off" => setting.on = false,
                "transition" => {
                    let ms: u32 = words.next()?.parse().ok()?;
                    setting.over.transition_ms = Some(ms.clamp(*TRANSITION_MS.start(), *TRANSITION_MS.end()));
                }
                "interval" => {
                    let semitones: u8 = words.next()?.parse().ok()?;
                    setting.over.legato_interval_max = Some(semitones.min(INTERVAL_MAX));
                }
                _ => return None,
            }
        }
        Some(setting)
    }

    /// The word it's saved as.
    #[must_use]
    pub fn word(self) -> String {
        let mut word = if self.on { "on" } else { "off" }.to_owned();
        if let Some(ms) = self.over.transition_ms {
            word.push_str(&format!(" transition {ms}"));
        }
        if let Some(semitones) = self.over.legato_interval_max {
            word.push_str(&format!(" interval {semitones}"));
        }
        word
    }

    /// Packed in one value for the audio thread: bit 32 on, bits 0–15 the
    /// transition (0xffff none), bits 16–23 the interval (0xff none).
    #[must_use]
    pub fn pack(self) -> u64 {
        let ms = self.over.transition_ms.map_or(0xffff, |ms| u64::from(ms.min(0xfffe)));
        let interval = self.over.legato_interval_max.map_or(0xff, |s| u64::from(s.min(0xfe)));
        (u64::from(self.on) << 32) | (interval << 16) | ms
    }

    #[must_use]
    pub fn unpack(packed: u64) -> LiveSetting {
        let ms = (packed & 0xffff) as u32;
        let interval = ((packed >> 16) & 0xff) as u8;
        LiveSetting {
            on: packed >> 32 & 1 == 1,
            over: LiveOverride {
                transition_ms: (ms != 0xffff).then_some(ms),
                legato_interval_max: (interval != 0xff).then_some(interval),
            },
        }
    }

    /// Switched on or off.
    #[must_use]
    pub fn toggled(self) -> LiveSetting {
        LiveSetting { on: !self.on, ..self }
    }

    /// The transition a step longer (`up`) or shorter, from the patch's
    /// `patch_ms` when the instance hasn't set one.
    #[must_use]
    pub fn stepped_transition(self, up: bool, patch_ms: u32) -> LiveSetting {
        let now = self.over.transition_ms.unwrap_or(patch_ms);
        let next = if up {
            now.saturating_add(TRANSITION_STEP_MS)
        } else {
            now.saturating_sub(TRANSITION_STEP_MS)
        };
        let over = LiveOverride {
            transition_ms: Some(next.clamp(*TRANSITION_MS.start(), *TRANSITION_MS.end())),
            ..self.over
        };
        LiveSetting { over, ..self }
    }

    /// The legato interval a semitone wider (`up`) or narrower, from the
    /// patch's `patch_semitones` when the instance hasn't set one.
    #[must_use]
    pub fn stepped_interval(self, up: bool, patch_semitones: u8) -> LiveSetting {
        let now = self.over.legato_interval_max.unwrap_or(patch_semitones);
        let next = if up { now.saturating_add(1) } else { now.saturating_sub(1) };
        let over = LiveOverride {
            legato_interval_max: Some(next.min(INTERVAL_MAX)),
            ..self.over
        };
        LiveSetting { over, ..self }
    }

    /// The transition back to the patch's (a double click).
    #[must_use]
    pub fn patch_transition(self) -> LiveSetting {
        LiveSetting {
            over: LiveOverride {
                transition_ms: None,
                ..self.over
            },
            ..self
        }
    }

    /// The interval back to the patch's (a double click).
    #[must_use]
    pub fn patch_interval(self) -> LiveSetting {
        LiveSetting {
            over: LiveOverride {
                legato_interval_max: None,
                ..self.over
            },
            ..self
        }
    }
}

/// The patch's own live numbers (its live version for no articulation in
/// particular), packed for the editor: transition ms in bits 0–31, the
/// legato interval in bits 32–39.
#[must_use]
pub fn pack_patch(transition_ms: u32, legato_interval_max: u8) -> u64 {
    u64::from(transition_ms) | (u64::from(legato_interval_max) << 32)
}

#[must_use]
pub fn unpack_patch(packed: u64) -> (u32, u8) {
    ((packed & 0xffff_ffff) as u32, (packed >> 32) as u8)
}
