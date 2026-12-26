//! REAPER left mouse modifiers. mm_ bits are Shift, Ctrl, Alt.
use crate::reaper::Preview;
use key_bindings::{Modifiers, MouseBinding, ReaperKeys};

fn row(place: &str, bits: u8, does: &str) -> MouseBinding {
    MouseBinding {
        place: place.into(),
        held: Modifiers {
            shift: bits & 1 != 0,
            ctrl: bits & 2 != 0,
            alt: bits & 4 != 0,
            meta: false,
        },
        does: does.into(),
    }
}

// A personal binding for the entire item covers both halves.
fn protects(mine: &MouseBinding, row: &MouseBinding) -> bool {
    mine.held == row.held && (mine.place == row.place || (mine.place == "item" && row.place == "item_lower"))
}

pub fn layout(set: &ReaperKeys, personal: &[MouseBinding]) -> Vec<MouseBinding> {
    let mut rows = vec![
        row("item", 0, "drag.move_item"),
        row("item", 1, "drag.move_item"),
        row("item", 2, "drag.copy_item"),
        row("item", 3, "drag.copy_item"),
        row("item", 4, "drag.slip"),
        row("item", 5, "drag.slip"),
        row("item_edge", 0, "drag.trim"),
        row("item_edge", 1, "drag.trim"),
        row("item_edge", 4, "drag.stretch"),
        row("fade_handle", 0, "drag.fade"),
        row("fade_handle", 1, "drag.fade"),
        row("fade_handle", 4, "drag.fade_curve"),
        row("empty_lane", 0, "drag.select_time"),
        row("empty_lane", 1, "drag.select_time"),
        row("empty_lane", 2, "drag.draw_midi"),
        row("empty_lane", 3, "drag.draw_midi"),
        row("ruler", 0, "drag.loop"),
        row("ruler", 1, "drag.loop_free"),
        row("envelope_point", 0, "drag.point"),
        row("envelope_point", 1, "drag.point_free"),
        row("envelope_point", 4, "drag.delete_point"),
    ];
    rows.extend(set.mouse.iter().filter(|b| !personal.iter().any(|m| protects(m, b))).cloned());
    rows
}
fn decode(ctx: &str, id: &str) -> Option<(&'static str, &'static str)> {
    Some(match (ctx, id) {
        ("ITEM", "1") => ("item", "drag.move_item"),
        ("ITEM", "2" | "5") => ("item", "drag.copy_item"),
        ("ITEM_CLK", "20") => ("item.click", "click.extend_razor"),
        ("ITEMEDGE", "1" | "3") => ("item_edge", "drag.trim"),
        ("ITEMLOWER", "62" | "63") => ("item_lower", "drag.razor"),
        ("ITEMLOWER", "64" | "65") => ("item_lower", "drag.razor_add"),
        ("MIDI_PIANOROLL", "7") => ("midi.empty", "midi.marquee"),
        ("MIDI_PIANOROLL_CLK", "4") => ("midi.empty", "midi.draw_note"),
        ("RULER", "0") => ("ruler", "drag.ignore"),
        ("RULER", "4") => ("ruler", "drag.loop_free"),
        ("TRACK", "9") => ("empty_lane", "drag.marquee"),
        ("TRACK", "13") => ("empty_lane", "drag.marquee_add"),
        ("TRACK", "25" | "27") => ("empty_lane", "drag.draw_midi"),
        ("TRACK", "22") => ("empty_lane", "drag.zoom"),
        ("TRACK_CLK", "3") => ("empty_lane.click", "click.clear"),
        ("TRACK_CLK", "1") => ("empty_lane.click", "click.cursor"),
        ("TRACK_CLK", "2") => ("empty_lane.click", "click.cursor_free"),
        ("ENVPT", "1") => ("envelope_point", "drag.point"),
        _ => return None,
    })
}

pub fn preview(text: &str, current: &[MouseBinding], personal: &[MouseBinding]) -> Preview {
    let mut result = Preview::default();
    let mut ctx = "";
    for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if line.starts_with('[') {
            ctx = line.strip_prefix("[MM_CTX_").and_then(|s| s.strip_suffix(']')).unwrap_or("");
            continue;
        }
        let Some((mods, value)) = line.strip_prefix("mm_").and_then(|s| s.split_once('=')) else {
            continue;
        };
        let mut words = value.split_whitespace();
        let id = words.next().unwrap_or("");
        let Some((bits, (place, does))) = mods
            .parse::<u8>()
            .ok()
            .filter(|n| *n < 8 && words.next() == Some("m"))
            .zip(decode(ctx, id))
        else {
            result.rows.push(format!("No match · {ctx} · {line}"));
            continue;
        };
        let b = row(place, bits, does);
        let same = |old: &&MouseBinding| old.place == b.place && old.held == b.held;
        let label = format!(
            "{}{}{}{}",
            if b.held.ctrl { "Ctrl+" } else { "" },
            if b.held.shift { "Shift+" } else { "" },
            if b.held.alt { "Alt+" } else { "" },
            place
        );
        if let Some(old) = personal.iter().find(|old| protects(old, &b)) {
            result.rows.push(format!("Conflict · {label} · keep yours ({})", old.does));
            continue;
        }
        let status = current
            .iter()
            .find(same)
            .filter(|old| old.does != does)
            .map_or_else(|| "Mapped".into(), |old| format!("Conflict ({})", old.does));
        result.rows.push(format!("{status} · {label} · {does}"));
        result.set.mouse.retain(|old| !same(&old));
        result.set.mouse.push(b);
    }
    result
}
#[test]
fn overrides_are_scoped_and_personal_gestures_win() {
    let p = preview(
        "[MM_CTX_ITEM]\nmm_4=2 m\n[MM_CTX_TRACK]\nmm_4=22 m\nmm_0=999 m",
        &[],
        &[row("item", 4, "drag.copy_item")],
    );
    assert_eq!(p.set.mouse, vec![row("empty_lane", 4, "drag.zoom")]);
    assert!(p.rows[0].starts_with("Conflict"));
    assert!(p.rows[2].starts_with("No match"));
}

#[test]
fn personal_item_drags_cover_the_bottom_half_too() {
    let text = "[MM_CTX_ITEMLOWER]\nmm_2=64 m";
    let mine = [row("item", 2, "drag.move_item")];
    assert!(preview(text, &[], &mine).set.mouse.is_empty());
    let set = preview(text, &[], &[]).set;
    assert!(!layout(&set, &mine).iter().any(|b| b.place == "item_lower"));
}
