//! A song's rig, read from its session's text (Signal's Overview): the
//! profile a Signal fx holds (`kind {signal "signal"}`, its state the
//! profile's JSON), without reading the whole session.

use launcher_model::SongRig;
use signal_performance::Profile;

/// What marks a Signal fx in a session's text.
const SIGNAL_FX: &str = "kind {signal \"signal\"}";

/// The profile of the first Signal fx in a session's `text` that holds
/// one, if any.
#[must_use]
pub fn profile_in_session(text: &str) -> Option<Profile> {
    text.lines()
        .filter(|line| line.contains(SIGNAL_FX))
        .flat_map(|line| line.match_indices("state \"").map(move |(at, found)| &line[at + found.len()..]))
        .filter_map(unquoted)
        .find_map(|state| serde_json::from_str::<Profile>(&state).ok())
}

/// A song's rig as the Overview says it, from its session's `text`.
#[must_use]
pub fn rig_in_session(text: &str) -> SongRig {
    match profile_in_session(text) {
        Some(profile) => SongRig::Rig {
            patches: profile
                .stacks
                .iter()
                .flat_map(|stack| &stack.patches)
                .map(|patch| patch.name.clone())
                .collect(),
            profile: profile.name,
        },
        None => SongRig::NoRig,
    }
}

/// The profile to load when the song playing changes, a rig playing
/// `playing`: the song's own (`song`, its session's), when it has one and
/// it isn't the one playing. A song with no rig leaves the rig as it is;
/// with no rig playing nothing loads (only Load starts a rig).
#[must_use]
pub fn rig_to_play(playing: Option<&Profile>, song: Option<Profile>) -> Option<Profile> {
    let playing = playing?;
    song.filter(|song| song != playing)
}

/// The quoted string `text` starts inside (after its opening quote), its
/// escapes undone, as a session writes it (`session_text::quoted`).
fn unquoted(text: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'u' => {
                    let hex: String = chars.by_ref().skip(1).take_while(|c| *c != '}').collect();
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                }
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A value written as a session writes a string.
    fn quoted(value: &str) -> String {
        let mut out = String::from("\"");
        for c in value.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                c => out.push(c),
            }
        }
        out.push('"');
        out
    }

    fn session_with(profile: &Profile) -> String {
        let state = quoted(&serde_json::to_string(profile).unwrap());
        format!(
            "version 3\nsignal-chains (\n    {{owner {{track 2}}, name \"Bass\", lanes ({{name \"Main\", blocks ({{id \"1\", name \"Signal\", bypass false, kind {{signal \"signal\"}}, state {state}}})}})}}\n)\n"
        )
    }

    #[test]
    fn a_sessions_rig_is_its_profile_and_patches() {
        let profile = signal_performance::worship_bass("captures");
        let rig = rig_in_session(&session_with(&profile));
        let SongRig::Rig { profile: name, patches } = rig else {
            panic!("a rig")
        };
        assert_eq!(name, profile.name);
        assert_eq!(patches.len(), profile.stacks.iter().map(|stack| stack.patches.len()).sum::<usize>());
        assert!(!patches.is_empty());
    }

    #[test]
    fn a_session_with_no_signal_fx_has_no_rig() {
        let text = "signal-chains (\n    {owner {track 1}, lanes ({blocks ({id \"1\", kind {signal \"synth\"}, state \"x\"})})}\n)\n";
        assert_eq!(rig_in_session(text), SongRig::NoRig);
        assert_eq!(rig_in_session(""), SongRig::NoRig);
    }

    #[test]
    fn a_followed_song_swaps_the_rig_only_when_one_plays_and_the_song_has_its_own() {
        let bass = signal_performance::worship_bass("captures");
        let mut other = bass.clone();
        other.name = "Other".into();
        assert_eq!(
            rig_to_play(None, Some(bass.clone())),
            None,
            "no rig playing: Load starts one, nothing else"
        );
        assert_eq!(rig_to_play(Some(&bass), None), None, "a song with no rig leaves it");
        assert_eq!(rig_to_play(Some(&bass), Some(bass.clone())), None, "the same rig plays on");
        assert_eq!(rig_to_play(Some(&bass), Some(other.clone())), Some(other));
    }

    #[test]
    fn escapes_are_undone() {
        assert_eq!(unquoted(r#"a\"b\\c\nd" tail"#).as_deref(), Some("a\"b\\c\nd"));
        assert_eq!(unquoted(r#"x\u{e9}y""#).as_deref(), Some("xéy"));
        assert_eq!(unquoted("never closed"), None);
    }
}
