//! The preset bar — old Signal's tablet `fx_row.rs` `FxPresetBar`, in the
//! foot bar's middle: the block's name small, ‹ its preset ›, a dot when
//! it plays changed, and ⋯ to save, rename or delete. Its block is the one
//! picked in the routing grid, else the playing scene's first drive (the
//! Kilt), else its amp (the Tone Hammer), else its first block.
//!
//!   a capture block (`nam`)   its presets are the captures in its
//!                             capture's folder; ‹ › swaps the next one in
//!                             live; no dot, no ⋯
//!   any other block           its kind's block presets (`presets.rs`);
//!                             ‹ › applies the next; ⋯ Save to it, New
//!                             preset…, Rename…, Delete
//!
//! Cut: the module presets and their variations (the drive / amp / Core
//! branch), the chip opening the presets in the sidebar.

use std::path::{Path, PathBuf};

use dioxus::prelude::*;
use signal::{Block, BlockKind};

use super::menu::{Item, MoreButton, Picked};
use super::tokens::*;
use crate::{adapter::Rig, rig};

/// A name for a new preset beside `mine`, none of theirs: saved under it as
/// it's offered, it replaces nothing.
fn free_preset(from: &str, mine: &[String]) -> String {
    let base = from
        .rsplit_once(' ')
        .filter(|(_, n)| n.parse::<u32>().is_ok())
        .map_or(from, |(base, _)| base);
    signal_performance::free_name(base, &mine.iter().map(String::as_str).collect::<Vec<_>>())
}

/// The block the bar is for.
fn bar_block(rig: &Rig) -> Option<Block> {
    let profile = rig.profile.read();
    let blocks = rig::blocks(&profile);
    let picked = rig.selected.read().clone();
    picked
        .and_then(|id| blocks.iter().find(|b| b.id == id).cloned())
        .or_else(|| blocks.iter().find(|b| b.id == "kilt").cloned())
        .or_else(|| blocks.iter().find(|b| b.id == "hammer").cloned())
        .or_else(|| blocks.first().cloned())
}

fn kind_of(b: &Block) -> String {
    match &b.kind {
        BlockKind::Signal(kind) => kind.clone(),
        BlockKind::Plugin(plugin) => plugin.id.clone(),
    }
}

/// The captures beside block `b`'s, in order, and where its own sits.
fn captures_beside(files: &dyn signal_performance::RigFiles, b: &Block) -> (Vec<PathBuf>, Option<usize>) {
    let Some(now) = b.state.as_deref() else { return (Vec::new(), None) };
    let all: Vec<PathBuf> = files.captures_beside(now).into_iter().map(PathBuf::from).collect();
    let at = all.iter().position(|p| *p == Path::new(now));
    (all, at)
}

/// The capture's short name: its file's, before any " - " settings list.
fn capture_name(path: &Path) -> String {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    stem.split(" - ").next().unwrap_or(&stem).to_owned()
}

/// One step from `at` through `n` things, either way round.
fn step(at: Option<usize>, n: usize, by: i32) -> Option<usize> {
    if n == 0 {
        return None;
    }
    let n = i64::try_from(n).ok()?;
    let from = at.map_or(if by > 0 { -1 } else { n }, |a| i64::try_from(a).unwrap_or(0));
    usize::try_from((from + i64::from(by)).rem_euclid(n)).ok()
}

