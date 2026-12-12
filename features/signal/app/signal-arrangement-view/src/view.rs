//! The arrangement on screen: the shared one (`SongArrangement`) dressed
//! in Signal's tokens, the Patches lane under the reference, and under the
//! lanes the edit row for the part the song is placed at: its patch
//! change and the patches to pick, or Add where it has none; Move to the
//! part before or after, Delete.

use std::rc::Rc;

use dioxus::prelude::*;
use signal_cues::Cue;
use signal_live_view::tokens::{FILL, FONT, INK, INK_2, INK_3, LIVE, ON_LIVE, RULE, RULE_STRONG, SHEET, WELL};
use song_arrangement::{Arrangement, Ask, SongArrangement};

use crate::SongRef;
use crate::patches::{self, Part};

/// The patches' colours, in the order they're offered.
const COLOURS: [u32; 8] = [0x2F_D6_73, 0x38_BD_F8, 0xFA_C0_53, 0xF4_72_B6, 0xA7_8B_FA, 0xFB_92_3C, 0x2D_D4_BF, 0xE8_79_F9];

/// Signal's tokens as the arrangement's colours.
const DRESS: &str = "--sa-ground:#050a06; --sa-ink:#edf1ee; --sa-line:#1d251f; --sa-button:#0e1610; --sa-accent:#2fd673; --sa-on-accent:#051309; --sa-dim:#99a19a;";

/// Song `song`'s arrangement with `cues` (the cue sheet's for it) as its
/// Patches lane; `on` the cue playing. A click places the song there and
/// asks for the cue in force (`on_cue`, by its place in `cues`); an edit
/// hands the sheet it makes to `on_cues`. `patches` are the profile's.
#[component]
pub fn SignalArrangement(
    title: String,
    song: SongRef,
    cues: Vec<Cue>,
    patches: Vec<String>,
    on: Option<usize>,
    on_cue: EventHandler<usize>,
    on_cues: EventHandler<Vec<Cue>>,
    /// Why the sheet can't be written, when it can't (edits are offered
    /// but refused), or the last write's trouble.
    #[props(default)]
    trouble: Option<String>,
) -> Element {
    let parts = use_memo(use_reactive!(|song| patches::parts(&song.0.base.sections)));
    let offered = patches::offered(&patches, &cues);
    let arrangement = use_memo(use_reactive!(|song, cues, patches| {
        let offered = patches::offered(&patches, &cues);
        let colour = |patch: &str| offered.iter().position(|each| each.eq_ignore_ascii_case(patch)).map(|at| COLOURS[at % COLOURS.len()]);
        let lane = patches::lane(&cues, &patches::parts(&song.0.base.sections), &colour);
        let peaks = |source: &str| song.0.peaks.get(source).cloned();
        Rc::new(Arrangement::of(&song.0.base, song.0.markers.clone(), &peaks, vec![lane]))
    }));
    // Where the song is placed: a click, else the start of the playing
    // cue's part (when the cue playing changes from outside: the pedal,
    // the sidebar).
    let start_of = move |cues: &[Cue], on: Option<usize>| on.and_then(|cue| cues.get(cue)).and_then(|cue| patches::part_of(&parts.peek(), cue)).map(|part| parts.peek()[part].start);
    let mut position = use_signal(|| start_of(&cues, on).unwrap_or(0.0));
    use_effect(use_reactive!(|on, cues| {
        let here = patches::cue_at(&cues, &parts.peek(), *position.peek());
        if here != on
            && let Some(start) = start_of(&cues, on)
        {
            position.set(start);
        }
    }));
    let at = position();
    let part = patches::part_at(&parts.read(), at);
    let here = part.and_then(|part| patches::cue_on(&cues, &parts.read(), part));
    let ask = {
        let cues = cues.clone();
        move |ask: Ask| {
            // Signal has no transport: only a click (a seek) does anything.
            if let Ask::Seek(to) = ask {
                position.set(to.max(0.0));
                if let Some(cue) = patches::cue_at(&cues, &parts.peek(), to) {
                    on_cue.call(cue);
                }
            }
        }
    };
    rsx! {
        div { "data-signal-arrangement": "{title}", style: "flex:1; min-height:0; height:100%; display:flex; flex-direction:column; gap:8px; padding:10px; box-sizing:border-box; background:{WELL}; font-family:{FONT}; {DRESS}",
            div { style: "flex:1; min-height:0; display:flex; flex-direction:column;",
                SongArrangement { arrangement, position, playing: false, looping: false, on_ask: ask, panel: 104.0 }
            }
            EditRow { parts: parts(), part, here, cues: cues.clone(), offered, on_cues, trouble }
        }
    }
}

