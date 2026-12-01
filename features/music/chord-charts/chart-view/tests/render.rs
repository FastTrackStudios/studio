//! The chart drawn for a page built by hand, rendered to HTML: every bar,
//! each chord over its beat, a push and a rest marked, a key change and
//! the words, the playing bar lit.

use chart::{ChartAction, ChartPage, PageBar, PageSection, Slot, SlotKind};
use chart_view::ChartView;
use dioxus::prelude::*;

fn chord(at: u32, length: u32, symbol: &str, pushed: bool) -> Slot {
    Slot { at, length, kind: SlotKind::Chord { symbol: symbol.into(), pushed } }
}

fn page() -> ChartPage {
    let bar = |number: u32, slots: Vec<Slot>| PageBar { number, meter: (4, 4), slots, plays: vec![(f64::from(number) * 2.0, f64::from(number) * 2.0 + 2.0)], ..PageBar::default() };
    let mut verse = vec![bar(1, vec![chord(0, 192, "G", false), chord(192, 192, "D/F#", true)]), bar(2, vec![chord(0, 192, "Em7", false), Slot { at: 192, length: 192, kind: SlotKind::Rest }])];
    verse[0].lyric = Some("Light the lan-".into());
    let mut chorus = vec![bar(3, vec![chord(0, 384, "A", false)])];
    chorus[0].key = Some("A".into());
    ChartPage {
        title: "Morning Lantern".into(),
        key: Some("G".into()),
        tempo: Some(120.0),
        meter: (4, 4),
        count_in: 1,
        sections: vec![PageSection { name: "Verse".into(), bars: verse }, PageSection { name: "Chorus".into(), bars: chorus }],
    }
}

fn app() -> Element {
    rsx! {
        ChartView {
            page: page(),
            playhead: 4.5,
            width: 820.0,
            height: 600.0,
            execute: Callback::new(|_: ChartAction| Ok(())),
            onseek: |_| {},
        }
    }
}

#[test]
fn every_bar_and_chord_is_drawn_where_it_falls() {
    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);
    for needed in ["Morning Lantern", "Key G", "120 bpm", "Verse", "Chorus", "Light the lan-", "Key A"] {
        assert!(html.contains(needed), "{needed} drawn");
    }
    assert_eq!(html.matches("data-chart-bar=").count(), 3);
    assert!(html.contains(r#"data-chord-beat="3" data-chord="D/F#" data-pushed="true""#), "the push over beat 3");
    assert!(html.contains(r#"data-rest-beat="3""#), "the rest on beat 3");
    assert!(html.contains("left:50%"), "a chord on beat 3 is halfway along");
    assert!(html.contains(r#"data-chart-bar="2" data-playing="true""#), "bar 2 plays at 4.5 s");
    assert!(html.contains(r#"data-chart-section="1" data-section-name="Verse" data-current="true""#), "its section lit");
    assert_eq!(html.matches("data-beat=").count(), 12, "four beats a bar");
}
