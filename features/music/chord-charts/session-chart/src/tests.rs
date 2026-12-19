use chart::ChartAction;
use chart_document::{ChartDocument, Event};
use marker::MarkId;
use project::{ProjectAction, ProjectState};
use song_chart::SongChartAction;

use crate::{edit, heading, open, section_regions, text_of};

const CHART: &str = "Steady - Keyflow\n#G 92bpm 4/4\n\nVS 4\nG\nC // D //\nEm\nD\n\nCH 2\nC\nD\n";

/// A song charted as Session charts one: the chart laid over it, its
/// sections the song's regions.
fn song() -> ProjectState {
    let mut next = 100;
    let applied = chart_apply::apply(CHART, "Steady", &ProjectState::default(), &mut || {
        next += 1;
        next
    })
    .expect("the chart lays out");
    ProjectState::default().apply_all(&applied.actions).expect("the song")
}

fn regions(project: &ProjectState) -> Vec<(String, MarkId)> {
    section_regions(&project.marks)
        .into_iter()
        .map(|region| (region.name.clone(), region.id))
        .collect()
}

fn chord_ids(document: &ChartDocument) -> Vec<(u64, String)> {
    document.chords().map(|(_, chord)| (chord.id.0, chord.symbol.clone())).collect()
}

#[test]
fn a_song_charted_before_it_was_typed_opens_with_its_sections_its_regions() {
    let song = song();
    let document = open(&song).expect("it has a chart");
    let ids: Vec<MarkId> = document.sections.iter().map(|section| section.region).collect();
    assert_eq!(
        ids,
        regions(&song).into_iter().map(|(_, id)| id).collect::<Vec<_>>(),
        "each section is a region, by id"
    );
    assert_eq!(document.sections.len(), 2);
    assert_eq!(
        chord_ids(&document).iter().map(|(_, s)| s.as_str()).collect::<Vec<_>>(),
        ["G", "C", "D", "Em", "D", "C", "D"]
    );
    assert_eq!(open(&ProjectState::default()), None, "a song with no chart has none");
}

#[test]
fn an_edit_is_the_songs_actions_with_the_typed_chart_set_its_ids_kept() {
    let song = song();
    let before = open(&song).expect("a chart");
    let actions = edit(
        &song,
        &ChartAction::SetChord {
            bar: 2,
            beat: 1,
            chord: "Cmaj7".into(),
        },
    )
    .expect("bar 2 has beat 1");
    assert!(
        actions
            .iter()
            .any(|a| matches!(a, ProjectAction::SongChart(SongChartAction::SetDocument { .. }))),
        "{actions:#?}"
    );
    let after = song.apply_all(&actions).expect("the actions run");
    let document = after.chart.document.clone().expect("typed now");
    let (was, now) = (chord_ids(&before), chord_ids(&document));
    assert_eq!(was.len(), now.len());
    assert_eq!(now[1], (was[1].0, "Cmaj7".into()), "the chord changed in place, its id kept");
    assert_eq!(
        now.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        was.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        "every id kept"
    );
    assert_eq!(regions(&after), regions(&song), "the regions untouched");
    // Edited again from the typed chart: the same ids still.
    let again = after
        .apply_all(
            &edit(
                &after,
                &ChartAction::SetChord {
                    bar: 1,
                    beat: 1,
                    chord: "Gmaj7".into(),
                },
            )
            .expect("bar 1"),
        )
        .expect("runs");
    assert_eq!(chord_ids(&again.chart.document.expect("typed"))[0], (was[0].0, "Gmaj7".into()));
}

#[test]
fn a_bar_added_lengthens_its_region_and_every_section_keeps_its_region() {
    let song = song();
    let actions = edit(&song, &ChartAction::AddBar { after: 4 }).expect("after the verse's last bar");
    let after = song.apply_all(&actions).expect("runs");
    let (was, now) = (regions(&song), regions(&after));
    assert_eq!(
        now.iter().map(|(_, id)| *id).collect::<Vec<_>>(),
        was.iter().map(|(_, id)| *id).collect::<Vec<_>>(),
        "the same regions"
    );
    let verse = |p: &ProjectState| section_regions(&p.marks).first().map(|r| r.end - r.start).expect("a verse");
    assert!(
        verse(&after) > verse(&song),
        "the verse is a bar longer: {} → {}",
        verse(&song),
        verse(&after)
    );
    let document = after.chart.document.expect("typed");
    assert_eq!(document.sections[0].bars.len(), 5);
    assert_eq!(
        document.sections.iter().map(|s| s.region).collect::<Vec<_>>(),
        now.iter().map(|(_, id)| *id).collect::<Vec<_>>()
    );
}

