//! The song strip under the rig screen's top bar: old Signal's gig shell
//! `GigProgress` (`apps/signal/desktop/src/gig/shell.rs`, the iPad rig's
//! "progress" slot), its frame and CSS as they were: ⏮, the song's number
//! and title over its key and tempo, the clock, the song's bar, its length,
//! ⏭. The bar is Session's and Ignition's own (`progress_view::ProgressBar`,
//! which ports the same `SongProgressBar` old Signal borrowed from Session).
//!
//! What the bar shows ([`bar_song`]): the song's session sections when its
//! session has them, else the cue sheet's sections laid along the song in
//! turn. Where it is: the host's position when it follows a transport, else
//! the start of the section on. A tap on the bar is the section there
//! ([`section_at`]), played as the pedal plays it.

use dioxus::prelude::*;
use marker::{MarkId, Marks, Region};
use project::ProjectState;
use signal_live_view::tokens::{FONT, INK, INK_2, INK_3, RULE, SHEET};

use crate::host::SongSection;

/// The colours old Signal gave sections that have none of their own, in
/// turn (the gig shell's `SECTION_COLOURS`).
const SECTION_COLOURS: [u32; 8] = [0x2563eb, 0x7c3aed, 0x0d9488, 0xc2410c, 0xbe185d, 0x4d7c0f, 0x0369a1, 0xa16207];

/// How long a cue section is laid when the song's length isn't known.
const SECTION_SECONDS: f64 = 30.0;

/// The song on the bar, and where each of its cue sections starts on it
/// (seconds).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct BarSong {
    pub project: ProjectState,
    pub starts: Vec<f64>,
}

/// The bar's song: `session`'s own sections when it has some (each cue
/// section at the session's section of its name, in order, else its place),
/// else the cue `sections` laid in turn over the song's `length` (each
/// [`SECTION_SECONDS`] when it's unknown).
#[must_use]
pub fn bar_song(session: Option<&ProjectState>, sections: &[SongSection], length: Option<f64>) -> BarSong {
    if let Some(session) = session {
        let regions = progress_view_model::song(session).sections;
        if !regions.is_empty() {
            let mut from = 0;
            let starts = sections
                .iter()
                .enumerate()
                .map(|(k, section)| {
                    let named = regions.iter().enumerate().skip(from).find(|(_, region)| region.name.eq_ignore_ascii_case(section.name.trim()));
                    match named {
                        Some((at, region)) => {
                            from = at + 1;
                            region.start
                        }
                        None => regions.get(k).map_or(0.0, |region| region.start),
                    }
                })
                .collect();
            return BarSong {
                project: session.clone(),
                starts,
            };
        }
    }
    if sections.is_empty() {
        return BarSong::default();
    }
    let count = sections.len() as f64;
    let each = length.filter(|length| *length > 0.0).map_or(SECTION_SECONDS, |length| length / count);
    let starts: Vec<f64> = (0..sections.len()).map(|k| k as f64 * each).collect();
    let regions = sections.iter().zip(&starts).enumerate().map(|(k, (section, start))| Region {
        color: Some(SECTION_COLOURS[k % SECTION_COLOURS.len()]),
        ..Region::new(MarkId(k as u64 + 1), *start, start + each, section.name.clone())
    });
    BarSong {
        project: ProjectState {
            marks: Marks::from_parts([], regions, []),
            ..ProjectState::default()
        },
        starts,
    }
}

/// The cue section a tap at `seconds` plays: the last to start at or
/// before it (the first, before them all).
#[must_use]
pub fn section_at(starts: &[f64], seconds: f64) -> Option<usize> {
    if starts.is_empty() {
        return None;
    }
    Some(starts.iter().rposition(|start| *start <= seconds + 1e-6).unwrap_or(0))
}

/// Where the playhead stands: the host's position when it has one, else
/// the start of cue section `on`.
#[must_use]
pub fn playhead(position: Option<f64>, starts: &[f64], on: Option<usize>) -> f64 {
    position.unwrap_or_else(|| on.and_then(|k| starts.get(k)).copied().unwrap_or(0.0))
}

/// A clock: `m:ss` (old Signal's gig `clock`).
#[must_use]
pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0).floor() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// A tempo as the strip says it: "140 bpm".
#[must_use]
pub fn tempo_text(bpm: f64) -> String {
    format!("{bpm:.0} bpm")
}

const PREV: &str = "M3 3h2v12H3ZM15 3v12L6 9Z";
const NEXT: &str = "M13 3h2v12h-2ZM3 3v12l9-6Z";

/// An 18-unit icon, filled.
#[component]
fn Icon(d: &'static str, ink: &'static str) -> Element {
    rsx! {
        svg { width: "18", height: "18", view_box: "0 0 18 18", style: "display: block; flex-shrink: 0;",
            path { d: "{d}", fill: "{ink}" }
        }
    }
}

