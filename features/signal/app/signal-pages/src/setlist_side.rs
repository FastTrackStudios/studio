//! The rig screen's sidebar in its Setlist tab: old Signal's setlist
//! sidebar, ported as it was (old Studio `perform-ui/src/setlist.rs`,
//! `TabletSetlist` with `SetHeader`, `SongRow`, `Sections`, `SectionRow`;
//! `panels.rs`' sheet, `SetsBody` and `SetGroup`; `search.rs`; `colors.rs`'
//! section colours, keys and dates). The stacks under the section playing
//! and the patch picker are `signal_live_view::song_stacks`.
//!
//! Bound to the new model: the set is the launcher's `RunningOrder`, the
//! sections and their patches the cue sheet's (`SetlistActions::edit`), the
//! sets the library's cards.
//!
//! Left out (nothing here can do them yet): a set's New, Edit details,
//! Default profile, Duplicate, Reorder and Delete; a song's Key, Tempo,
//! Profile and Colour, Move up / down and Remove from the set; dragging
//! songs and sections into order (the grips are drawn); a section's several
//! parts; arm-to-load; the Now bar over a list scrolled away; pulling a
//! sheet down to close it.

use dioxus::prelude::*;
use launcher_model::navigation::Where;
use launcher_model::{Does, Launcher, RowKind, RunningOrder, SessionFacts, SetlistCard, SongRig, SongSheet, date_of, days_of, weekday};
use setlist::{Date, EntryId, SetlistId};
use signal_cues::{CueEdit, suggest_section};
use signal_live_view::colors::{TAPE_GAFFER, name_colour, tape_for};
use signal_live_view::menu::{Item, MoreButton, Picked, RowMenu, open_naming_under};
use signal_live_view::tokens::{
    CLEAR, DIM, FILL, FILL_ON, FOCUS_FG, FONT, HEADER_H, INK, INK_2, INK_3, LIVE, LIVE_BG, R, R_MD, RULE, RULE_STRONG, SHEET, SHEET_2,
    SIDEBAR_W, UP, pick, tint,
};
use signal_widgets::PopupHost;

use crate::host::SongSection;

/// Where a song or a section stands in the set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// Played.
    Done,
    /// Up now.
    Now,
    /// The one after the one up.
    Next,
    /// To come.
    Ahead,
}

impl Mark {
    /// Row `i`'s mark when row `at` is up (none up: all ahead).
    #[must_use]
    pub fn of(i: usize, at: Option<usize>) -> Mark {
        match at {
            Some(at) if i < at => Mark::Done,
            Some(at) if i == at => Mark::Now,
            Some(at) if i == at + 1 => Mark::Next,
            _ => Mark::Ahead,
        }
    }

    /// In a word, for a script and a test.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Mark::Done => "done",
            Mark::Now => "now",
            Mark::Next => "next",
            Mark::Ahead => "ahead",
        }
    }
}

/// A song's colour: its name's (the player's own colour isn't kept here).
#[must_use]
pub fn song_colour(name: &str) -> &'static str {
    name_colour(name)
}

const SLATE: &str = "#94a3b8";

fn section_base(n: &str) -> Option<&'static str> {
    let starts = |p: &[&str]| p.iter().any(|x| n.starts_with(x));
    Some(if starts(&["intro"]) {
        "#38bdf8"
    } else if starts(&["verse", "instrumental"]) {
        "#34d399"
    } else if starts(&["chorus", "refrain"]) {
        "#3b82f6"
    } else if starts(&["bridge"]) {
        "#a78bfa"
    } else if starts(&["outro", "ending"]) {
        "#fbbf24"
    } else if starts(&["interlude"]) {
        "#facc15"
    } else if starts(&["solo"]) {
        "#fb7185"
    } else if starts(&["vamp", "turnaround"]) {
        "#a3e635"
    } else if starts(&["tag"]) {
        "#d8b4fe"
    } else {
        return None;
    })
}

fn light(c: &str) -> &'static str {
    match c {
        "#38bdf8" => "#bae6fd",
        "#34d399" => "#a7f3d0",
        "#3b82f6" => "#bfdbfe",
        "#a78bfa" => "#ddd6fe",
        "#fbbf24" => "#fde68a",
        "#facc15" => "#fef08a",
        "#fb7185" => "#fecdd3",
        "#a3e635" => "#d9f99d",
        "#d8b4fe" => "#f3e8ff",
        _ => SLATE,
    }
}

/// A section's colour from its type, read off its name: Intro sky, Verse
/// emerald, Chorus blue, Bridge violet…; a Pre- or Post- section takes its
/// parent's light shade.
#[must_use]
pub fn section_colour(name: &str) -> &'static str {
    let n = name.trim().to_lowercase();
    for pre in ["pre", "post"] {
        if let Some(rest) = n.strip_prefix(pre) {
            let rest = rest.trim_start_matches([' ', '-']);
            return section_base(rest).map_or(SLATE, light);
        }
    }
    section_base(&n).unwrap_or(SLATE)
}

/// A song's key as a chart writes it, split into the key itself and the
/// rest: `"C# sig (A#m7-D#m7-F#)"` → `("C#", "A#m7-D#m7-F#")`, `"F"` →
/// `("F", "")`.
#[must_use]
pub fn split_key(key: &str) -> (String, String) {
    let key = key.trim();
    let end = key
        .find(|c: char| c.is_whitespace() || matches!(c, '(' | ',' | ';'))
        .unwrap_or(key.len());
    let (head, rest) = key.split_at(end);
    let mut rest = rest.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ';'));
    if let Some(r) = rest.strip_prefix("sig") {
        rest = r.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ';'));
    }
    let rest = rest.trim();
    let rest = match rest.strip_prefix('(').and_then(|r| r.strip_suffix(')')) {
        Some(inner) if !inner.contains('(') => inner.trim(),
        _ => rest,
    };
    (head.to_string(), rest.to_string())
}