#[component]
pub fn FxPresetBar() -> Element {
    let rig = use_context::<Rig>();
    let Some(b) = bar_block(&rig) else {
        return rsx! { span { style: "flex: 1;" } };
    };
    let label = rig::block_name(&b);
    // The block's name, short: an amp's is its unit, not its capture (the
    // chip says that), and none runs under the dock's switches.
    let tag_words = short(label.split(" · ").next().unwrap_or(&label), 18);
    let chip = format!(
        "height: {HIT}px; min-width: 0; flex-shrink: 1; max-width: 300px; display: flex; align-items: center; gap: 8px; padding: 0 14px; border: none; border-radius: {R}; background: {FILL_ON}; color: {INK}; font-size: 15px; font-weight: 650; white-space: nowrap; overflow: hidden; cursor: default;"
    );
    // A capture block: the captures in its folder.
    if kind_of(&b) == "nam" {
        let (all, at) = captures_beside(&*rig.live.files, &b);
        let shown = at.map_or_else(
            || b.state.as_deref().map(|p| capture_name(Path::new(p))).unwrap_or_default(),
            |i| capture_name(&all[i]),
        );
        let id = b.id.clone();
        let moves = step(at, all.len(), 1) != at;
        let go = move |by: i32| {
            let (rig, all, block) = (rig.clone(), all.clone(), id.clone());
            move |_| {
                if let Some(next) = step(at, all.len(), by)
                    && let Err(why) = rig.set_capture(&block, &all[next])
                {
                    rig.say(format!("Not swapped: {why}"));
                }
            }
        };
        return rsx! {
            div { style: "flex: 1; min-width: 0; display: flex; align-items: center; justify-content: center; gap: 6px; padding: 0 12px;",
                super::block_menu::BlockButton { block: b.clone(), words: tag_words.clone() }
                Arrow { left: true, on: moves, onclick: go(-1) }
                div { style: "{chip}", span { style: "overflow: hidden;", "{short(&shown, 30)}" } }
                Arrow { left: false, on: moves, onclick: go(1) }
            }
        };
    }

    // Any other block: its kind's block presets.
    let kind = kind_of(&b);
    let mine = rig.live.files.presets(&kind);
    let applied = rig.applied_here().remove(&b.id);
    let playing = applied
        .as_ref()
        .map(|(name, _)| name.clone())
        .filter(|name| mine.contains(name))
        .unwrap_or_default();
    let edited = applied.as_ref().is_some_and(|(_, p)| p.params != b.params || p.bypass != b.bypass) && !playing.is_empty();
    let at = mine.iter().position(|n| *n == playing);
    let mut items = vec![Item::head(if playing.is_empty() { label.clone() } else { playing.clone() })];
    if !playing.is_empty() {
        items.push(Item::run("update", format!("Save to {playing}")).unless((!edited).then(|| "Nothing changed".to_string())));
    }
    items.push(Item::name(
        "new",
        "New preset…",
        free_preset(if playing.is_empty() { &label } else { &playing }, &mine),
        "Save",
        mine.clone(),
    ));
    if !playing.is_empty() {
        items.push(Item::name("rename", "Rename…", playing.clone(), "Rename", mine.clone()));
        items.push(Item::Sep);
        items.push(Item::delete("delete", "Delete preset"));
    }
    let on_pick = {
        let (rig, block, kind, playing) = (rig.clone(), b.id.clone(), kind.clone(), playing.clone());
        EventHandler::new(move |x: Picked| match x.id.as_str() {
            "update" => rig.save_block_preset(&block, &kind, &playing),
            "new" => rig.save_block_preset(&block, &kind, &x.text),
            "rename" => rig.rename_block_preset(&block, &kind, &playing, &x.text),
            "delete" => rig.delete_block_preset(&block, &kind, &playing),
            _ => {}
        })
    };
    let id = b.id.clone();
    let moves = step(at, mine.len(), 1) != at;
    let go = move |by: i32| {
        let (rig, mine, block, kind) = (rig.clone(), mine.clone(), id.clone(), kind.clone());
        move |_| {
            if let Some(next) = step(at, mine.len(), by) {
                rig.apply_block_preset(&block, &kind, &mine[next]);
            }
        }
    };
    let shown = if playing.is_empty() {
        "No preset".to_string()
    } else {
        playing.clone()
    };
    rsx! {
        div { style: "flex: 1; min-width: 0; display: flex; align-items: center; justify-content: center; gap: 6px; padding: 0 12px;",
            super::block_menu::BlockButton { block: b.clone(), words: tag_words.clone() }
            Arrow { left: true, on: moves, onclick: go(-1) }
            div { style: "{chip}",
                span { style: "overflow: hidden; color: {pick(playing.is_empty(), INK_3, INK)};", "{shown}" }
                if edited {
                    span { style: "width: 8px; height: 8px; border-radius: 4px; background: #f59e0b; flex-shrink: 0;" }
                }
            }
            Arrow { left: false, on: moves, onclick: go(1) }
            MoreButton { label: format!("{label} preset actions"), items, on_pick }
        }
    }
}

/// To the one before or after; dim while there's no other to go to.
#[component]
fn Arrow(left: bool, on: bool, onclick: EventHandler<MouseEvent>) -> Element {
    rsx! {
        button {
            "data-preset-step": pick(left, "before", "after"),
            title: pick(left, "Previous", "Next"),
            disabled: !on,
            style: "width: {HIT}px; height: {HIT}px; display: flex; align-items: center; justify-content: center; border: none; border-radius: {R}; background: transparent; opacity: {pick(on, 1.0, 0.3)}; cursor: {pick(on, \"pointer\", \"default\")};",
            onclick: move |e| onclick.call(e),
            Chevron { left }
        }
    }
}

/// A step's chevron, drawn (a glyph set in the font sits off-centre and
/// changes weight with it).
#[component]
pub(crate) fn Chevron(left: bool) -> Element {
    rsx! {
        svg { width: "10", height: "16", view_box: "0 0 10 16",
            path { d: pick(left, "M8 2 2 8l6 6", "M2 2l6 6-6 6"), fill: "none", stroke: FOCUS_FG, stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round" }
        }
    }
}

/// `s` cut to `max` characters with "…" (Blitz has no `text-overflow`).
fn short(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut cut: String = s.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_presets_name_is_no_other_ones() {
        let mine = ["Lead".to_owned(), "Lead 2".to_owned()];
        assert_eq!(super::free_preset("Lead", &mine), "Lead 3");
        assert_eq!(super::free_preset("Lead 2", &mine), "Lead 3");
        assert_eq!(super::free_preset("Delay", &mine), "Delay");
    }

    #[test]
    fn a_long_name_is_cut_with_an_ellipsis_and_a_short_one_kept() {
        assert_eq!(short("Amp EQ", 18), "Amp EQ");
        assert_eq!(short("CLEAN - Fender Deluxe Reverb 1965", 12), "CLEAN - Fen…");
    }

    #[test]
    fn stepping_wraps_and_starts_from_either_end() {
        assert_eq!(step(Some(0), 3, 1), Some(1));
        assert_eq!(step(Some(2), 3, 1), Some(0));
        assert_eq!(step(Some(0), 3, -1), Some(2));
        assert_eq!(step(None, 3, 1), Some(0));
        assert_eq!(step(None, 3, -1), Some(2));
        assert_eq!(step(None, 0, 1), None);
    }

    #[test]
    fn a_captures_name_is_its_file_before_the_settings() {
        assert_eq!(capture_name(Path::new("/c/Full Flat - Gain 5, Bass 5.nam")), "Full Flat");
        assert_eq!(capture_name(Path::new("/c/Bethel tone hammer.nam")), "Bethel tone hammer");
    }
}
