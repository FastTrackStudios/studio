//! What each press of the transport bar does, as a value: the screen asks
//! [`press`] and runs what it says, so every press is testable without a
//! window (old Studio's `transport_action`, `daw-view/src/actions.rs:148`
//! at `6985ad98f`, and its progress panel's back and forward,
//! `panels/src/progress.rs:211`).
//!
//! - **Play** plays, or stops what plays.
//! - **Loop** turns looping on or off.
//! - **Record** and **Arm** go to the recorder and the armed tracks (the
//!   screen's own: they aren't transport actions).
//! - **Back** goes to the start of the section the playhead is in, or,
//!   within a second of that start, of the section before (a second press
//!   of a back button); before the first section, to the start.
//! - **Forward** goes to the start of the next section; after the last, to
//!   the song's end (old Studio's progress panel went on to the next song
//!   of a set: this window plays one song, so it goes where the old `End`
//!   press did, `SESSION_GO_TO_END`).

use marker::Region;
use transport::TransportAction;

/// A button of the transport bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    PlayPause,
    /// Play; pressed while playing, back to where this playback started,
    /// still playing (Logic's).
    Play,
    Loop,
    Record,
    Arm,
    Back,
    Forward,
}

/// What a press does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Does {
    /// A transport action, run as one.
    Transport(TransportAction),
    /// Start or stop recording (the recorder's).
    ToggleRecording,
    /// Arm the selected tracks, or disarm them (the mixer's).
    ToggleArm,
}

/// How close to a section's start, in seconds, a Back counts as a second
/// press: to the section before.
pub const AGAIN: f64 = 1.0;

/// The song as the bar's presses read it.
#[derive(Debug, Clone, Copy)]
pub struct Song<'a> {
    pub playing: bool,
    pub looping: bool,
    /// Where the playhead is, seconds.
    pub at: f64,
    /// Where this playback started, seconds (while playing).
    pub started: f64,
    /// Its sections, the project's regions, in any order.
    pub sections: &'a [Region],
    /// Where it ends, seconds (`ProjectState::end`).
    pub end: f64,
}

/// What `pressed` does to `song`.
pub fn press(pressed: Press, song: &Song<'_>) -> Does {
    let seek = |seconds: f64| Does::Transport(TransportAction::Seek { seconds: seconds.max(0.0) });
    match pressed {
        Press::PlayPause if song.playing => Does::Transport(TransportAction::Stop),
        Press::PlayPause => Does::Transport(TransportAction::Play),
        Press::Play if song.playing => seek(song.started),
        Press::Play => Does::Transport(TransportAction::Play),
        Press::Loop => Does::Transport(TransportAction::SetLooping { on: !song.looping }),
        Press::Record => Does::ToggleRecording,
        Press::Arm => Does::ToggleArm,
        Press::Back => seek(back(song)),
        Press::Forward => seek(forward(song)),
    }
}

/// The sections' starts, in order, each once.
fn starts(sections: &[Region]) -> Vec<f64> {
    let mut starts: Vec<f64> = sections.iter().map(|region| region.start).collect();
    starts.sort_by(f64::total_cmp);
    starts.dedup();
    starts
}

fn back(song: &Song<'_>) -> f64 {
    let starts = starts(song.sections);
    // The last section that started at or before the playhead.
    let Some(this) = starts.iter().rposition(|start| *start <= song.at) else {
        return 0.0;
    };
    if song.at - starts[this] >= AGAIN {
        return starts[this];
    }
    this.checked_sub(1).map_or(0.0, |before| starts[before])
}

fn forward(song: &Song<'_>) -> f64 {
    // A seek lands on a sample, a hair before the line it was to.
    starts(song.sections)
        .into_iter()
        .find(|start| *start > song.at + 0.001)
        .unwrap_or(song.end)
}

/// The bars a loop spans when nothing says where it goes: the first four.
pub const DEFAULT_LOOP_BARS: f64 = 4.0;

