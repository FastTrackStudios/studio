//! Ignition's arrangement on a laptop (the `arrangement` of `ignition-pages`): the
//! song the engine has, as `ignition-arrangement` makes it (the reference's
//! waveform, the sections and markers, then the song's lighting lanes). Its
//! transport is the engine's:
//! play, pause, seek, and loop the section under the playhead.

use std::rc::Rc;

use dioxus::prelude::*;
use ignition_arrangement::arrangement_of;
use song_arrangement::{Ask, SongArrangement};
use transport::TransportAction;

use crate::screen::Screen;

/// What a nudge of `ms` does: following an outside player, its follow
/// offset moved (a larger offset: the lights later); on Ignition's own
/// clock, a seek by as much from `at`.
#[derive(Debug, Clone, PartialEq)]
pub enum Nudged {
    Offset(f64),
    Seek(f64),
}

/// A nudge of `ms` from the follow offset `offset_ms`, or from the
/// playhead `at` when not `following`.
#[must_use]
pub fn nudged(ms: f64, following: bool, offset_ms: f64, at: f64) -> Nudged {
    if following {
        Nudged::Offset((offset_ms + ms).clamp(-transport_link::FOLLOW_OFFSET_MAX_MS, transport_link::FOLLOW_OFFSET_MAX_MS))
    } else {
        Nudged::Seek((at + ms / 1_000.0).max(0.0))
    }
}

/// What an [`Ask`] is as the engine's transport actions (a nudge isn't
/// one alone: [`nudged`]).
#[must_use]
pub fn transport_of(ask: Ask) -> Vec<TransportAction> {
    match ask {
        Ask::Nudge { .. } => Vec::new(),
        Ask::Seek(seconds) => vec![TransportAction::Seek { seconds: seconds.max(0.0) }],
        Ask::Play => vec![TransportAction::Play],
        // Stop stays where the playhead is: the app's own Play/Pause.
        Ask::Pause => vec![TransportAction::Stop],
        Ask::Loop { start, end } => vec![
            TransportAction::SetLoopRange { start, end },
            TransportAction::SetLooping { on: true },
            TransportAction::Seek { seconds: start },
        ],
        Ask::Unloop => vec![TransportAction::SetLooping { on: false }],
    }
}

/// The engine's song as its arrangement, its presses the engine's
/// transport.
#[component]
pub fn IgnitionArrangement() -> Element {
    let screen: Screen = use_context();
    let (project, peaks_version, playhead, transport) = (screen.project, screen.peaks, screen.playhead, screen.transport);
    let stores = screen.peak_store();
    let arrangement = use_memo(move || {
        // Made again when a waveform's peaks arrive.
        let _ = peaks_version();
        let peaks = |source: &str| {
            stores
                .as_ref()
                .and_then(|(store, _)| media::PeakStore::peaks(&**store, media::MediaId(source.to_owned())))
        };
        Rc::new(arrangement_of(&project.read(), &peaks))
    });
    let position = use_memo(move || f64::from(playhead()));
    let shown = *transport.read();
    let following = !matches!(
        crate::link_mode::mode(&screen.link.read()),
        crate::link_mode::Mode::Local | crate::link_mode::Mode::Detached
    );
    let offset = *screen.link_offset.read();
    let words = following.then(|| {
        if offset.abs() < 0.05 {
            "in sync".to_owned()
        } else {
            format!("{offset:+.0} ms")
        }
    });
    let asking = screen.clone();
    let keyed = screen.clone();
    rsx! {
        // A key on its way to the window: the arrangement's bindings (Space
        // plays and stops, the arrows, markers, undo), as Session's has them.
        div { style: "display:contents;", onkeydown: move |_| keyed.key_in(key_bindings::Context::Main),
        SongArrangement {
            arrangement,
            position,
            playing: shown.playing,
            looping: shown.looping,
            nudged: words,
            on_ask: move |ask: Ask| {
                if let Ask::Nudge { ms } = ask {
                    // The offset let go of before it's set.
                    let to = nudged(ms, following, *asking.link_offset.peek(), f64::from(*asking.playhead.peek()));
                    match to {
                        Nudged::Offset(ms) => asking.set_follow_offset(ms),
                        Nudged::Seek(seconds) => asking.run_action(TransportAction::Seek { seconds }.into()),
                    }
                    return;
                }
                for action in transport_of(ask) {
                    asking.run_action(action.into());
                }
            },
        }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loop_marks_the_range_turns_looping_on_and_starts_it() {
        assert_eq!(
            transport_of(Ask::Loop { start: 8.0, end: 24.0 }),
            [
                TransportAction::SetLoopRange { start: 8.0, end: 24.0 },
                TransportAction::SetLooping { on: true },
                TransportAction::Seek { seconds: 8.0 }
            ]
        );
        assert_eq!(transport_of(Ask::Seek(-2.0)), [TransportAction::Seek { seconds: 0.0 }]);
        assert_eq!(transport_of(Ask::Unloop), [TransportAction::SetLooping { on: false }]);
    }

    #[test]
    fn a_nudge_moves_the_follow_offset_when_following_else_the_playhead() {
        assert_eq!(nudged(20.0, true, 10.0, 5.0), Nudged::Offset(30.0));
        assert_eq!(nudged(-20.0, false, 10.0, 5.0), Nudged::Seek(4.98));
        assert_eq!(nudged(-20.0, false, 0.0, 0.01), Nudged::Seek(0.0));
    }
}
