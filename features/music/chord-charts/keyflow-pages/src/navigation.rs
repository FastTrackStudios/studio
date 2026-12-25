//! What a phone's navigation is, as decisions on plain values: the shell's
//! foot (its tab pill, its round button, what docks over them) and its
//! compact top bar. The window draws what this says; every press is an
//! [`Action`] of the list.
//!
//! | | Home | Chart |
//! |---|---|---|
//! | the pill | Home lit | Chart lit, or the open sheet's tab |
//! | the round button | New chart | Play, or Stop while playing |
//! | over the pill | nothing | the transport, while playing |
//! | the top bar | "Keyflow" | back to Home, the title, Undo, Redo |

use app_shell::ui::{Icon, icons};
use chart::ChartPage;

use crate::actions::{Action, SpaceId};
use crate::arrangement::Sheet;

/// One tab of the foot's pill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tab {
    Home,
    /// The bare chart.
    Chart,
    Palette,
    Text,
    /// The Inspector (tempo, meter, key, the chart's header).
    Info,
}

impl Tab {
    /// In the pill's order.
    pub const ALL: [Tab; 5] = [Tab::Home, Tab::Chart, Tab::Palette, Tab::Text, Tab::Info];

    /// What the shell tells back when it's pressed.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Tab::Home => "home",
            Tab::Chart => "chart",
            Tab::Palette => "palette",
            Tab::Text => "text",
            Tab::Info => "info",
        }
    }

    /// The tab an id from the shell names.
    #[must_use]
    pub fn named(id: &str) -> Option<Tab> {
        Tab::ALL.into_iter().find(|tab| tab.id() == id)
    }

    /// What it says under its icon.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Tab::Home => "Home",
            Tab::Chart => "Chart",
            Tab::Palette => "Palette",
            Tab::Text => "Text",
            Tab::Info => "Info",
        }
    }

    /// What pressing it does. Home and Chart go to their space (and close
    /// the sheet); the others open their sheet over the chart, or close it
    /// when it's the one open.
    #[must_use]
    pub fn action(self) -> Action {
        match self {
            Tab::Home => Action::Space(SpaceId::Home),
            Tab::Chart => Action::Space(SpaceId::Chart),
            Tab::Palette => Action::Palette,
            Tab::Text => Action::TextPanel,
            Tab::Info => Action::Inspector,
        }
    }

    /// The sheet it opens, if it opens one.
    #[must_use]
    pub fn sheet(self) -> Option<Sheet> {
        match self {
            Tab::Palette => Some(Sheet::Palette),
            Tab::Text => Some(Sheet::Text),
            Tab::Info => Some(Sheet::Inspector),
            Tab::Home | Tab::Chart => None,
        }
    }

    /// Its icon.
    #[must_use]
    pub fn icon(self) -> Icon {
        match self {
            Tab::Home => icons::HOME,
            Tab::Chart => MUSIC,
            Tab::Palette => icons::GRID,
            Tab::Text => TYPE,
            Tab::Info => INFO,
        }
    }
}

/// The tab lit: the open sheet's, else the space's. Home has no sheet.
#[must_use]
pub fn lit(space: SpaceId, sheet: Option<Sheet>) -> Tab {
    match (space, sheet) {
        (SpaceId::Home | SpaceId::Setlists, _) => Tab::Home,
        (SpaceId::Chart, None) => Tab::Chart,
        (SpaceId::Chart, Some(Sheet::Palette)) => Tab::Palette,
        (SpaceId::Chart, Some(Sheet::Text)) => Tab::Text,
        (SpaceId::Chart, Some(Sheet::Inspector)) => Tab::Info,
    }
}

/// The round button beside the pill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Round {
    /// Home's: a new chart.
    New,
    Play,
    Stop,
}

impl Round {
    /// What pressing it does.
    #[must_use]
    pub fn action(self) -> Action {
        match self {
            Round::New => Action::NewChart,
            Round::Play => Action::Play,
            Round::Stop => Action::Stop,
        }
    }

