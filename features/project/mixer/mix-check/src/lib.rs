//! Asking what in a mix is silent, doubled, left over or wrongly routed.
//! A read: it lists, each with why, and changes nothing. `mix-checking` is
//! the rule; the engine listens where that is asked for.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::collections::BTreeSet;

use render::Span;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

/// Where a finding marked as meant is kept, with the song: a note
/// (`script_state.set_script_state`) in this section, under the finding's key.
pub const INTENDED: &str = "mix_check";

/// As JSON `{"action": "check_mix", "listen": {"from": 30, "to": 50}}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum MixCheckQuery {
    /// List what in the mix is silent, doubled, left over or wrongly routed.
    /// Changes nothing. Each finding has its tracks, what was found, `why` it
    /// is listed, and where one press would put it right without guessing, a
    /// `fix`: its actions, to run yourself. Found from the song alone: audio
    /// that isn't heard and what stops it (mute, fader, folder, no way out);
    /// solo left on; a track named as a trigger, guide, click or cue that
    /// reaches the master; the same sound arriving twice; a sampled
    /// drum's mics 6 dB or more away from the balance of the kit it came from
    /// (`notes` says "Can't tell which kit" when that isn't sure); effects that
    /// are bypassed, or on and changing nothing; keys that do nothing; and
    /// automation that holds a fader or a pan at one value other than
    /// the one it shows. With `listen`, also, in that stretch: audio its own
    /// effects let nothing of through (a gate that never opens), and tracks of
    /// one folder that cancel each other by 3 dB or more. Where only a person
    /// knows whether it's meant, the finding asks. Unheard tracks named as set
    /// aside (alt, old, print, di, reference) are in `notes`, not listed, and
    /// a master chain bypassed as a whole isn't either. One that's meant is
    /// kept quiet with `script_state.set_script_state {section: "mix_check",
    /// key: <the finding's key>, value: "intended"}`.
    CheckMix {
        /// Only findings of these tracks, and what's inside them; none: all,
        /// and the master.
        #[serde(default)]
        tracks: BTreeSet<TrackId>,
        /// Render this stretch, seconds, and listen too: a part where
        /// everything plays, 10 to 30 s. Up to two minutes.
        #[serde(default)]
        listen: Option<Span>,
        /// List those marked as meant too, each `intended`.
        #[serde(default)]
        intended: bool,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_has_to_be_named() {
        let asked: MixCheckQuery = serde_json::from_str(r#"{"action": "check_mix"}"#).unwrap();
        let MixCheckQuery::CheckMix { tracks, listen, intended } = asked;
        assert!(tracks.is_empty() && listen.is_none() && !intended);
    }
}
