//! The palette read from the app's look.
//!
//! The art in this crate draws with a [`Theme`]; while the app runs, that
//! theme is the window's look (`theme::look::Look`, switched at run time)
//! seen through this crate's vocabulary. [`Theme::default`] stays the
//! authored REAPER palette the theme exports are generated from.

use ::theme::look::{self, Look};

use crate::theme::{Chrome, Color, Editor, Metrics, Signal, Theme};

fn color(c: look::Color) -> Color {
    Color::rgba(c.r, c.g, c.b, c.a)
}

impl From<&Look> for Theme {
    fn from(look: &Look) -> Theme {
        let (chrome, states, meters, midi) = (&look.chrome, &look.states, &look.meters, &look.midi);
        Theme {
            name: look.title.clone(),
            chrome: Chrome {
                surface: color(chrome.surface),
                surface_raised: color(chrome.surface_raised),
                surface_sunken: color(chrome.surface_sunken),
                border: color(chrome.border),
                text: color(chrome.text),
                text_dim: color(chrome.text_dim),
                text_faint: color(chrome.text_faint),
                accent: color(chrome.accent),
                selected: color(chrome.selected),
                hardware: color(chrome.hardware),
                hardware_edge: color(chrome.hardware_edge),
                hardware_mark: color(chrome.hardware_mark),
            },
            signal: Signal {
                meter_safe: color(meters.safe),
                meter_warn: color(meters.warn),
                meter_danger: color(meters.danger),
                solo: color(states.solo),
                mute: color(states.mute),
                rec: color(states.rec),
                peaks: color(look.items.peaks),
                playhead: color(look.arrange.playhead),
                neutral_track: color(look.tracks.none),
            },
            editor: Editor {
                row_white: color(midi.row_white),
                row_black: color(midi.row_black),
                octave_line: color(midi.octave_line),
                grid_beat: color(midi.grid_beat),
                grid_sub: color(midi.grid_sub),
                gutter: color(midi.gutter),
                key_white: color(midi.key_white),
                key_black: color(midi.key_black),
                zone: color(midi.zone),
                microtonal: color(midi.microtonal),
                razor: color(midi.razor),
                pitch_classes: look.hues.pitch.iter().copied().map(color).collect(),
            },
            metrics: Metrics { radius: look.radii.control, track_tint: look.tracks.tint, dim_unselected: look.tracks.dim },
            overrides: Default::default(),
        }
    }
}

/// The palette this component draws with: the window's look. Reading it
/// subscribes the component to a switch of look.
#[must_use]
#[track_caller]
pub fn use_palette() -> Theme {
    Theme::from(&*::theme::current::use_look())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_palette_is_the_looks_own_colours() {
        let look = Look::fts();
        let palette = Theme::from(&*look);
        assert_eq!(palette.chrome.accent.to_hex(), look.chrome.accent.css());
        assert_eq!(palette.signal.mute.to_hex(), look.states.mute.css());
        assert_eq!(palette.editor.pitch_classes.len(), 12);
    }
}