    /// Its icon.
    #[must_use]
    pub fn icon(self) -> Icon {
        match self {
            Round::New => icons::PLUS,
            Round::Play => PLAY,
            Round::Stop => icons::SQUARE,
        }
    }
}

/// The round button at `space`: Home's is New chart; a chart's plays, or
/// stops while it's playing. A window with no sound (a browser, today) has
/// nothing to play, so a chart has no round button there rather than one
/// that only says so.
#[must_use]
pub fn round(space: SpaceId, playing: bool, has_sound: bool) -> Option<Round> {
    match space {
        SpaceId::Home => Some(Round::New),
        SpaceId::Setlists => None,
        SpaceId::Chart if !has_sound => None,
        SpaceId::Chart if playing => Some(Round::Stop),
        SpaceId::Chart => Some(Round::Play),
    }
}

/// The top bar's back button: a chart goes back to Home, or to the set it
/// was opened from; Home has none.
#[must_use]
pub fn back(space: SpaceId, from_a_set: bool) -> Option<Action> {
    match space {
        SpaceId::Home => None,
        SpaceId::Chart if from_a_set => Some(Action::Space(SpaceId::Setlists)),
        SpaceId::Chart | SpaceId::Setlists => Some(Action::Space(SpaceId::Home)),
    }
}

/// The top bar's actions (the shell's phone bar has room for two): a
/// chart's Undo and Redo; Home has none.
#[must_use]
pub fn top_actions(space: SpaceId) -> &'static [Action] {
    match space {
        SpaceId::Chart => &[Action::Undo, Action::Redo],
        SpaceId::Home | SpaceId::Setlists => &[],
    }
}

/// The top bar's title: Home's is the app's; a chart's is its own.
#[must_use]
pub fn title(space: SpaceId, chart: &str) -> String {
    match (space, chart.trim()) {
        (SpaceId::Home, _) => "Keyflow".to_owned(),
        (SpaceId::Setlists, _) => "Setlists".to_owned(),
        (SpaceId::Chart, "") => "Chart".to_owned(),
        (SpaceId::Chart, title) => title.to_owned(),
    }
}

/// Where the playhead is in the chart: the transport over the pill says it.
#[derive(Debug, Clone, PartialEq)]
pub struct Position {
    /// The bar, beat and hundredths of the beat, as Session writes them:
    /// `4.2.25`. The count-in's bars go back from the first; empty when
    /// nothing plays.
    pub place: String,
    /// The bar it's in, as the chart numbers them; none before bar 1 (the
    /// count-in) and after the last.
    pub bar: Option<u32>,
    /// How far in, as `m:ss`.
    pub at: String,
    /// The chart's length, as `m:ss`.
    pub of: String,
    /// How far through the chart, 0 to 1.
    pub fraction: f64,
}

/// Where each section begins, seconds, in the order they are played.
#[must_use]
pub fn section_starts(page: &ChartPage) -> Vec<f64> {
    let first = |section: &chart::PageSection| {
        section
            .bars
            .iter()
            .flat_map(|bar| &bar.plays)
            .map(|(start, _)| *start)
            .reduce(f64::min)
    };
    let mut starts: Vec<f64> = page.sections.iter().filter_map(first).collect();
    starts.sort_by(f64::total_cmp);
    starts
}

/// From `at`, the section after it (none after the last); or back to where
/// this one began, or the one before when it has only just begun. Before the
/// first is the chart's own start, its count-in.
#[must_use]
pub fn section_step(starts: &[f64], at: f64, forward: bool) -> Option<f64> {
    /// A section begun less than this ago is one to go back past, seconds.
    const JUST: f64 = 1.5;
    if forward {
        starts.iter().copied().find(|start| *start > at + 0.01)
    } else {
        Some(starts.iter().rev().copied().find(|start| *start < at - JUST).unwrap_or(0.0))
    }
}

/// `seconds` as `m:ss`.
#[must_use]
pub fn clock(seconds: f64) -> String {
    let whole = seconds.max(0.0).floor() as u64;
    format!("{}:{:02}", whole / 60, whole % 60)
}

