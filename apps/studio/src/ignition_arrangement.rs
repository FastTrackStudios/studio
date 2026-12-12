//! Ignition's arrangement on a laptop (`LightsView`'s `arrangement`): the
//! song the engine has, as the shared arrangement (`song-arrangement`)
//! draws it: the reference's waveform, the sections and markers, then the
//! song's lighting lanes (`lighting-lane`). Its transport is the engine's:
//! play, pause, seek, and loop the section under the playhead.

use std::rc::Rc;
use std::sync::Arc;

use dioxus::prelude::*;
use project::ProjectState;
use song_arrangement::{Arrangement, Ask, SongArrangement};
use song_base::{Reference, Section, SongBase};
use timeline_lanes::bands::Marker;
use transport::TransportAction;

use crate::screen::Screen;

/// The song base of `project`: its sections, tempo map and every audio
/// clip on its reference tracks (as `song-base-project` reads it, which
/// only an assembly may name).
#[must_use]
pub fn base_of(project: &ProjectState) -> SongBase {
    let sections: Vec<Section> = song_base::sections(&project.marks)
        .into_iter()
        .map(|region| Section { name: region.name.clone(), colour: region.color, start: region.start, end: region.end })
        .collect();
    let tracks = song_base::reference_tracks(&project.tracks);
    let mut reference: Vec<Reference> = project
        .items
        .all()
        .iter()
        .filter(|item| tracks.contains(&item.track) && item.kind == audio_item::KIND && !item.muted)
        .filter_map(|item| audio_item::AudioItem::from_data(&item.data).map(|audio| Reference { source: audio.source.0, at: item.position, length: item.length, offset: item.offset }))
        .collect();
    reference.sort_by(|a, b| a.at.total_cmp(&b.at));
    let start = sections.first().map_or(0.0, |section| section.start.min(0.0));
    SongBase { start, end: project.end(), sections, tempo: project.tempo.clone(), reference }
}

/// The markers of `project` as the markers band draws them.
#[must_use]
pub fn markers_of(project: &ProjectState) -> Vec<Marker> {
    project.marks.markers().iter().map(|marker| Marker { name: marker.name.clone(), at: marker.at, colour: marker.color }).collect()
}

/// What the arrangement draws for `project`, its reference's peaks from
/// `peaks` (asked by source).
#[must_use]
pub fn arrangement_of(project: &ProjectState, peaks: &dyn Fn(&str) -> Option<Arc<media::MediaPeaks>>) -> Arrangement {
    let base = base_of(project);
    let lighting = lighting_lane::lanes(lighting_lane::Show { items: project.items.all(), tracks: project.tracks.all(), show: &project.show, tempo: &project.tempo });
    Arrangement::of(&base, markers_of(project), peaks, lighting)
}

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
        Ask::Loop { start, end } => vec![TransportAction::SetLoopRange { start, end }, TransportAction::SetLooping { on: true }, TransportAction::Seek { seconds: start }],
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
        let peaks = |source: &str| stores.as_ref().and_then(|(store, _)| media::PeakStore::peaks(&**store, media::MediaId(source.to_owned())));
        Rc::new(arrangement_of(&project.read(), &peaks))
    });
    let position = use_memo(move || f64::from(playhead()));
    let shown = transport.read().clone();
    let following = !matches!(crate::link_mode::mode(&screen.link.read()), crate::link_mode::Mode::Local | crate::link_mode::Mode::Detached);
    let offset = *screen.link_offset.read();
    let words = following.then(|| if offset.abs() < 0.05 { "in sync".to_owned() } else { format!("{offset:+.0} ms") });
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
                    match nudged(ms, following, *asking.link_offset.peek(), f64::from(*asking.playhead.peek())) {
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
            [TransportAction::SetLoopRange { start: 8.0, end: 24.0 }, TransportAction::SetLooping { on: true }, TransportAction::Seek { seconds: 8.0 }]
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

    #[test]
    fn an_empty_project_has_the_reference_lane_and_no_lighting() {
        let made = arrangement_of(&ProjectState::default(), &|_| None);
        assert_eq!(made.lanes.iter().map(|lane| lane.name.as_str()).collect::<Vec<_>>(), ["Reference"]);
    }
}
