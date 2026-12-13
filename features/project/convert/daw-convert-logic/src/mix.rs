//! A track's mixer state: fader, pan, and the plug-ins listed for its notes.

use std::fmt::Write as _;

use logic::tracks::Plugin;

/// The linear gain of a Logic fader position (0 to 127).
///
/// Position 90, where Logic starts a new track, is 0 dB, and 0 is off. The
/// format specification gives no fader law, so the positions between are an
/// approximation (a square law, `(position / 90)²`): exact at the default,
/// near it elsewhere.
pub(crate) fn gain(fader: u8) -> f64 {
    (f64::from(fader) / 90.0).powi(2)
}

/// A Logic pan position (0 hard left, 64 centre, 127 hard right) as REAPER's -1 to 1.
pub(crate) fn pan(position: u8) -> f64 {
    let from_centre = f64::from(position) - 64.0;
    (if from_centre >= 0.0 {
        from_centre / 63.0
    } else {
        from_centre / 64.0
    })
    .clamp(-1.0, 1.0)
}

/// The track's notes: the plug-ins it had in Logic, in slot order, since none is converted.
pub(crate) fn plugin_notes(plugins: &[Plugin]) -> Option<String> {
    if plugins.is_empty() {
        return None;
    }
    let mut text = String::from("Plug-ins in Logic (not converted):");
    for (i, plugin) in plugins.iter().enumerate() {
        let name = if plugin.name.is_empty() {
            "(unnamed)"
        } else {
            plugin.name.as_str()
        };
        let _ = write!(text, "\n{}. {name}", i + 1);
        match &plugin.audio_unit {
            Some([kind, subtype, maker]) => {
                let _ = write!(text, " (Audio Unit {kind}/{subtype}/{maker})");
            }
            None => text.push_str(" (Logic)"),
        }
        if !plugin.preset.is_empty() {
            let _ = write!(text, ", preset {}", plugin.preset);
        }
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_fader_is_unity_and_zero_is_off() {
        assert_eq!(gain(90), 1.0);
        assert_eq!(gain(0), 0.0);
        assert!(gain(127) > 1.0 && gain(45) < 1.0);
    }

    #[test]
    fn pan_runs_from_hard_left_through_centre_to_hard_right() {
        assert_eq!((pan(0), pan(64), pan(127)), (-1.0, 0.0, 1.0));
        assert!(pan(32) < 0.0 && pan(96) > 0.0);
    }

    #[test]
    fn plugins_are_listed_for_the_notes_in_order() {
        let plugin = |name: &str, unit: Option<[&str; 3]>, preset: &str| Plugin {
            strip: 0,
            slot: 0,
            name: name.to_owned(),
            native: unit.is_none(),
            audio_unit: unit.map(|u| u.map(str::to_owned)),
            preset: preset.to_owned(),
        };
        let notes = plugin_notes(&[
            plugin("Channel EQ", None, ""),
            plugin("AmpliTube 5", Some(["aumu", "AT5s", "IKMM"]), "Clean.aupreset"),
        ]);
        assert_eq!(
            notes.as_deref(),
            Some(
                "Plug-ins in Logic (not converted):\n1. Channel EQ (Logic)\n2. AmpliTube 5 (Audio Unit aumu/AT5s/IKMM), preset Clean.aupreset"
            )
        );
        assert_eq!(plugin_notes(&[]), None);
    }
}