/// The bar as it's called, the beat in the bar's own meter and how far
/// through that beat, at `seconds`; past the end, the end.
fn place(page: &ChartPage, seconds: f64) -> Option<(i64, i64, f64)> {
    // A beat's start comes out a hair under it as often as over.
    const HAIR: f64 = 1e-6;
    let mut plays: Vec<_> = page
        .sections
        .iter()
        .flat_map(|section| &section.bars)
        .flat_map(|bar| bar.plays.iter().map(move |(start, end)| (bar, *start, *end)))
        .filter(|(_, start, end)| end > start)
        .collect();
    plays.sort_by(|a, b| a.1.total_cmp(&b.1));
    let (first, last) = (plays.first()?, plays.last()?);
    let (bar, start, end) = plays.iter().rfind(|(_, start, _)| *start <= seconds + HAIR).unwrap_or(first);
    let beats = f64::from(bar.meter.0.max(1));
    let pickups = page.bars().filter(|other| other.pickup && other.number <= bar.number).count() as i64;
    let through = (seconds.min(last.2 - HAIR) - start) / (end - start) * beats + HAIR;
    // Before the first bar, whole bars back from it.
    let back = (through / beats).floor().min(0.0);
    let within = (through - back * beats).min(beats - HAIR);
    Some((
        i64::from(bar.number) - pickups + back as i64,
        within.floor() as i64 + 1,
        within.fract(),
    ))
}

/// A bar, a beat and how far through it, as Session's clock writes them.
fn measured((bar, beat, fraction): (i64, i64, f64)) -> String {
    format!("{bar}.{beat}.{:02}", (fraction.clamp(0.0, 0.999) * 100.0).floor() as i64)
}

/// The playhead at `seconds` in `page`.
#[must_use]
pub fn position(page: &ChartPage, seconds: f64) -> Position {
    let plays = || {
        page.sections
            .iter()
            .flat_map(|section| &section.bars)
            .flat_map(|bar| bar.plays.iter().map(move |range| (bar.number, *range)))
    };
    let length = plays().map(|(_, (_, end))| end).fold(0.0_f64, f64::max);
    let bar = plays()
        .find(|(_, (start, end))| (*start..*end).contains(&seconds))
        .map(|(number, _)| number);
    Position {
        place: place(page, seconds).map(measured).unwrap_or_default(),
        bar,
        at: clock(seconds),
        of: clock(length),
        fraction: if length > 0.0 { (seconds / length).clamp(0.0, 1.0) } else { 0.0 },
    }
}

// Lucide's (ISC licence, https://lucide.dev), as the shell draws its own.
const MUSIC: Icon = Icon(&[
    "M9 18V5l12-2v13",
    "M9 18a3 3 0 1 1-6 0 3 3 0 0 1 6 0z",
    "M21 16a3 3 0 1 1-6 0 3 3 0 0 1 6 0z",
]);
const TYPE: Icon = Icon(&["M12 4v16", "M4 7V5a1 1 0 0 1 1-1h14a1 1 0 0 1 1 1v2", "M9 20h6"]);
const INFO: Icon = Icon(&["M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0z", "M12 16v-4", "M12 8h.01"]);
const PLAY: Icon = Icon(&["M6 3 20 12 6 21z"]);
/// The transport's: to the section before, to the next, and the window's bars back.
pub const PREVIOUS: Icon = Icon(&["M19 20 9 12l10-8z", "M5 19V5"]);
pub const NEXT: Icon = Icon(&["m5 4 10 8-10 8z", "M19 5v14"]);
/// The top bar's Undo.
pub const UNDO: Icon = Icon(&["M9 14 4 9l5-5", "M4 9h10.5a5.5 5.5 0 0 1 5.5 5.5a5.5 5.5 0 0 1-5.5 5.5H11"]);
/// Bars playing round and round.
pub const ROUND: Icon = Icon(&[
    "m17 2 4 4-4 4",
    "M3 11v-1a4 4 0 0 1 4-4h14",
    "m7 22-4-4 4-4",
    "M21 13v1a4 4 0 0 1-4 4H3",
]);
/// The transport row's pen: the person's own marks.
pub const PEN: Icon = Icon(&[
    "M4 20l1.2-5L16.5 3.7a2 2 0 0 1 2.8 0l1 1a2 2 0 0 1 0 2.8L9 18.8z",
    "M14.5 5.7l3.8 3.8",
]);
/// Drawing on the page by hand, beside the pencil that edits it.
pub const SCRIBBLE: Icon = Icon(&["M3 16C6 7 9 4 11 6s-5 11-2 11 5-7 7-7-2 7 1 7 3-2 4-4"]);
/// The top bar's Redo.
pub const REDO: Icon = Icon(&["m15 14 5-5-5-5", "M20 9H9.5A5.5 5.5 0 0 0 4 14.5A5.5 5.5 0 0 0 9.5 20H13"]);