#[test]
fn the_text_is_written_from_the_typed_chart_headed_by_its_regions() {
    let song = song();
    let document = open(&song).expect("a chart");
    let text = text_of(&song, &document);
    let page = |text: &str| chart_editing::page_of(text, &song.tempo, "Steady").expect("reads");
    assert_eq!(page(&text).sections.len(), page(CHART).sections.len());
    assert_eq!(page(&text).sections.iter().map(|s| s.bars.len()).collect::<Vec<_>>(), [4, 2]);
    assert!(text.contains("\nVS 4\n") && text.contains("\nCH 2\n"), "{text}");
}

#[test]
fn a_region_is_headed_by_its_kind_or_by_its_own_name() {
    assert_eq!(heading("VS 1"), "VS");
    assert_eq!(heading("CH A"), "CH");
    assert_eq!(heading("Tag"), "Tag", "a kind written in its own case");
    assert_eq!(heading("Last Chorus"), "[Last Chorus]");
    assert_eq!(
        heading("Ode to Joy (Beethoven, orchestrated here)"),
        "[Ode to Joy Beethoven orchestrated here]",
        "what a header can hold"
    );
}

#[test]
fn an_edited_song_saves_with_its_typed_chart_and_opens_as_it_was() {
    let song = song();
    let after = song
        .apply_all(
            &edit(
                &song,
                &ChartAction::SetPush {
                    bar: 2,
                    beat: 3,
                    pushed: true,
                },
            )
            .expect("bar 2's D"),
        )
        .expect("runs");
    let saved = session_text::to_text(&after);
    assert!(
        saved.contains("chart-header {") && saved.contains("chart-sections ("),
        "the chart typed in the file"
    );
    let opened = session_text::from_text(&saved).expect("reads back");
    assert_eq!(open(&opened), open(&after), "the same typed chart");
    let pushed: Vec<(String, bool)> = open(&opened)
        .expect("a chart")
        .chords()
        .map(|(_, chord)| (chord.symbol.clone(), chord.push.is_some()))
        .collect();
    assert_eq!(pushed[2], ("D".into(), true), "bar 2's D pushed, a field of its own: {pushed:?}");
}

#[test]
fn the_golden_sessions_chart_opens_with_its_sections_its_regions() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../ui/bench/golden-session/fixture/unbreakable.session"
    ))
    .expect("the fixture");
    let song = session_text::from_text(&text).expect("the golden session reads");
    let document = open(&song).expect("it has a chart");
    // Its regions were edited by hand: 17 of them for the chart's 20
    // sections (no region for its three short "Bars" sections), numbered
    // (`VS 1`) and punctuated (`Ode to Joy (Beethoven, …)`) their own way.
    let regions: Vec<(MarkId, String)> = section_regions(&song.marks)
        .into_iter()
        .map(|region| (region.id, region.name.clone()))
        .collect();
    let bound: Vec<MarkId> = document
        .sections
        .iter()
        .map(|section| section.region)
        .filter(|id| id.0 != 0)
        .collect();
    assert_eq!(bound.len(), regions.len(), "every region is one section's");
    assert_eq!(bound, regions.iter().map(|(id, _)| *id).collect::<Vec<_>>(), "in order");
    assert_eq!(
        document.sections.len() - bound.len(),
        3,
        "the three short sections the song has no region for are unbound"
    );
    assert!(document.chords().count() > 50, "its chords typed");
    assert!(document.bars().all(|(_, bar)| {
        bar.events
            .iter()
            .all(|event| !matches!(event, Event::Chord(c) if c.symbol.is_empty()))
    }));
}