/// The stack a patch's name says ("Ambient Delay Flute" → Ambient): its
/// first word that is a stack with a tape of its own.
#[must_use]
pub fn stack_named_in(patch: &str) -> String {
    patch
        .split_whitespace()
        .find(|word| tape_for(word) != TAPE_GAFFER)
        .map(str::to_owned)
        .unwrap_or_default()
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// Today, on this machine's clock (UTC days).
fn today() -> Date {
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    date_of(i64::try_from(since.as_secs() / 86_400).unwrap_or_default())
}

/// A date's month and weekday, short, and its day: ("Oct", 6, "Tue").
#[must_use]
pub fn date_parts(date: Date) -> (&'static str, u8, &'static str) {
    (MONTHS[usize::from(date.month.clamp(1, 12) - 1)], date.day, &weekday(date)[..3])
}

/// "Tue 6 Oct" (the year too when it isn't `today`'s).
#[must_use]
pub fn date_label(date: Date, today: Date) -> String {
    let (month, day, weekday) = date_parts(date);
    let year = if date.year == today.year {
        String::new()
    } else {
        format!(" {}", date.year)
    };
    format!("{weekday} {day} {month}{year}")
}

/// "Today", "Tomorrow", "Yesterday", "In 5 days", "3 weeks ago".
#[must_use]
pub fn when_label(date: Date, today: Date) -> String {
    let days = days_of(date) - days_of(today);
    let weeks = |days: i64| (days as f64 / 7.0).round();
    match days {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        -1 => "Yesterday".into(),
        2..=6 => format!("In {days} days"),
        7..=13 => "Next week".into(),
        14.. => format!("In {} weeks", weeks(days)),
        -6..=-2 => format!("{} days ago", -days),
        -13..=-7 => "Last week".into(),
        _ => format!("{} weeks ago", weeks(-days)),
    }
}

/// Lowercased, with only its letters, digits and spaces left.
fn bare(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Whether a song (its title, its key) answers `query`: every word typed
/// turns up in one of them, punctuation forgiven. An empty query matches.
#[must_use]
pub fn song_matches(query: &str, name: &str, key: &str) -> bool {
    let hay = format!("{name} {key}").to_lowercase();
    let hay_bare = bare(&hay);
    query.split_whitespace().all(|word| {
        let word = word.to_lowercase();
        if hay.contains(&word) {
            return true;
        }
        let word = bare(&word);
        !word.is_empty() && hay_bare.contains(&word)
    })
}

/// One song of the set, as its row shows it.
#[derive(Clone, PartialEq)]
struct SongLine {
    entry: EntryId,
    title: String,
    key: String,
    bpm: Option<f64>,
    rig: Option<SongRig>,
    /// The profile the song plays by its overrides (none: the set's).
    profile: Option<String>,
    sections: Vec<SongSection>,
}

/// A sheet over the list: the sets, or what a section plays.
#[derive(Clone, PartialEq, Debug)]
enum SidePanel {
    Sets,
    /// Section `1` of song `0`'s patch.
    Patch(EntryId, usize),
}

/// What the sidebar's menus ask of the app.
#[derive(Clone, Copy, PartialEq)]
pub struct SetlistActions {
    /// A song tapped, or its Play from here.
    pub pick: EventHandler<EntryId>,
    /// A section tapped, or its Play from here.
    pub section: EventHandler<(EntryId, usize)>,
    /// A change to a song's sections (the cue sheet's).
    pub edit: EventHandler<(EntryId, CueEdit)>,
    /// A set picked from the sets.
    pub set: EventHandler<SetlistId>,
    /// A song's base profile picked (none: the set's rig), kept with the
    /// song's overrides.
    pub profile: EventHandler<(EntryId, Option<String>)>,
}

/// What a song menu's profile item's id starts with (after it: the
/// profile's name; nothing: the set's rig).
const PLAYS: &str = "plays:";

/// The rig a song is played on when it isn't the set's: the one `picked`
/// for it, else the one its session brings.
fn own_rig(picked: Option<&str>, session: Option<&SongRig>) -> Option<String> {
    let brought = match session {
        Some(SongRig::Rig { profile, .. }) => Some(profile.as_str()),
        Some(SongRig::NoRig) | None => None,
    };
    picked.or(brought).map(str::to_owned)
}

/// A song's menu's profile choices: the set's rig, then each of `rigs`,
/// the one it plays (`chosen`; none: the set's) checked.
fn profile_items(rigs: &[String], chosen: Option<&str>) -> Vec<Item> {
    if rigs.is_empty() {
        return Vec::new();
    }
    let mut items = vec![
        Item::Sep,
        Item::head("Plays"),
        Item::run(PLAYS, "The set's rig").checked(chosen.is_none()),
    ];
    items.extend(
        rigs.iter()
            .map(|rig| Item::run(format!("{PLAYS}{rig}"), rig.clone()).checked(chosen.is_some_and(|c| c.eq_ignore_ascii_case(rig)))),
    );
    items
}

/// The profile a song menu's pick `id` chooses: `Some(None)` the set's
/// rig, `Some(Some(name))` one of its own; none: not a profile pick.
fn profile_picked(id: &str) -> Option<Option<String>> {
    id.strip_prefix(PLAYS).map(|name| (!name.is_empty()).then(|| name.to_owned()))
}

/// The set `order`, the song Session plays (`playing`) or the pedal's
/// place (`place`: the song and its section) marked, each song's
/// `sections` under it, the library's `sets` behind its name. What a tap or
/// a menu does is `actions`.
#[component]
pub fn SetlistSide(
    order: Option<RunningOrder>,
    playing: Option<(EntryId, bool)>,
    #[props(default)] place: Option<(EntryId, usize)>,
    #[props(default)] sections: Vec<(EntryId, Vec<SongSection>)>,
    #[props(default)] sets: Vec<SetlistCard>,
    #[props(default)] actions: Option<SetlistActions>,
    /// The setlists' own pages, in place of the list of `sets`, where they
    /// can be changed.
    #[props(default)]
    pages: Option<SetPages>,
    /// The rigs (profiles) a song can play, for its menu.
    #[props(default)]
    rigs: Vec<String>,
    /// Each song's own profile, where it names one.
    #[props(default)]
    song_profiles: Vec<(EntryId, String)>,
) -> Element {
    let query = use_signal(String::new);
    let mut panel = use_signal(|| None::<SidePanel>);
    if let Some(pages) = pages.filter(|_| order.is_none() || panel() == Some(SidePanel::Sets)) {
        return rsx! {
            SetsHere { pages, closes: order.is_some(), on_close: move |()| panel.set(None) }
        };
    }
    let Some(order) = order else {
        return rsx! {
            section { "data-signal-setlist": "none", style: "flex: 1; min-height: 0; overflow-y: auto; background: {SHEET}; color: {INK}; font-family: {FONT};",
                SetsBody { sets, open: None, on_pick: move |id: SetlistId| if let Some(actions) = actions { actions.set.call(id) } }
            }
        };
    };
    let songs: Vec<SongLine> = order
        .songs()
        .iter()
        .map(|row| {
            let (key, bpm) = match &row.what {
                RowKind::Song { key, tempo, .. } => (key.clone().unwrap_or_default(), *tempo),
                RowKind::Section | RowKind::Item { .. } => (String::new(), None),
            };
            SongLine {
                entry: row.entry,
                title: row.title.clone(),
                key,
                bpm,
                rig: order.rigs.iter().find(|(entry, _)| *entry == row.entry).map(|(_, rig)| rig.clone()),
                profile: song_profiles
                    .iter()
                    .find(|(entry, _)| *entry == row.entry)
                    .map(|(_, name)| name.clone()),
                sections: sections
                    .iter()
                    .find(|(entry, _)| *entry == row.entry)
                    .map(|(_, each)| each.clone())
                    .unwrap_or_default(),
            }
        })
        .collect();
    let up_entry = place.map(|(entry, _)| entry).or(playing.map(|(entry, _)| entry));
    let at = up_entry.and_then(|entry| songs.iter().position(|song| song.entry == entry));
    let section_at = place.map(|(_, section)| section);
    let q = query();
    let filtering = !q.trim().is_empty();
    let shown: Vec<bool> = songs.iter().map(|song| song_matches(&q, &song.title, &song.key)).collect();
    let none_shown = filtering && !shown.contains(&true);
    let profile = signal_live_view::song_stacks::profile_name();
    let sheet = panel().map(|open| {
        let close = move |()| panel.set(None);
        match open {
            SidePanel::Sets => rsx! {
                Sheet { top: true, title: "Sets", sub: format!("{} sets", sets.len()), on_close: close,
                    SetsBody { sets: sets.clone(), open: Some(order.id.clone()), on_pick: move |id: SetlistId| {
                        panel.set(None);
                        if let Some(actions) = actions { actions.set.call(id) }
                    } }
                }
            },
            SidePanel::Patch(entry, k) => {
                let song = songs.iter().find(|song| song.entry == entry).cloned();
                let title = song.as_ref().map(|song| song.title.clone()).unwrap_or_default();
                let section = song.as_ref().and_then(|song| song.sections.get(k).cloned()).unwrap_or(SongSection { name: String::new(), patch: String::new() });
                let current = (!section.patch.is_empty()).then(|| section.patch.clone());
                rsx! {
                    Sheet { top: false, title: format!("{title} · {}", section.name), sub: "The patch this section plays".to_string(), on_close: close,
                        signal_live_view::song_stacks::PatchList { current, default_label: "Keep what plays", on_pick: move |pick: Option<String>| {
                            panel.set(None);
                            if let Some(actions) = actions { actions.edit.call((entry, CueEdit::SetPatch { section: k, patch: pick.unwrap_or_default() })) }
                        } }
                    }
                }
            }
        }
    });
    rsx! {
        section { "data-signal-setlist": "set", style: "position: relative; height: 100%; flex: 1; display: flex; flex-direction: column; min-height: 0; overflow: hidden; background: {SHEET}; font-family: {FONT}; color: {INK};",
            SetHeader { name: order.name.clone(), date: order.facts.date, kind: order.facts.kind.clone(), profile, songs: songs.iter().map(|song| song.title.clone()).collect::<Vec<_>>(), at, sets: sets.len(), on_sets: move |()| panel.set(Some(SidePanel::Sets)) }
            if !songs.is_empty() {
                SongSearch { query }
            }
            div { style: "position: relative; flex: 1; min-height: 0; display: flex; flex-direction: column;",
            div { style: "position: relative; flex: 1; min-height: 0; overflow-y: auto;",
                for (i, song) in songs.iter().enumerate().filter(|(i, _)| shown[*i]) {
                    div { key: "{i}-{song.title}",
                        SongRow {
                            song: song.clone(),
                            index: i,
                            mark: Mark::of(i, at),
                            open: at == Some(i),
                            actions,
                            rigs: rigs.clone(),
                            on_start: move |entry| panel.set(Some(SidePanel::Patch(entry, 0))),
                        }
                        if at == Some(i) {
                            Sections {
                                song: song.clone(),
                                on: section_at,
                                actions,
                                on_patch: move |(entry, k)| panel.set(Some(SidePanel::Patch(entry, k))),
                            }
                        }
                    }
                }
                if none_shown {
                    div { "data-testid": "setlist-search-empty", style: "padding: 18px 20px; font-size: 15px; color: {INK_3};",
                        "No song in this set matches “{q}”."
                    }
                }
                if songs.is_empty() {
                    div { style: "padding: 28px 20px; display: flex; flex-direction: column; align-items: flex-start; gap: 10px;",
                        div { style: "font-size: 18px; font-weight: 700;", "No songs yet" }
                    }
                }
            }
            }
            {sheet}
        }
    }
}

/// The setlists' pages every app has (`launcher_view`), for the sidebar.
#[derive(Clone, Copy, PartialEq)]
pub struct SetPages {
    pub home: Signal<Launcher>,
    /// Where in them the sidebar is.
    pub at: Signal<Where>,
    pub order: Signal<Option<RunningOrder>>,
    pub session: Signal<Option<SessionFacts>>,
    pub song: Signal<Option<SongSheet>>,
    /// Why the last change wasn't made.
    pub refused: Signal<Option<String>>,
    /// What a press does, and how the pages close.
    pub on_does: EventHandler<(Does, EventHandler<()>)>,
}

/// The setlists over the sidebar, at its width: a set opened, made and
/// changed as on every app's own page.
#[component]
fn SetsHere(pages: SetPages, closes: bool, on_close: EventHandler<()>) -> Element {
    let width = use_signal(|| f64::from(SIDEBAR_W));
    let mut refused = pages.refused;
    rsx! {
        section { "data-signal-setlist": "pages", style: "position: relative; height: 100%; flex: 1; display: flex; flex-direction: column; min-height: 0; overflow: hidden; background: {SHEET}; font-family: {FONT}; color: {INK};",
            if closes {
                header { style: "flex: none; display: flex; align-items: center; height: 52px; padding: 0 6px 0 18px; border-bottom: 1px solid {RULE}; box-sizing: border-box;",
                    div { style: "flex: 1; min-width: 0; font-size: 18px; font-weight: 750;", "Setlists" }
                    button {
                        "data-signal-sets-close": "",
                        "aria-label": "Close the setlists",
                        style: "width: 44px; height: 44px; border: none; background: transparent; color: {INK_2}; font-size: 22px; line-height: 1; cursor: pointer;",
                        onclick: move |_| on_close.call(()),
                        "×"
                    }
                }
            }
            div { style: "position: relative; flex: 1 1 0; min-height: 0; display: flex;",
                launcher_view::LauncherPage {
                    home: pages.home,
                    at: pages.at,
                    order: pages.order,
                    session: pages.session,
                    song: pages.song,
                    width,
                    page: rsx! {},
                    foot: false,
                    places: false,
                    on_does: move |does| pages.on_does.call((does, on_close)),
                }
            }
            if let Some(why) = refused() {
                button {
                    "data-signal-refused": "",
                    style: "flex: none; padding: 10px 18px; border: none; border-top: 1px solid {RULE}; background: {SHEET_2}; color: {INK}; font-size: 13px; text-align: left; cursor: pointer;",
                    onclick: move |_| refused.set(None),
                    "{why}"
                }
            }
        }
    }
}

/// The set's head: its name and a chevron (a tap opens the sets), its date
/// and profile in words, the set as a bar of song colours — played ones
/// dim, the one up full and taller — and its place; ⋯ manages the set.
#[component]
fn SetHeader(
    name: String,
    date: Option<Date>,
    kind: String,
    profile: String,
    songs: Vec<String>,
    at: Option<usize>,
    sets: usize,
    on_sets: EventHandler<()>,
) -> Element {
    let count = songs.len();
    let place = at.map_or(0, |at| at + 1);
    let today = today();
    let date_words = date.map_or_else(|| "No date".to_owned(), |date| date_label(date, today));
    let when = date.map(|date| when_label(date, today)).unwrap_or_default();
    // Only today and tomorrow are worth a word beside the date.
    let soon = (when == "Today" || when == "Tomorrow").then(|| when.clone());
    let actions = vec![Item::head(name.clone()), Item::run("sets", "All sets…").detail(format!("{sets}"))];
    rsx! {
        header { style: "flex-shrink: 0; height: {HEADER_H}px; padding: 0 6px 0 18px; border-bottom: 1px solid {RULE}; display: flex; flex-direction: column; justify-content: center; gap: 7px; box-sizing: border-box;",
            div { style: "display: flex; align-items: center; gap: 2px;",
                // The set's name and a chevron: a tap opens the sets.
                button {
                    "aria-label": "Set: {name}. Choose a set",
                    "data-signal-setlist-sets": "",
                    style: "flex: 1; min-width: 0; min-height: 44px; display: flex; flex-direction: column; justify-content: center; align-items: flex-start; gap: 3px; text-align: left; padding: 0 8px; margin: 0 0 0 -8px; border: none; border-radius: {R_MD}; background: transparent; color: {INK}; font-family: {FONT}; cursor: pointer;",
                    onclick: move |_| on_sets.call(()),
                    span { style: "display: flex; align-items: center; gap: 8px; min-width: 0; max-width: 100%;",
                        span { "data-signal-setlist-name": "", style: "min-width: 0; font-size: 21px; font-weight: 750; letter-spacing: -0.02em; line-height: 1.1; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;", "{name}" }
                        svg { width: "10", height: "6", view_box: "0 0 10 6", style: "flex-shrink: 0;",
                            path { d: "M1 1 L5 5 L9 1", fill: "none", stroke: INK_3, stroke_width: "1.8", stroke_linecap: "round", stroke_linejoin: "round" }
                        }
                    }
                    // Kind · date · profile — words, no chips.
                    div { style: "display: flex; align-items: center; gap: 6px; max-width: 100%; font-size: 13px; font-weight: 560; color: {INK_3}; white-space: nowrap; overflow: hidden;",
                        if !kind.is_empty() {
                            span { style: "width: 7px; height: 7px; border-radius: 999px; flex-shrink: 0; background: {name_colour(&kind)};" }
                            span { style: "color: {INK_2}; font-weight: 650;", "{kind}" }
                            span { "·" }
                        }
                        span { "{date_words}" }
                        if let Some(w) = soon.clone() {
                            span { style: "color: {pick(w == \"Today\", FOCUS_FG, INK_2)}; font-weight: 650;", "{w}" }
                        }
                        if !profile.is_empty() {
                            span { "·" }
                            span { style: "overflow: hidden; text-overflow: ellipsis;", "{profile}" }
                        }
                    }
                }
                MoreButton {
                    items: actions,
                    label: "Set actions".to_string(),
                    on_pick: move |p: Picked| if p.id == "sets" { on_sets.call(()) },
                }
            }
            if count > 0 {
                div { style: "display: flex; align-items: center; gap: 10px; padding-right: 12px;",
                    div { style: "flex: 1; min-width: 0; display: flex; align-items: center; gap: 3px; height: 10px;",
                        for (i, title) in songs.iter().enumerate() {
                            {
                                let mark = Mark::of(i, at);
                                let height = pick(mark == Mark::Now, 8, 4);
                                let opacity = match mark {
                                    Mark::Done => 0.3,
                                    Mark::Now => 1.0,
                                    Mark::Next | Mark::Ahead => 0.6,
                                };
                                rsx! {
                                    span { key: "{i}", style: "flex: 1 1 0; height: {height}px; border-radius: 2px; background: {song_colour(title)}; opacity: {opacity};" }
                                }
                            }
                        }
                    }
                    span { "data-signal-setlist-place": "{place}", style: "flex-shrink: 0; font-size: 13px; font-weight: 650; color: {INK_2}; font-variant-numeric: tabular-nums;",
                        "{place}"
                        span { style: "color: {INK_3}; font-weight: 560;", " / {count}" }
                    }
                }
            }
        }
    }
}

/// The sheet the pickers slide in on, over the list (old `PanelView`'s
/// frame): the sets drop from the title they opened from, the others rise
/// from the bottom, under the thumb. A tap outside closes them.
#[component]
fn Sheet(top: bool, title: String, sub: String, on_close: EventHandler<()>, children: Element) -> Element {
    let (justify, radius, edge) = if top {
        (
            "flex-start",
            format!("0 0 {R_MD} {R_MD}"),
            format!("border-bottom: 1px solid {RULE_STRONG};"),
        )
    } else {
        (
            "flex-end",
            format!("{R_MD} {R_MD} 0 0"),
            format!("border-top: 1px solid {RULE_STRONG};"),
        )
    };
    rsx! {
        div { "data-signal-sheet": "{title}", style: "position: absolute; left: 0; top: 0; right: 0; bottom: 0; z-index: 20; display: flex; flex-direction: column; justify-content: {justify};",
            button {
                "aria-label": "Close",
                style: "position: absolute; left: 0; top: 0; right: 0; bottom: 0; border: none; background: rgba(0,0,0,0.66); cursor: default;",
                onclick: move |_| on_close.call(()),
            }
            div { style: "position: relative; max-height: {pick(top, 92, 95)}%; display: flex; flex-direction: column; background: {SHEET_2}; {edge} border-radius: {radius};",
                div { style: "display: flex; flex-direction: column;",
                    if !top {
                        span { style: "align-self: center; width: 36px; height: 4px; border-radius: 2px; background: {DIM}; margin-top: 8px;" }
                    }
                    header { style: "display: flex; align-items: center; gap: 10px; min-height: 52px; padding: 6px 18px 10px; border-bottom: 1px solid {RULE}; box-sizing: border-box;",
                        div { style: "flex: 1; min-width: 0;",
                            div { style: "font-size: 18px; font-weight: 750; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;", "{title}" }
                            if !sub.is_empty() {
                                div { style: "font-size: 13px; color: {INK_3};", "{sub}" }
                            }
                        }
                    }
                }
                div { style: "overflow-y: auto; min-height: 0;", {children} }
            }
        }
    }
}

/// The library's sets: Upcoming, Past and No date, each with its date as a
/// block (old `SetsBody`).
#[component]
fn SetsBody(sets: Vec<SetlistCard>, open: Option<SetlistId>, on_pick: EventHandler<SetlistId>) -> Element {
    let today = today();
    let shown: Vec<SetlistCard> = sets.into_iter().filter(|set| !set.studio).collect();
    let mut upcoming: Vec<SetlistCard> = shown
        .iter()
        .filter(|set| set.date.is_some_and(|date| days_of(date) >= days_of(today)))
        .cloned()
        .collect();
    upcoming.sort_by_key(|set| set.date.map(days_of));
    let mut past: Vec<SetlistCard> = shown
        .iter()
        .filter(|set| set.date.is_some_and(|date| days_of(date) < days_of(today)))
        .cloned()
        .collect();
    past.sort_by_key(|set| std::cmp::Reverse(set.date.map(days_of)));
    let undated: Vec<SetlistCard> = shown.iter().filter(|set| set.date.is_none()).cloned().collect();
    rsx! {
        div { style: "padding-bottom: 14px;",
            SetGroup { label: "Upcoming", rows: upcoming, open: open.clone(), on_pick }
            SetGroup { label: "Past", rows: past, open: open.clone(), on_pick }
            SetGroup { label: "No date", rows: undated, open, on_pick }
        }
    }
}

#[component]
fn SetGroup(label: &'static str, rows: Vec<SetlistCard>, open: Option<SetlistId>, on_pick: EventHandler<SetlistId>) -> Element {
    if rows.is_empty() {
        return rsx! {};
    }
    let today = today();
    rsx! {
        div {
            div { style: "padding: 14px 18px 6px; font-size: 12px; font-weight: 700; letter-spacing: 0.1em; text-transform: uppercase; color: {INK_3};", "{label}" }
            for set in rows {
                {
                    let on = open.as_ref() == Some(&set.id);
                    let parts = set.date.map(date_parts);
                    let when = set.date.map(|date| when_label(date, today)).unwrap_or_default();
                    let songs = set.songs;
                    let id = set.id.clone();
                    rsx! {
                        button {
                            key: "{set.id.0}",
                            "data-signal-set": "{set.name}",
                            style: "width: 100%; box-sizing: border-box; min-height: 64px; padding: 8px 14px 8px 18px; display: flex; align-items: center; gap: 14px; text-align: left; justify-content: flex-start; border: none; border-top: 1px solid {RULE}; background: {pick(on, UP, CLEAR)}; color: {INK}; font-family: {FONT}; cursor: pointer;",
                            onclick: move |_| on_pick.call(id.clone()),
                            // The date as a block: the day large, month and weekday small.
                            span { style: "width: 44px; flex-shrink: 0; display: flex; flex-direction: column; align-items: center; line-height: 1;",
                                span { style: "font-size: 12px; font-weight: 700; letter-spacing: 0.08em; text-transform: uppercase; color: {INK_3};", "{parts.map_or(\"—\", |p| p.0)}" }
                                span { style: "font-size: 22px; font-weight: 750; margin: 2px 0;", if let Some(p) = parts { "{p.1}" } }
                                span { style: "font-size: 12px; color: {INK_3};", "{parts.map_or(\"\", |p| p.2)}" }
                            }
                            span { style: "flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 4px;",
                                span { style: "font-size: 16px; font-weight: {pick(on, 750, 620)}; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;", "{set.name}" }
                                span { style: "display: flex; align-items: center; gap: 8px;",
                                    span { style: "font-size: 13px; color: {INK_3};",
                                        "{songs} {pick(songs == 1, \"song\", \"songs\")}"
                                        if !when.is_empty() { " · {when}" }
                                    }
                                }
                            }
                            if on {
                                span { style: "flex-shrink: 0; font-size: 12px; font-weight: 700; letter-spacing: 0.1em; text-transform: uppercase; padding: 2px 6px; border-radius: 4px; background: {FILL_ON}; color: {FOCUS_FG};", "Open" }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The search field: a magnifier, the text, and a × to clear it (Escape
/// clears it too).
#[component]
fn SongSearch(query: Signal<String>) -> Element {
    let mut query = query;
    let q = query();
    rsx! {
        div { style: "flex-shrink: 0; padding: 8px 12px; border-bottom: 1px solid {RULE};",
            label {
                style: "display: flex; align-items: center; gap: 8px; height: 40px; padding: 0 4px 0 12px; border-radius: {R}; background: {FILL};",
                svg { width: "15", height: "15", view_box: "0 0 16 16", style: "flex-shrink: 0;",
                    circle { cx: "7", cy: "7", r: "4.8", fill: "none", stroke: INK_3, stroke_width: "1.6" }
                    path { d: "M10.6 10.6 14 14", stroke: INK_3, stroke_width: "1.6", stroke_linecap: "round" }
                }
                signal_live_view::KeysBack {}
                input {
                    "data-testid": "setlist-search",
                    "aria-label": "Find a song",
                    value: "{q}",
                    placeholder: "Find a song",
                    style: "flex: 1; min-width: 0; height: 100%; border: none; background: transparent; color: {INK}; font-size: 15px; font-family: {FONT};",
                    oninput: move |e| query.set(e.value()),
                    onkeydown: move |e: KeyboardEvent| {
                        if e.key() == Key::Named(NamedKey::Escape) {
                            query.set(String::new());
                        }
                    },
                }
                if !q.is_empty() {
                    button {
                        "data-testid": "setlist-search-clear",
                        "aria-label": "Clear the search",
                        style: "width: 36px; height: 36px; flex-shrink: 0; display: flex; align-items: center; justify-content: center; border: none; background: transparent; padding: 0; cursor: pointer;",
                        onclick: move |_| query.set(String::new()),
                        svg { width: "12", height: "12", view_box: "0 0 12 12",
                            path { d: "M2 2l8 8M10 2l-8 8", stroke: INK_3, stroke_width: "1.7", stroke_linecap: "round" }
                        }
                    }
                }
            }
        }
    }
}

/// The three-line grip, in `ink`.
#[component]
fn Grip(ink: String, faded: bool) -> Element {
    rsx! {
        svg { width: "14", height: "12", view_box: "0 0 14 12",
            path { d: "M1.5 2h11M1.5 6h11M1.5 10h11", stroke: "{ink}", stroke_opacity: if faded { "0.45" } else { "1" }, stroke_width: "1.7", stroke_linecap: "round" }
        }
    }
}

/// A played song's name, struck through by hand.
#[component]
fn Strike() -> Element {
    rsx! {
        svg { view_box: "0 0 100 10", preserve_aspect_ratio: "none",
            style: "position: absolute; left: -4px; top: 50%; height: 12px; margin-top: -6px; width: calc(100% + 8px);",
            path { d: "M1 6 C 20 4.5, 40 6.8, 60 5.2 S 90 4.6, 99 5.6", fill: "none", stroke: INK_2, stroke_width: "1.6", vector_effect: "non-scaling-stroke" }
        }
    }
}

/// Now (live) or Next.
#[component]
fn Badge(live: bool, children: Element) -> Element {
    let (bg, fg) = if live { (LIVE_BG, LIVE) } else { (FILL, INK_2) };
    rsx! {
        span { style: "flex-shrink: 0; font-size: 12px; font-weight: 700; letter-spacing: 0.1em; text-transform: uppercase; padding: 2px 6px; border-radius: 4px; background: {bg}; color: {fg};",
            {children}
        }
    }
}

/// A patch with the stack it lands on: the stack named in its colour.
#[component]
fn PatchChip(patch: String, small: bool, lit: bool) -> Element {
    let stack = stack_named_in(&patch);
    let tape = tape_for(&stack);
    let stack_ink = if tape == TAPE_GAFFER {
        INK_3.to_string()
    } else {
        format!("color-mix(in oklab, {tape} 80%, white)")
    };
    let (pad, size, stack_size) = if small {
        ("2px 8px 2px 7px", 12, 10.5)
    } else {
        ("5px 9px 5px 8px", 13, 11.0)
    };
    rsx! {
        span { "data-signal-patch": "{patch}", style: "display: inline-flex; align-items: center; gap: 7px; min-width: 0; max-width: 100%; padding: {pad}; border-radius: 4px; background: {pick(lit, FILL_ON, FILL)}; color: {pick(lit, INK, INK_2)}; font-size: {size}px; font-weight: 600; white-space: nowrap; box-sizing: border-box;",
            if !stack.is_empty() {
                span { style: "flex-shrink: 0; font-size: {stack_size}px; font-weight: 750; letter-spacing: 0.07em; text-transform: uppercase; color: {stack_ink};", "{stack}" }
            }
            span { style: "overflow: hidden; text-overflow: ellipsis;", "{patch}" }
        }
    }
}

/// A song's row: the grip, its number on its colour, its name, Now /
/// Next, its key and tempo, what it starts on; ⋯ (and a right-click) its
/// menu.
#[component]
fn SongRow(
    song: SongLine,
    index: usize,
    mark: Mark,
    open: bool,
    actions: Option<SetlistActions>,
    #[props(default)] rigs: Vec<String>,
    on_start: EventHandler<EntryId>,
) -> Element {
    let colour = song_colour(&song.title);
    let up = mark == Mark::Now;
    let played = mark == Mark::Done;
    let number_bg = if played {
        format!("color-mix(in srgb, {colour} 35%, {SHEET})")
    } else {
        colour.to_owned()
    };
    let bg = if open { tint(colour, pick(up, 7, 4)) } else { CLEAR.to_string() };
    let (key_chip, key_rest) = split_key(&song.key);
    let start = song
        .sections
        .first()
        .map(|section| section.patch.clone())
        .filter(|patch| !patch.is_empty());
    let own_rig = own_rig(song.profile.as_deref(), song.rig.as_ref());
    let sections = song.sections.len();
    let has_more = start.is_some() || own_rig.is_some() || (!open && sections > 0);
    let entry = song.entry;
    let bpm = song.bpm.filter(|bpm| *bpm > 0.0).map(|bpm| format!("{bpm:.0} BPM"));
    let items = vec![
        Item::head(format!("{} · {}", index + 1, song.title)),
        Item::run("go", "Play from here").unless(up.then(|| "It's up now".to_string())),
        Item::Sep,
        Item::run("start", "Starts on…")
            .detail(start.clone().unwrap_or_else(|| "default".to_string()))
            .unless((sections == 0).then(|| "No sections yet: add one first".to_string())),
    ]
    .into_iter()
    .chain(profile_items(&rigs, song.profile.as_deref()))
    .collect::<Vec<_>>();
    let pick_handler = EventHandler::new(move |p: Picked| match p.id.as_str() {
        "go" => {
            if let Some(actions) = actions {
                actions.pick.call(entry);
            }
        }
        "start" => on_start.call(entry),
        id => {
            if let (Some(actions), Some(profile)) = (actions, profile_picked(id)) {
                actions.profile.call((entry, profile));
            }
        }
    });
    rsx! {
        RowMenu {
            items: items.clone(),
            on_pick: pick_handler,
            style: "position: relative; display: flex; align-items: stretch; min-height: 64px; border-top: 1px solid {RULE}; background: {bg};",
            div {
                "data-signal-setlist-song": "{song.title}",
                "data-signal-setlist-at": "{index}",
                "data-signal-setlist-mark": mark.word(),
                style: "flex: 1; min-width: 0; display: flex; align-items: stretch;",
                if up {
                    span { style: "position: absolute; left: 0; top: 0; bottom: 0; width: 3px; background: {colour};" }
                }
                span { style: "width: 34px; flex-shrink: 0; display: flex; align-items: center; justify-content: center;",
                    Grip { ink: colour.to_owned(), faded: played }
                }
                button {
                    "aria-label": if up { format!("{}, playing", song.title) } else { song.title.clone() },
                    style: "flex: 1; min-width: 0; display: flex; align-items: center; justify-content: flex-start; gap: 10px; padding: 8px 2px 8px 0; text-align: left; background: transparent; border: none; color: inherit; font: inherit; cursor: pointer;",
                    onclick: move |_| if !up && let Some(actions) = actions { actions.pick.call(entry) },
                    span { style: "width: 28px; height: 28px; border-radius: 7px; flex-shrink: 0; display: flex; align-items: center; justify-content: center; font-size: 14px; font-weight: 750; color: #0b0b0e; background: {number_bg};",
                        "{index + 1}"
                    }
                    span { style: "flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 3px;",
                        // The title first, the whole width: it gives way last.
                        span { style: "display: flex; align-items: center; gap: 8px; min-width: 0;",
                            span { style: "position: relative; flex: 1 1 auto; min-width: 0; font-size: 17px; font-weight: {pick(up, 750, 600)}; color: {pick(played, INK_3, INK)}; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;",
                                "{song.title}"
                                if played { Strike {} }
                            }
                            if up { Badge { live: true, "Now" } }
                            if mark == Mark::Next { Badge { live: false, "Next" } }
                        }
                        // Then the key and the tempo, then what else the chart
                        // says of the key — that truncates first.
                        if !key_chip.is_empty() || bpm.is_some() || !key_rest.is_empty() {
                            span { style: "display: flex; align-items: center; gap: 7px; min-width: 0; white-space: nowrap; overflow: hidden; font-size: 13px; color: {INK_3};",
                                if !key_chip.is_empty() {
                                    span { style: "flex-shrink: 0; min-width: 24px; height: 20px; padding: 0 5px; box-sizing: border-box; border: 1px solid {RULE_STRONG}; border-radius: 4px; display: flex; align-items: center; justify-content: center; font-size: 13px; font-weight: 650; color: {INK_2};",
                                        "{key_chip}"
                                    }
                                }
                                if let Some(bpm) = bpm {
                                    span { style: "flex-shrink: 0; font-weight: 600; color: {INK_2}; font-variant-numeric: tabular-nums;", "{bpm}" }
                                }
                                if !key_rest.is_empty() {
                                    span { style: "flex: 0 1 auto; min-width: 0; overflow: hidden; text-overflow: ellipsis;", "{key_rest}" }
                                }
                            }
                        }
                        if has_more {
                            span { style: "display: flex; align-items: center; gap: 6px; font-size: 13px; font-weight: 500; color: {INK_3}; min-width: 0; white-space: nowrap; overflow: hidden;",
                                if let Some(start) = start {
                                    PatchChip { patch: start, small: true, lit: false }
                                }
                                // Its own rig, in words — only when it isn't the set's.
                                if let Some(rig) = own_rig {
                                    span { "data-signal-setlist-rig": "rig", style: "flex-shrink: 0; color: {INK_2}; font-weight: 650;", "{rig}" }
                                }
                                if !open && sections > 0 {
                                    span { style: "flex-shrink: 0;", "{sections} sections" }
                                }
                            }
                        }
                    }
                }
            }
            div { "data-signal-song-menu": mark.word(), style: "display: flex; align-items: center;",
                MoreButton { items: items.clone(), label: format!("{} actions", song.title), on_pick: pick_handler }
            }
        }
    }
}

/// The song up's sections: one row each, the one on lit and opened into
/// the stacks, then Add a section.
#[component]
fn Sections(song: SongLine, on: Option<usize>, actions: Option<SetlistActions>, on_patch: EventHandler<(EntryId, usize)>) -> Element {
    let host = PopupHost::try_use();
    let colour = song_colour(&song.title);
    let entry = song.entry;
    let names: Vec<String> = song.sections.iter().map(|section| section.name.clone()).collect();
    let count = names.len();
    let mut add_el = use_signal(|| None::<std::rc::Rc<MountedData>>);
    let edit = move |change: CueEdit| {
        if let Some(actions) = actions {
            actions.edit.call((entry, change));
        }
    };
    rsx! {
        div { "data-signal-sections": "{song.title}", style: "position: relative; padding: 2px 0 10px; background: {tint(colour, 7)};",
            span { style: "position: absolute; left: 0; top: 0; bottom: 0; width: 3px; background: {colour};" }
            for (j, section) in song.sections.iter().enumerate() {
                div { key: "{j}-{section.name}", style: "position: relative;",
                    SectionRow {
                        song: song.clone(),
                        section: section.clone(),
                        index: j,
                        count,
                        names: names.clone(),
                        mark: Mark::of(j, on),
                        actions,
                        on_patch,
                    }
                    // The section playing opens into the stacks.
                    if on == Some(j) {
                        signal_live_view::song_stacks::Stacks {
                            left: 46,
                            song_colour: colour.to_owned(),
                            own: (!section.patch.is_empty()).then(|| section.patch.clone()),
                            where_: section.name.clone(),
                            on_section_patch: move |patch: String| edit(CueEdit::SetPatch { section: j, patch }),
                        }
                    }
                }
            }
            // No sections: the song itself is what plays, so its stacks sit
            // under it.
            if song.sections.is_empty() {
                signal_live_view::song_stacks::Stacks { left: 34, song_colour: colour.to_owned() }
            }
            button {
                "data-signal-add-section": "",
                style: "display: flex; align-items: center; gap: 10px; width: 100%; min-height: 44px; padding: 0 14px 0 28px; border: none; background: transparent; color: {INK_2}; font-size: 14px; font-weight: 600; font-family: {FONT}; text-align: left; justify-content: flex-start; cursor: pointer;",
                onmounted: move |e| add_el.set(Some(e.data())),
                onclick: move |_| {
                    open_naming_under(host, add_el.peek().clone(), Item::name("add", "New section…", suggest_section(&names), "Add", names.clone()), EventHandler::new(move |p: Picked| {
                        edit(CueEdit::Add { at: count, section: p.text.clone(), patch: String::new() });
                    }));
                },
                span { style: "width: 16px; height: 16px; border-radius: 999px; border: 1px dashed {INK_3}; box-sizing: border-box; display: flex; align-items: center; justify-content: center;",
                    svg { width: "8", height: "8", view_box: "0 0 8 8",
                        path { d: "M4 0.5v7M0.5 4h7", stroke: INK_2, stroke_width: "1.5", stroke_linecap: "round" }
                    }
                }
                "Add a section"
            }
        }
    }
}

/// A section: its grip in the section's colour, its name, the patch it
/// plays; a tap plays it; ⋯ (and a right-click) plays, picks its patch,
/// renames, moves or deletes it.
#[component]
fn SectionRow(
    song: SongLine,
    section: SongSection,
    index: usize,
    count: usize,
    names: Vec<String>,
    mark: Mark,
    actions: Option<SetlistActions>,
    on_patch: EventHandler<(EntryId, usize)>,
) -> Element {
    let entry = song.entry;
    let colour = song_colour(&song.title);
    let is_now = mark == Mark::Now;
    let items = vec![
        Item::head(section.name.clone()),
        Item::run("go", "Play from here").unless(is_now.then(|| "It's playing".to_string())),
        Item::run("patch", "Patch…").detail(if section.patch.is_empty() {
            "keeps".to_string()
        } else {
            section.patch.clone()
        }),
        Item::name("rename", "Rename…", section.name.clone(), "Rename", names.clone()),
        Item::Sep,
        Item::run("earlier", "Move earlier").unless((index == 0).then(|| "Already first".to_string())),
        Item::run("later", "Move later").unless((index + 1 == count).then(|| "Already last".to_string())),
        Item::Sep,
        Item::delete("delete", "Delete section"),
    ];
    let edit = move |change: CueEdit| {
        if let Some(actions) = actions {
            actions.edit.call((entry, change));
        }
    };
    let pick_handler = EventHandler::new(move |p: Picked| match p.id.as_str() {
        "go" => {
            if let Some(actions) = actions {
                actions.section.call((entry, index));
            }
        }
        "patch" => on_patch.call((entry, index)),
        "rename" => edit(CueEdit::Rename {
            section: index,
            name: p.text.clone(),
        }),
        "earlier" => edit(CueEdit::Move {
            from: index,
            to: index.saturating_sub(1),
        }),
        "later" => edit(CueEdit::Move {
            from: index,
            to: index + 1,
        }),
        "delete" => edit(CueEdit::Delete { section: index }),
        _ => {}
    });
    let ink = match mark {
        Mark::Done => INK_3,
        Mark::Now => INK,
        Mark::Next | Mark::Ahead => INK_2,
    };
    let row_bg = if is_now { tint(colour, 18) } else { CLEAR.to_string() };
    let pin = if is_now {
        format!("box-shadow: 0 1px 0 {RULE_STRONG};")
    } else {
        String::new()
    };
    rsx! {
        RowMenu {
            items: items.clone(),
            on_pick: pick_handler,
            style: "position: relative; {pin} display: flex; align-items: center; min-height: 50px; background: {row_bg};",
            div {
                "data-signal-section": "{section.name}",
                "data-signal-section-at": "{index}",
                "data-signal-section-mark": mark.word(),
                style: "flex: 1; min-width: 0; display: flex; align-items: center;",
                // The grip, in the section's colour.
                span { style: "width: 40px; align-self: stretch; flex-shrink: 0; display: flex; align-items: center; justify-content: flex-end; padding-right: 6px; box-sizing: border-box;",
                    Grip { ink: section_colour(&section.name).to_owned(), faded: mark == Mark::Done }
                }
                button {
                    style: "position: relative; flex: 1; min-width: 0; display: flex; align-items: center; justify-content: flex-start; gap: 12px; min-height: 50px; padding: 4px 4px 4px 6px; text-align: left; background: transparent; border: none; border-radius: {R}; color: inherit; font: inherit; cursor: pointer;",
                    onclick: move |_| if let Some(actions) = actions { actions.section.call((entry, index)) },
                    span { style: "flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 3px;",
                        span { style: "min-width: 0; font-size: 15px; font-weight: {pick(is_now, 700, 520)}; color: {ink}; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;",
                            "{section.name}"
                        }
                    }
                    // What it plays.
                    span { style: "flex: 0 1 auto; max-width: 64%; min-width: 0; display: flex; padding-right: 10px;",
                        if section.patch.is_empty() {
                            span { style: "font-size: 13px; color: {INK_3}; padding: 0 4px;", "keeps" }
                        } else {
                            PatchChip { patch: section.patch.clone(), small: false, lit: is_now }
                        }
                    }
                }
            }
            div { "data-signal-section-menu": mark.word(), style: "display: flex;",
                MoreButton { items: items.clone(), label: format!("{} actions", section.name), on_pick: pick_handler }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rig_picked_for_a_song_is_named_over_the_one_its_session_brings() {
        let brings = SongRig::Rig {
            profile: "Its own".to_owned(),
            patches: Default::default(),
        };
        assert_eq!(own_rig(Some("Bass"), Some(&brings)).as_deref(), Some("Bass"));
        assert_eq!(own_rig(None, Some(&brings)).as_deref(), Some("Its own"));
        assert_eq!(own_rig(Some("Bass"), Some(&SongRig::NoRig)).as_deref(), Some("Bass"));
        assert_eq!(own_rig(None, None), None);
    }

    #[test]
    fn a_songs_menu_offers_the_sets_rig_and_each_profile_its_own_checked() {
        let rigs = ["Worship".to_owned(), "Rock".to_owned()];
        let checked = |items: &[Item]| -> Vec<String> {
            items
                .iter()
                .filter_map(|item| match item {
                    Item::Run { id, checked: true, .. } => Some(id.clone()),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(checked(&profile_items(&rigs, None)), ["plays:"]);
        assert_eq!(checked(&profile_items(&rigs, Some("rock"))), ["plays:Rock"]);
        assert!(profile_items(&[], None).is_empty(), "no rigs, no choice");
        assert_eq!(profile_picked("plays:Rock"), Some(Some("Rock".to_owned())));
        assert_eq!(profile_picked("plays:"), Some(None));
        assert_eq!(profile_picked("start"), None);
    }

    #[test]
    fn a_row_is_done_now_next_or_ahead_of_the_one_up() {
        let marks: Vec<Mark> = (0..4).map(|i| Mark::of(i, Some(1))).collect();
        assert_eq!(marks, [Mark::Done, Mark::Now, Mark::Next, Mark::Ahead]);
        assert_eq!(Mark::of(0, None), Mark::Ahead, "none up: all to come");
    }

    #[test]
    fn a_section_is_coloured_by_its_type() {
        assert_eq!(section_colour("Verse 2"), "#34d399");
        assert_eq!(section_colour("Chorus"), "#3b82f6");
        assert_eq!(section_colour("Pre-Chorus"), "#bfdbfe", "a pre takes its parent's light shade");
        assert_eq!(section_colour("Whatever"), SLATE);
    }

    #[test]
    fn a_key_splits_into_its_chip_and_the_rest() {
        assert_eq!(split_key("C# sig (A#m7-D#m7-F#)"), ("C#".to_owned(), "A#m7-D#m7-F#".to_owned()));
        assert_eq!(split_key("Db sig, Bbm"), ("Db".to_owned(), "Bbm".to_owned()));
        assert_eq!(split_key("F"), ("F".to_owned(), String::new()));
    }

    #[test]
    fn a_patch_names_its_stack() {
        assert_eq!(stack_named_in("Ambient Delay Flute"), "Ambient");
        assert_eq!(stack_named_in("Clean Verb"), "Clean");
        assert_eq!(stack_named_in("Swell"), "");
    }

    #[test]
    fn a_song_answers_every_word_in_its_title_or_key() {
        assert!(song_matches("", "Washed", "B"));
        assert!(song_matches("wash b", "Washed", "B"));
        assert!(song_matches("dont", "Don't Stop", ""));
        assert!(!song_matches("amaz", "Washed", "B"));
    }
}