#[cfg(test)]
mod tests {
    use super::*;
    use chart::{PageBar, PageSection};

    fn page() -> ChartPage {
        let bar = |number: u32, plays: &[(f64, f64)]| PageBar {
            number,
            plays: plays.to_vec(),
            ..PageBar::default()
        };
        ChartPage {
            sections: vec![
                PageSection {
                    name: "Verse".into(),
                    bars: vec![bar(1, &[(0.0, 2.0), (4.0, 6.0)]), bar(2, &[(2.0, 4.0)])],
                },
                PageSection {
                    name: "Chorus".into(),
                    bars: vec![bar(3, &[(6.0, 8.0)])],
                },
            ],
            ..ChartPage::default()
        }
    }

    #[test]
    fn each_tab_does_what_it_says_and_is_an_action_of_the_list() {
        let all = Action::all();
        let does: Vec<(Tab, Action)> = Tab::ALL.into_iter().map(|tab| (tab, tab.action())).collect();
        assert_eq!(
            does,
            [
                (Tab::Home, Action::Space(SpaceId::Home)),
                (Tab::Chart, Action::Space(SpaceId::Chart)),
                (Tab::Palette, Action::Palette),
                (Tab::Text, Action::TextPanel),
                (Tab::Info, Action::Inspector),
            ]
        );
        for (tab, action) in does {
            assert!(all.contains(&action), "{tab:?}");
        }
        // The ids the shell tells back name each one, once.
        for tab in Tab::ALL {
            assert_eq!(Tab::named(tab.id()), Some(tab));
        }
        assert_eq!(Tab::named("nowhere"), None);
        assert_eq!(Tab::ALL.map(Tab::label), ["Home", "Chart", "Palette", "Text", "Info"]);
    }

    #[test]
    fn a_tab_opens_the_sheet_its_action_does() {
        for tab in Tab::ALL {
            assert_eq!(tab.sheet(), Sheet::of(tab.action()), "{tab:?}");
        }
    }

    #[test]
    fn the_open_sheets_tab_is_lit_else_the_spaces() {
        assert_eq!(lit(SpaceId::Home, None), Tab::Home);
        assert_eq!(lit(SpaceId::Chart, None), Tab::Chart);
        assert_eq!(lit(SpaceId::Chart, Some(Sheet::Palette)), Tab::Palette);
        assert_eq!(lit(SpaceId::Chart, Some(Sheet::Text)), Tab::Text);
        assert_eq!(lit(SpaceId::Chart, Some(Sheet::Inspector)), Tab::Info);
        // Every sheet's tab is the one that opens it.
        for sheet in [Sheet::Palette, Sheet::Text, Sheet::Inspector] {
            assert_eq!(lit(SpaceId::Chart, Some(sheet)).sheet(), Some(sheet));
        }
        assert_eq!(lit(SpaceId::Home, Some(Sheet::Text)), Tab::Home, "Home has no sheet over it");
    }

    #[test]
    fn the_round_button_is_new_on_home_and_play_or_stop_on_a_chart() {
        assert_eq!(round(SpaceId::Home, false, true), Some(Round::New));
        assert_eq!(round(SpaceId::Home, false, false), Some(Round::New), "sound or none");
        assert_eq!(round(SpaceId::Chart, false, true), Some(Round::Play));
        assert_eq!(round(SpaceId::Chart, true, true), Some(Round::Stop));
        assert_eq!(round(SpaceId::Chart, false, false), None, "nothing to play here");
        assert_eq!(Round::New.action(), Action::NewChart);
        assert_eq!(Round::Play.action(), Action::Play);
        assert_eq!(Round::Stop.action(), Action::Stop);
        for round in [Round::New, Round::Play, Round::Stop] {
            assert!(Action::all().contains(&round.action()));
        }
    }

