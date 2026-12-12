//! The rig screen's sidebar in its Setlist tab: old Signal's setlist
//! sidebar, ported as it was (old Studio `perform-ui/src/setlist.rs`,
//! `TabletSetlist`, and its `search.rs` and `colors.rs`).
//!
//!   Header   the set's name, its date and kind in words, the set as a bar
//!            of song colours, and where it is (`2 / 6`).
//!   Search   Find a song: every word typed in its title or its key.
//!   Songs    a grip, the number on the song's colour, the name (struck
//!            when played), Now / Next; under it the key, the tempo and the
//!            rest of the key's line; then the patch it starts on, its rig
//!            and, folded, how many sections. A tap on another song plays
//!            it.
//!   Sections the song up is open on its sections (the cue sheet's): the
//!            grip in the section's colour, the name, the patch it plays
//!            with its stack named in its colour; the one on is lit, the
//!            next marked Next. A tap plays that section.

use dioxus::prelude::*;
use launcher_model::{RowKind, RunningOrder, SongRig};
use setlist::EntryId;
use signal_live_view::colors::{TAPE_GAFFER, name_colour, tape_for};
use signal_live_view::tokens::{CLEAR, FILL, FILL_ON, FONT, HEADER_H, INK, INK_2, INK_3, LIVE, LIVE_BG, R, RULE, RULE_STRONG, SHEET, pick, tint};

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
    let end = key.find(|c: char| c.is_whitespace() || matches!(c, '(' | ',' | ';')).unwrap_or(key.len());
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
    patch.split_whitespace().find(|word| tape_for(word) != TAPE_GAFFER).map(str::to_owned).unwrap_or_default()
}

/// Lowercased, with only its letters, digits and spaces left.
fn bare(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).flat_map(char::to_lowercase).collect()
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
    sections: Vec<SongSection>,
}

