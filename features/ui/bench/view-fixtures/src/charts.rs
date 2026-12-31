//! Songs with charts, made up for the tree (no real song's chart, words or
//! chords): each laid over an empty project as a session lays a chart
//! (`chart_apply`: its tempo map, sections, key, and the chart item whose
//! notated MIDI is the chart).

use project::ProjectState;
use timeline::Timeline;

use crate::Fixture;

/// "Morning Lantern": a bar counted in, an intro, two verses with words, a
/// pre-chorus, a chorus a step up (A) with a push and a stop, a bridge
/// with a bar of 7/8, and an outro back in G.
pub const LANTERN: &str = "\
Morning Lantern - Studio
120bpm 4/4 #G

Count 1

IN 4
G
D/F#
Em7
Cmaj7

VS 8
G // D/F# //
Em7
C // 'D //
G
G // D/F# //
Em7
Am7 // D //
G
[lyrics lrc]
@1 Light the lan- @2 tern @3 in the morn- @4 ing
@5 Walk the long road @6 home @7 a- @8 gain

PRE 4
C
D
Em7 // D //
C_2 r2

CH 8 #A
A
E
F#m7
D
A // E/G# //
F#m7
'D // E //
A
[lyrics lrc]
@1 Raise it @2 high @3 let it @4 shine
@5 Ev- @6 ery road @7 leads @8 home

BR 4
Bm7
!T7/8 G_4. A_2
D
E

OUT 4 #G
G
D/F#
C
G
";

/// The chart fixture: "Morning Lantern" laid over an empty project.
pub fn lantern() -> Fixture {
    let mut next = 100;
    let mut fresh = || {
        next += 1;
        next
    };
    let applied =
        chart_apply::apply(LANTERN, "Morning Lantern", &ProjectState::default(), &mut fresh).expect("the made-up song's chart lays out");
    let project = ProjectState::default()
        .apply_all(&applied.actions)
        .expect("the project takes the chart's song");
    Fixture {
        name: "lantern",
        project,
        timeline: Timeline::default(),
        people: Vec::new(),
    }
}

/// "Harbor Lights", the master rhythm chart of keyflow-lang's fixture charts
/// (made up for the tree): sections with notes, pushes, hits, a key and a
/// meter change, a tempo change, dynamics, a hairpin and cues.
pub const HARBOR_LIGHTS: &str = include_str!("../../../../music/keyflow/keyflow-lang/fixtures/charts/harbor-lights.kf");

/// "Paper Boats", the lead sheet of keyflow-lang's fixture charts: a melody
/// with words, for entering notes.
pub const PAPER_BOATS: &str = include_str!("../../../../music/keyflow/keyflow-lang/fixtures/charts/paper-boats.kf");

/// A fixture chart laid over an empty project, its chart item's MIDI the chart.
pub(crate) fn laid(name: &'static str, text: &str, title: &str) -> Fixture {
    let mut next = 100;
    let mut fresh = || {
        next += 1;
        next
    };
    let applied = chart_apply::apply(text, title, &ProjectState::default(), &mut fresh).expect("the fixture chart lays out");
    let project = ProjectState::default()
        .apply_all(&applied.actions)
        .expect("the project takes the chart's song");
    Fixture {
        name,
        project,
        timeline: Timeline::default(),
        people: Vec::new(),
    }
}

/// "Harbor Lights" laid over an empty project.
pub fn harbor_lights() -> Fixture {
    laid("harbor-lights", HARBOR_LIGHTS, "Harbor Lights")
}

/// "Paper Boats" laid over an empty project.
pub fn paper_boats() -> Fixture {
    laid("paper-boats", PAPER_BOATS, "Paper Boats")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_song_has_its_chart_as_midi_and_a_page_to_read() {
        let fixture = lantern();
        let page = chart_editing::page(&fixture.project, "Morning Lantern");
        let names: Vec<&str> = page.sections.iter().map(|section| section.name.as_str()).collect();
        assert_eq!(names.len(), 6, "{names:?}");
        assert_eq!(page.bars().count(), 32);
        assert!(page.bars().any(|bar| bar.key.as_deref() == Some("A")), "the chorus a step up");
        assert!(page.bars().any(|bar| bar.meter_change), "the bar of 7/8");
        assert!(
            page.bars().filter(|bar| bar.lyric.is_some()).count() >= 12,
            "words under the verse and chorus"
        );
        assert!(
            chart_editing::chart_item(&fixture.project).is_some(),
            "the chart is the chart item's MIDI"
        );
    }
}