    #[test]
    fn the_top_bar_has_back_and_undo_on_a_chart_and_neither_on_home() {
        assert_eq!(back(SpaceId::Chart, false), Some(Action::Space(SpaceId::Home)));
        assert_eq!(
            back(SpaceId::Chart, true),
            Some(Action::Space(SpaceId::Setlists)),
            "the set it came from"
        );
        assert_eq!(back(SpaceId::Setlists, false), Some(Action::Space(SpaceId::Home)));
        assert_eq!(back(SpaceId::Home, false), None);
        assert_eq!(top_actions(SpaceId::Chart), [Action::Undo, Action::Redo]);
        assert!(top_actions(SpaceId::Home).is_empty());
        assert!(top_actions(SpaceId::Chart).len() <= 2, "the shell's phone bar has room for two");
        assert_eq!(title(SpaceId::Home, "Steady Ground"), "Keyflow");
        assert_eq!(title(SpaceId::Chart, "Steady Ground"), "Steady Ground");
        assert_eq!(title(SpaceId::Chart, "  "), "Chart");
    }

    #[test]
    fn the_transport_steps_by_sections() {
        let starts = section_starts(&page());
        assert_eq!(starts, [0.0, 6.0]);
        assert_eq!(section_step(&starts, 1.0, true), Some(6.0));
        assert_eq!(section_step(&starts, 6.0, true), None, "none after the last");
        assert_eq!(section_step(&starts, 7.9, false), Some(6.0), "back to where this one began");
        assert_eq!(section_step(&starts, 6.5, false), Some(0.0), "only just begun: the one before");
        assert_eq!(section_step(&[4.0, 8.0], 4.0, false), Some(0.0), "the count-in is before the first");
        assert_eq!(section_step(&[], 3.0, true), None);
    }

    #[test]
    fn the_playhead_is_said_by_bar_and_time() {
        let page = page();
        let at = position(&page, 1.0);
        assert_eq!((at.bar, at.at.as_str(), at.of.as_str()), (Some(1), "0:01", "0:08"));
        assert_eq!(position(&page, 5.0).bar, Some(1), "bar 1 again, a repeat");
        assert_eq!(position(&page, 3.0).bar, Some(2));
        assert_eq!(position(&page, 7.9).bar, Some(3));
        assert_eq!(position(&page, 8.5).bar, None, "past the end");
        assert!((position(&page, 4.0).fraction - 0.5).abs() < 1e-9);
        assert_eq!(position(&ChartPage::default(), 3.0).fraction, 0.0, "an empty chart");
        // The beat and its hundredths, as Session's clock has them.
        let mut page = page;
        page.sections
            .iter_mut()
            .flat_map(|section| &mut section.bars)
            .for_each(|bar| bar.meter = (4, 4));
        let place = |seconds| position(&page, seconds).place;
        assert_eq!(place(0.0), "1.1.00");
        assert_eq!(place(1.0), "1.3.00");
        assert_eq!(place(2.125), "2.1.25", "the second 16th");
        assert_eq!(place(2.75), "2.2.50", "the and of 2");
        assert_eq!(place(4.5), "1.2.00", "bar 1 again");
        assert_eq!(place(9.0), "3.4.99", "stopped at the end");
        assert_eq!(place(-1.0), "0.3.00", "counted in");
        assert_eq!(position(&ChartPage::default(), 3.0).place, "");
        let mut led_in = page.clone();
        led_in.sections[0].bars[0].pickup = true;
        assert_eq!(position(&led_in, 2.5).place, "1.2.00", "bar 1 is after the pickup");
        assert_eq!(clock(75.4), "1:15");
        assert_eq!(clock(-3.0), "0:00");
    }
}
