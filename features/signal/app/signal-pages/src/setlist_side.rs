//! The rig screen's sidebar in its Setlist tab: old Signal's setlist
//! sidebar (the set's name and where it is, then its songs), as far as this
//! app has the set: each song's number, title, key and tempo, the song
//! Session plays marked NOW, and what rig its session holds.

use dioxus::prelude::*;
use launcher_model::{RowKind, RunningOrder, SongRig};
use signal_live_view::tokens::{CLEAR, FONT, INK, INK_2, INK_3, LIVE, LIVE_BG, ON_LIVE, ROW_ON, RULE, SHEET, pick};

/// The set `order`, its song Session plays (`playing`: its entry, and
/// whether it plays) marked.
#[component]
pub fn SetlistSide(order: Option<RunningOrder>, playing: Option<(setlist::EntryId, bool)>, #[props(default)] on_pick: Option<EventHandler<setlist::EntryId>>) -> Element {
    let Some(order) = order else {
        return rsx! {
            section { "data-signal-setlist": "none", style: "flex: 1; padding: 18px 16px; background: {SHEET}; color: {INK_3}; font: 14px {FONT};", "No set is open." }
        };
    };
    let songs = order.songs();
    let at = playing.and_then(|(entry, _)| songs.iter().position(|row| row.entry == entry));
    let count = songs.len();
    let place = at.map_or_else(|| format!("{count} songs"), |at| format!("{} / {count}", at + 1));
    rsx! {
        section { "data-signal-setlist": "set", style: "flex: 1; min-height: 0; display: flex; flex-direction: column; background: {SHEET}; color: {INK}; font-family: {FONT};",
            div { style: "flex-shrink: 0; padding: 14px 16px 12px; border-bottom: 1px solid {RULE};",
                div { style: "display: flex; align-items: baseline; gap: 10px;",
                    span { style: "flex: 1; min-width: 0; font-size: 22px; font-weight: 750; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;", "{order.name}" }
                    span { style: "flex-shrink: 0; font-size: 13px; font-weight: 650; color: {INK_3}; font-variant-numeric: tabular-nums;", "{place}" }
                }
                if !order.detail.is_empty() {
                    span { style: "display: block; margin-top: 3px; font-size: 13px; color: {INK_3}; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;", "{order.detail}" }
                }
            }
            div { style: "flex: 1; min-height: 0; overflow-y: scroll;",
                for (n, row) in songs.iter().enumerate() {
                    {
                        let (artist, key, tempo) = match &row.what {
                            RowKind::Song { artist, key, tempo, .. } => (artist.clone(), key.clone(), *tempo),
                            RowKind::Section | RowKind::Item { .. } => (None, None, None),
                        };
                        let meta: Vec<String> = [artist, key, tempo.map(|bpm| format!("{bpm:.0} BPM"))].into_iter().flatten().collect();
                        let on = at == Some(n);
                        let sounding = on && playing.is_some_and(|(_, plays)| plays);
                        let rig = order.rigs.iter().find(|(entry, _)| *entry == row.entry).map(|(_, rig)| rig.clone());
                        let (ground, badge, badge_ink) = (pick(on, ROW_ON, CLEAR), pick(on, LIVE, ROW_ON), pick(on, ON_LIVE, INK_2));
                        let weight = pick(on, 750, 600);
                        let meta = meta.join(" · ");
                        let tag = pick(sounding, "NOW", "ON");
                        let rig_ink = pick(matches!(rig, Some(SongRig::Rig { .. })), INK_2, INK_3);
                        rsx! {
                            div { key: "{row.entry.0}", "data-signal-setlist-song": "{row.title}",
                                onclick: {
                                    let entry = row.entry;
                                    move |_| if let Some(pick) = on_pick { pick.call(entry) }
                                },
                                style: "position: relative; display: flex; align-items: flex-start; gap: 12px; padding: 12px 14px 12px 16px; border-bottom: 1px solid {RULE}; background: {ground};",
                                if on {
                                    span { style: "position: absolute; left: 0; top: 6px; bottom: 6px; width: 3px; border-radius: 0 2px 2px 0; background: {LIVE};" }
                                }
                                span { style: "flex-shrink: 0; width: 28px; height: 28px; display: flex; align-items: center; justify-content: center; border-radius: 7px; background: {badge}; color: {badge_ink}; font-size: 14px; font-weight: 800;", "{n + 1}" }
                                div { style: "flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 4px;",
                                    div { style: "display: flex; align-items: center; gap: 8px;",
                                        span { style: "min-width: 0; font-size: 16px; font-weight: {weight}; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;", "{row.title}" }
                                        if on {
                                            span { style: "flex-shrink: 0; padding: 1px 7px; border-radius: 5px; background: {LIVE_BG}; color: {LIVE}; font-size: 11px; font-weight: 800; letter-spacing: 0.08em;", "{tag}" }
                                        }
                                    }
                                    if !meta.is_empty() {
                                        span { style: "font-size: 13px; color: {INK_3};", "{meta}" }
                                    }
                                    if let Some(rig) = rig {
                                        span { "data-signal-setlist-rig": rig.kind(), style: "font-size: 12px; color: {rig_ink}; white-space: nowrap; overflow: hidden; text-overflow: ellipsis;", "{rig.words()}" }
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