/// Where a loop turned on goes, seconds: the time selection, if there is
/// one; else the range it had; else the first [`DEFAULT_LOOP_BARS`] bars at
/// `bpm` (quarter notes) in `numerator`/`denominator`, so Loop always has a
/// range to loop (the owner, 2026-12-15).
pub fn loop_range(selection: Option<(f64, f64)>, current: Option<(f64, f64)>, bpm: f64, numerator: u16, denominator: u16) -> (f64, f64) {
    let real = |range: &(f64, f64)| range.1 - range.0 >= 0.01;
    if let Some(range) = selection.filter(real).or(current.filter(real)) {
        return range;
    }
    let quarters_a_bar = f64::from(numerator) * 4.0 / f64::from(denominator.max(1));
    (0.0, DEFAULT_LOOP_BARS * quarters_a_bar * 60.0 / bpm.max(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loop_takes_the_selection_then_its_range_then_four_bars() {
        assert_eq!(
            loop_range(Some((2.0, 6.0)), Some((0.0, 8.0)), 120.0, 4, 4),
            (2.0, 6.0),
            "the selection wins"
        );
        assert_eq!(loop_range(None, Some((0.0, 8.0)), 120.0, 4, 4), (0.0, 8.0), "else the range it had");
        assert_eq!(
            loop_range(Some((3.0, 3.0)), None, 120.0, 4, 4),
            (0.0, 8.0),
            "an empty selection isn't one: four bars of 4/4 at 120 are 8 s"
        );
        assert_eq!(loop_range(None, None, 90.0, 6, 8), (0.0, 8.0), "four bars of 6/8 at 90 are 8 s");
    }
    use marker::MarkId;

    fn section(id: u64, start: f64, end: f64) -> Region {
        Region {
            id: MarkId(id),
            start,
            end,
            name: format!("section {id}"),
            color: None,
            lane: None,
            number: None,
        }
    }

    fn song(at: f64, sections: &[Region]) -> Song<'_> {
        Song {
            playing: false,
            looping: false,
            at,
            started: 0.0,
            sections,
            end: 60.0,
        }
    }

    fn seek(seconds: f64) -> Does {
        Does::Transport(TransportAction::Seek { seconds })
    }

    /// Old `every_transport_press_runs_an_action` (`studio-engine`
    /// `actions/mod.rs:176`): every press of the bar does something, and
    /// what it does is a transport action or the recorder's or the arming's
    /// own. (Old Studio checked each ran an id on the action list; a
    /// `TransportAction` is that list's transport group here.)
    #[test]
    fn every_transport_press_runs_an_action() {
        let sections = [section(1, 10.0, 20.0), section(2, 20.0, 40.0)];
        for playing in [false, true] {
            for looping in [false, true] {
                let at = Song {
                    playing,
                    looping,
                    ..song(25.0, &sections)
                };
                for pressed in [
                    Press::PlayPause,
                    Press::Play,
                    Press::Loop,
                    Press::Record,
                    Press::Arm,
                    Press::Back,
                    Press::Forward,
                ] {
                    let does = press(pressed, &at);
                    let valid = match does {
                        Does::Transport(action) => transport::TransportState {
                            playing,
                            ..transport::TransportState::new(time::SampleRate::constant(48_000), 120.0)
                        }
                        .apply(
                            match action {
                                // A loop needs a range to turn on: a song's has one.
                                TransportAction::SetLooping { .. } => TransportAction::SetLooping { on: false },
                                other => other,
                            },
                            0,
                        )
                        .is_ok(),
                        Does::ToggleRecording | Does::ToggleArm => true,
                    };
                    assert!(
                        valid,
                        "{pressed:?} ({playing}, {looping}) does {does:?}, which the transport refuses"
                    );
                }
            }
        }
    }

    #[test]
    fn play_plays_and_stops_and_loop_turns_looping_over() {
        let sections = [];
        let stopped = song(0.0, &sections);
        assert_eq!(press(Press::PlayPause, &stopped), Does::Transport(TransportAction::Play));
        assert_eq!(
            press(Press::PlayPause, &Song { playing: true, ..stopped }),
            Does::Transport(TransportAction::Stop)
        );
        assert_eq!(press(Press::Play, &stopped), Does::Transport(TransportAction::Play));
        let playing = Song {
            playing: true,
            at: 31.5,
            started: 12.0,
            ..stopped
        };
        assert_eq!(
            press(Press::Play, &playing),
            Does::Transport(TransportAction::Seek { seconds: 12.0 }),
            "play again: back to where it started, playing"
        );
        assert_eq!(
            press(Press::Loop, &stopped),
            Does::Transport(TransportAction::SetLooping { on: true })
        );
        assert_eq!(
            press(Press::Loop, &Song { looping: true, ..stopped }),
            Does::Transport(TransportAction::SetLooping { on: false })
        );
        assert_eq!(press(Press::Record, &stopped), Does::ToggleRecording);
        assert_eq!(press(Press::Arm, &stopped), Does::ToggleArm);
    }

    #[test]
    fn forward_a_hair_before_a_line_goes_past_it() {
        let sections = [section(1, 10.0, 20.0), section(2, 20.0, 40.0)];
        assert_eq!(press(Press::Forward, &song(9.999_99, &sections)), seek(20.0));
    }

    #[test]
    fn forward_goes_to_the_next_section_and_after_the_last_to_the_end() {
        let sections = [section(2, 20.0, 40.0), section(1, 10.0, 20.0)];
        assert_eq!(
            press(Press::Forward, &song(0.0, &sections)),
            seek(10.0),
            "before the first: the first"
        );
        assert_eq!(press(Press::Forward, &song(10.0, &sections)), seek(20.0), "on a start: the next");
        assert_eq!(
            press(Press::Forward, &song(25.0, &sections)),
            seek(60.0),
            "in the last: the song's end"
        );
        assert_eq!(press(Press::Forward, &song(5.0, &[])), seek(60.0), "no sections: the song's end");
    }

    #[test]
    fn back_goes_to_this_sections_start_and_again_within_a_second_to_the_one_before() {
        let sections = [section(1, 10.0, 20.0), section(2, 20.0, 40.0)];
        assert_eq!(press(Press::Back, &song(25.0, &sections)), seek(20.0), "this section's start");
        assert_eq!(
            press(Press::Back, &song(20.5, &sections)),
            seek(10.0),
            "within a second of it: the one before"
        );
        assert_eq!(
            press(Press::Back, &song(10.2, &sections)),
            seek(0.0),
            "the first, just started: the start"
        );
        assert_eq!(press(Press::Back, &song(5.0, &sections)), seek(0.0), "before the first: the start");
    }
}