/// The set `order`, the song Session plays (`playing`) or the pedal's
/// place (`place`: the song and its section) marked, each song's
/// `sections` under it. A song tapped is `on_pick`, a section tapped
/// `on_section`.
#[component]
pub fn SetlistSide(
    order: Option<RunningOrder>,
    playing: Option<(EntryId, bool)>,
    #[props(default)] place: Option<(EntryId, usize)>,
    #[props(default)] sections: Vec<(EntryId, Vec<SongSection>)>,
    #[props(default)] on_pick: Option<EventHandler<EntryId>>,
    #[props(default)] on_section: Option<EventHandler<(EntryId, usize)>>,
) -> Element {
    let query = use_signal(String::new);
    let Some(order) = order else {
        return rsx! {
            section { "data-signal-setlist": "none", style: "flex: 1; padding: 18px 16px; background: {SHEET}; color: {INK_3}; font: 14px {FONT};", "No set is open." }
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
                sections: sections.iter().find(|(entry, _)| *entry == row.entry).map(|(_, each)| each.clone()).unwrap_or_default(),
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
    rsx! {
        section { "data-signal-setlist": "set", style: "position: relative; flex: 1; min-height: 0; display: flex; flex-direction: column; overflow: hidden; background: {SHEET}; font-family: {FONT}; color: {INK};",
            SetHeader { name: order.name.clone(), detail: order.detail.clone(), songs: songs.iter().map(|song| song.title.clone()).collect::<Vec<_>>(), at }
            if !songs.is_empty() {
                SongSearch { query }
            }
            div { style: "position: relative; flex: 1; min-height: 0; overflow-y: auto;",
                for (i, song) in songs.iter().enumerate().filter(|(i, _)| shown[*i]) {
                    div { key: "{i}-{song.title}",
                        SongRow {
                            song: song.clone(),
                            index: i,
                            mark: Mark::of(i, at),
                            open: at == Some(i),
                            on_pick: move |entry| if let Some(pick) = on_pick { pick.call(entry) },
                        }
                        if at == Some(i) {
                            Sections {
                                song: song.clone(),
                                on: section_at,
                                on_section: move |pick| if let Some(go) = on_section { go.call(pick) },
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
                    div { style: "padding: 28px 20px; font-size: 18px; font-weight: 700;", "No songs yet" }
                }
            }
        }
    }
}

/// The set's head: its name, its words (date · kind), and the set as a bar
/// of song colours — played ones dim, the one up full and taller — and its
/// place.
#[component]
fn SetHeader(name: String, detail: String, songs: Vec<String>, at: Option<usize>) -> Element {
    let count = songs.len();
    let place = at.map_or(0, |at| at + 1);
    rsx! {
        header { style: "flex-shrink: 0; height: {HEADER_H}px; padding: 0 6px 0 18px; border-bottom: 1px solid {RULE}; display: flex; flex-direction: column; justify-content: center; gap: 7px; box-sizing: border-box;",
            div { style: "display: flex; align-items: center; gap: 2px;",
                div { style: "flex: 1; min-width: 0; min-height: 44px; display: flex; flex-direction: column; justify-content: center; align-items: flex-start; gap: 3px;",
                    span { style: "display: flex; align-items: center; gap: 8px; min-width: 0; max-width: 100%;",
                        span { "data-signal-setlist-name": "", style: "min-width: 0; font-size: 21px; font-weight: 750; letter-spacing: -0.02em; line-height: 1.1; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;", "{name}" }
                    }
                    if !detail.is_empty() {
                        div { style: "display: flex; align-items: center; gap: 6px; max-width: 100%; font-size: 13px; font-weight: 560; color: {INK_3}; white-space: nowrap; overflow: hidden;",
                            span { style: "width: 7px; height: 7px; border-radius: 999px; flex-shrink: 0; background: {name_colour(&name)};" }
                            span { style: "overflow: hidden; text-overflow: ellipsis;", "{detail}" }
                        }
                    }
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
    let stack_ink = if tape == TAPE_GAFFER { INK_3.to_string() } else { format!("color-mix(in oklab, {tape} 80%, white)") };
    let (pad, size, stack_size) = if small { ("2px 8px 2px 7px", 12, 10.5) } else { ("5px 9px 5px 8px", 13, 11.0) };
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
/// Next, its key and tempo, what it starts on.
#[component]
fn SongRow(song: SongLine, index: usize, mark: Mark, open: bool, on_pick: EventHandler<EntryId>) -> Element {
    let colour = song_colour(&song.title);
    let up = mark == Mark::Now;
    let played = mark == Mark::Done;
    let number_bg = if played { format!("color-mix(in srgb, {colour} 35%, {SHEET})") } else { colour.to_owned() };
    let bg = if open { tint(colour, 7) } else { CLEAR.to_string() };
    let (key_chip, key_rest) = split_key(&song.key);
    let start = song.sections.first().map(|section| section.patch.clone()).filter(|patch| !patch.is_empty());
    let own_rig = match &song.rig {
        Some(SongRig::Rig { profile, .. }) => Some(profile.clone()),
        Some(SongRig::NoRig) | None => None,
    };
    let sections = song.sections.len();
    let has_more = start.is_some() || own_rig.is_some() || (!open && sections > 0);
    let entry = song.entry;
    let bpm = song.bpm.filter(|bpm| *bpm > 0.0).map(|bpm| format!("{bpm:.0} BPM"));
    rsx! {
        div {
            "data-signal-setlist-song": "{song.title}",
            "data-signal-setlist-at": "{index}",
            "data-signal-setlist-mark": mark.word(),
            style: "position: relative; display: flex; align-items: stretch; min-height: 64px; border-top: 1px solid {RULE}; background: {bg};",
            if up {
                span { style: "position: absolute; left: 0; top: 0; bottom: 0; width: 3px; background: {colour};" }
            }
            span { style: "width: 34px; flex-shrink: 0; display: flex; align-items: center; justify-content: center;",
                Grip { ink: colour.to_owned(), faded: played }
            }
            button {
                "aria-label": if up { format!("{}, playing", song.title) } else { song.title.clone() },
                style: "flex: 1; min-width: 0; display: flex; align-items: center; justify-content: flex-start; gap: 10px; padding: 8px 14px 8px 0; text-align: left; background: transparent; border: none; color: inherit; font: inherit; cursor: pointer;",
                onclick: move |_| if !up { on_pick.call(entry) },
                span { style: "width: 28px; height: 28px; border-radius: 7px; flex-shrink: 0; display: flex; align-items: center; justify-content: center; font-size: 14px; font-weight: 750; color: #0b0b0e; background: {number_bg};",
                    "{index + 1}"
                }
                span { style: "flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 3px;",
                    span { style: "display: flex; align-items: center; gap: 8px; min-width: 0;",
                        span { style: "position: relative; flex: 1 1 auto; min-width: 0; font-size: 17px; font-weight: {pick(up, 750, 600)}; color: {pick(played, INK_3, INK)}; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;",
                            "{song.title}"
                            if played { Strike {} }
                        }
                        if up { Badge { live: true, "Now" } }
                        if mark == Mark::Next { Badge { live: false, "Next" } }
                    }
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
                            if let Some(rig) = own_rig {
                                span { "data-signal-setlist-rig": "rig", style: "flex-shrink: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; color: {INK_2}; font-weight: 650;", "{rig}" }
                            }
                            if !open && sections > 0 {
                                span { style: "flex-shrink: 0;", "{sections} sections" }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The song up's sections: one row each, the one on lit.
#[component]
fn Sections(song: SongLine, on: Option<usize>, on_section: EventHandler<(EntryId, usize)>) -> Element {
    let colour = song_colour(&song.title);
    let entry = song.entry;
    rsx! {
        div { "data-signal-sections": "{song.title}", style: "position: relative; padding: 2px 0 10px; background: {tint(colour, 7)};",
            span { style: "position: absolute; left: 0; top: 0; bottom: 0; width: 3px; background: {colour};" }
            for (j, section) in song.sections.iter().enumerate() {
                {
                    let mark = Mark::of(j, on);
                    let is_now = mark == Mark::Now;
                    let ink = match mark {
                        Mark::Done => INK_3,
                        Mark::Now => INK,
                        Mark::Next | Mark::Ahead => INK_2,
                    };
                    let row_bg = if is_now { tint(colour, 18) } else { CLEAR.to_string() };
                    let shadow = if is_now { format!("box-shadow: 0 1px 0 {RULE_STRONG};") } else { String::new() };
                    rsx! {
                        div {
                            key: "{j}-{section.name}",
                            "data-signal-section": "{section.name}",
                            "data-signal-section-at": "{j}",
                            "data-signal-section-mark": mark.word(),
                            style: "position: relative; display: flex; align-items: center; min-height: 50px; background: {row_bg}; {shadow}",
                            span { style: "width: 40px; align-self: stretch; flex-shrink: 0; display: flex; align-items: center; justify-content: flex-end; padding-right: 6px; box-sizing: border-box;",
                                Grip { ink: section_colour(&section.name).to_owned(), faded: mark == Mark::Done }
                            }
                            button {
                                style: "position: relative; flex: 1; min-width: 0; display: flex; align-items: center; justify-content: flex-start; gap: 12px; min-height: 50px; padding: 4px 4px 4px 6px; text-align: left; background: transparent; border: none; border-radius: {R}; color: inherit; font: inherit; cursor: pointer;",
                                onclick: move |_| on_section.call((entry, j)),
                                span { style: "flex: 1; min-width: 0; display: flex; align-items: center; gap: 8px;",
                                    span { style: "min-width: 0; font-size: 15px; font-weight: {pick(is_now, 700, 520)}; color: {ink}; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;",
                                        "{section.name}"
                                    }
                                    if mark == Mark::Next { Badge { live: false, "Next" } }
                                }
                                span { style: "flex: 0 1 auto; max-width: 64%; min-width: 0; display: flex; padding-right: 10px;",
                                    if section.patch.is_empty() {
                                        span { style: "font-size: 13px; color: {INK_3}; padding: 0 4px;", "keeps" }
                                    } else {
                                        PatchChip { patch: section.patch.clone(), small: false, lit: is_now }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