/// The strip (old `GigProgress`): song `number`. `title` and its `facts`
/// (key · tempo), the clock at `playhead` of the song's `length`, the bar
/// of `project`; ⏮ ⏭ are `on_step(-1 | 1)`, a tap on the bar `on_seek`.
#[component]
pub fn SongStrip(
    number: Option<usize>,
    title: Option<String>,
    facts: String,
    project: ReadSignal<ProjectState>,
    playhead: ReadSignal<f32>,
    length: f64,
    on_seek: Callback<f64>,
    on_step: EventHandler<isize>,
) -> Element {
    let small = "height: 36px; width: 36px; flex-shrink: 0; display: flex; align-items: center; justify-content: center; \
                 border: none; border-radius: 6px; background: rgba(255,255,255,0.06); cursor: pointer;";
    let Some(title) = title else {
        return rsx! {
            div { "data-signal-strip": "none", style: "flex-shrink: 0; height: 40px; display: flex; align-items: center; padding: 0 16px; \
                          border-bottom: 1px solid {RULE}; background: {SHEET}; color: {INK_3}; font-size: 13px; font-family: {FONT};",
                "Pick a song in Setlist — its sections show here."
            }
        };
    };
    let number = number.map(|n| format!("{n}. ")).unwrap_or_default();
    rsx! {
        div { "data-signal-strip": "song", style: "flex-shrink: 0; display: flex; align-items: center; gap: 10px; padding: 4px 12px; \
                      border-bottom: 1px solid {RULE}; background: {SHEET}; font-family: {FONT};",
            button { style: small, "aria-label": "Previous song", "data-signal-strip-step": "back", onclick: move |_| on_step.call(-1),
                Icon { d: PREV, ink: INK }
            }
            div { style: "flex-shrink: 0; width: 170px; display: flex; flex-direction: column; gap: 1px; overflow: hidden;",
                span { "data-signal-strip-title": "", style: "font-size: 14px; font-weight: 750; color: {INK}; white-space: nowrap; overflow: hidden;",
                    "{number}{title}"
                }
                span { style: "font-size: 11px; color: #fde68a; white-space: nowrap; overflow: hidden;", "{facts}" }
            }
            span { style: "font-size: 13px; color: {INK}; font-variant-numeric: tabular-nums; min-width: 40px; text-align: right;", "{clock(f64::from(playhead()))}" }
            div { style: "flex: 1; min-width: 0;",
                progress_view::ProgressBar { project, playhead, on_seek, height: "2.75rem".to_owned(), compact: true }
            }
            span { style: "font-size: 13px; color: {INK_2}; font-variant-numeric: tabular-nums; min-width: 40px;", "{clock(length)}" }
            button { style: small, "aria-label": "Next song", "data-signal-strip-step": "on", onclick: move |_| on_step.call(1),
                Icon { d: NEXT, ink: INK }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cues(names: &[&str]) -> Vec<SongSection> {
        names
            .iter()
            .map(|name| SongSection {
                name: (*name).to_owned(),
                patch: String::new(),
            })
            .collect()
    }

    fn session(regions: &[(&str, f64, f64)]) -> ProjectState {
        let regions = regions.iter().enumerate().map(|(k, (name, start, end))| Region::new(MarkId(k as u64 + 1), *start, *end, *name));
        ProjectState {
            marks: Marks::from_parts([], regions, []),
            ..ProjectState::default()
        }
    }

    #[test]
    fn the_cue_sections_lie_in_turn_along_the_song_when_its_session_has_none() {
        let bar = bar_song(None, &cues(&["Intro", "Verse", "Chorus"]), Some(90.0));
        assert_eq!(bar.starts, [0.0, 30.0, 60.0]);
        let song = progress_view_model::song(&bar.project);
        assert_eq!(song.sections.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Intro", "Verse", "Chorus"]);
        assert_eq!(bar_song(None, &cues(&["A", "B"]), None).starts, [0.0, SECTION_SECONDS], "unknown length: each its own stretch");
        assert_eq!(bar_song(None, &[], Some(90.0)), BarSong::default(), "no sections, nothing on the bar");
    }

    #[test]
    fn the_sessions_sections_are_the_bar_and_each_cue_lands_on_its_name() {
        let own = session(&[("Intro", 0.0, 8.0), ("Verse", 8.0, 40.0), ("Chorus", 40.0, 70.0), ("Verse", 70.0, 100.0)]);
        let bar = bar_song(Some(&own), &cues(&["Intro", "Verse", "Chorus", "Verse", "Outro"]), Some(200.0));
        assert_eq!(bar.project, own);
        assert_eq!(bar.starts, [0.0, 8.0, 40.0, 70.0, 0.0], "names in order; one not in the session at its place, else the start");
        let empty = ProjectState::default();
        assert_eq!(bar_song(Some(&empty), &cues(&["A"]), Some(10.0)).starts, [0.0], "a session with no sections: the cue sheet's");
    }

    #[test]
    fn a_tap_plays_the_section_there_and_the_playhead_stands_at_the_section_on() {
        let starts = [0.0, 30.0, 60.0];
        assert_eq!(section_at(&starts, 45.0), Some(1));
        assert_eq!(section_at(&starts, 60.0), Some(2));
        assert_eq!(section_at(&starts, 500.0), Some(2));
        assert_eq!(section_at(&[], 5.0), None);
        assert_eq!(playhead(None, &starts, Some(2)), 60.0);
        assert_eq!(playhead(Some(12.5), &starts, Some(2)), 12.5, "a transport's position wins");
        assert_eq!(playhead(None, &starts, None), 0.0);
    }

    #[test]
    fn the_clock_and_the_tempo_read_as_old_signals() {
        assert_eq!(clock(0.0), "0:00");
        assert_eq!(clock(125.9), "2:05");
        assert_eq!(tempo_text(140.0), "140 bpm");
    }
}