/// The edit row: the part the song is placed at, its patch change (the
/// patches to pick, Move and Delete) or Add.
#[component]
fn EditRow(parts: Vec<Part>, part: Option<usize>, here: Option<usize>, cues: Vec<Cue>, offered: Vec<String>, on_cues: EventHandler<Vec<Cue>>, trouble: Option<String>) -> Element {
    let Some(part) = part else {
        return rsx! {
            Row { span { style: "color:{INK_3};", "Click a section to place the song there and play its patch. Signal has no transport: Play and Loop do nothing here." } }
        };
    };
    let name = parts[part].name.clone();
    let edit = move |next: Option<Vec<Cue>>| {
        if let Some(next) = next {
            on_cues.call(next);
        }
    };
    let playing = here.map(|cue| cues[cue].patch.clone());
    let neighbour = |step: isize| part.checked_add_signed(step).filter(|each| *each < parts.len() && patches::cue_on(&cues, &parts, *each).is_none());
    let (before, after) = (neighbour(-1), neighbour(1));
    rsx! {
        Row {
            span { "data-arrangement-part": "{name}", style: "font-weight:750; color:{INK}; white-space:nowrap;", "{name}" }
            span { style: "color:{INK_3}; white-space:nowrap;",
                if here.is_some() { "plays" } else { "no change · add" }
            }
            div { style: "flex:1; min-width:0; display:flex; gap:6px; overflow:hidden; flex-wrap:wrap;",
                for (at, patch) in offered.iter().cloned().enumerate() {
                    {
                        let on = playing.as_deref().is_some_and(|playing| playing.eq_ignore_ascii_case(&patch));
                        let colour = COLOURS[at % COLOURS.len()];
                        let (cues, parts, chosen) = (cues.clone(), parts.clone(), patch.clone());
                        rsx! {
                            button {
                                key: "{patch}",
                                "data-arrangement-patch": "{patch}",
                                "aria-pressed": "{on}",
                                style: "{chip(on)} border-left:4px solid #{colour:06x};",
                                onclick: move |_| edit(match here {
                                    Some(cue) => patches::set_patch(&cues, cue, &chosen),
                                    None => patches::add(&cues, &parts, part, &chosen),
                                }),
                                "{patch}"
                            }
                        }
                    }
                }
            }
            if let Some(cue) = here {
                button {
                    "data-arrangement-edit": "move-back",
                    disabled: before.is_none(),
                    title: "Move this patch change to the section before (one with none)",
                    style: "{chip(false)}",
                    onclick: {
                        let (cues, parts) = (cues.clone(), parts.clone());
                        move |_| edit(before.and_then(|to| patches::move_to(&cues, &parts, cue, to)))
                    },
                    "◀ Move"
                }
                button {
                    "data-arrangement-edit": "move-on",
                    disabled: after.is_none(),
                    title: "Move this patch change to the section after (one with none)",
                    style: "{chip(false)}",
                    onclick: {
                        let (cues, parts) = (cues.clone(), parts.clone());
                        move |_| edit(after.and_then(|to| patches::move_to(&cues, &parts, cue, to)))
                    },
                    "Move ▶"
                }
                button {
                    "data-arrangement-edit": "delete",
                    title: "Delete this patch change",
                    style: "{chip(false)}",
                    onclick: {
                        let cues = cues.clone();
                        move |_| edit(patches::delete(&cues, cue))
                    },
                    "Delete"
                }
            }
            if let Some(trouble) = trouble {
                span { "data-arrangement-trouble": "", style: "color:#fd7273; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; max-width:30%;", "{trouble}" }
            }
        }
    }
}

/// A row under the lanes.
#[component]
fn Row(children: Element) -> Element {
    rsx! {
        div { "data-arrangement-edit-row": "", style: "flex:none; min-height:44px; display:flex; align-items:center; gap:10px; padding:6px 10px; border:1px solid {RULE}; border-radius:8px; background:{SHEET}; box-sizing:border-box; font:600 13px {FONT}; color:{INK_2};",
            {children}
        }
    }
}

/// A chip's look, on (the patch playing here) or not.
fn chip(on: bool) -> String {
    let (ground, ink, line) = if on { (LIVE, ON_LIVE, LIVE) } else { (FILL, INK_2, RULE_STRONG) };
    format!("flex:none; height:32px; padding:0 12px; border-radius:6px; border:1px solid {line}; background:{ground}; color:{ink}; font:700 13px {FONT}; cursor:pointer;")
}
