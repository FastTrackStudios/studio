//! A bounce as it goes and after: how far, each song's files with their
//! length, loudness and true peak, and what wasn't made.

use dioxus::prelude::*;
use render::{BouncePhase, BounceReport, BouncedSong};

use window_parts::Head;

use crate::{ACCENT, Ask, CLIP, FAINT, INK, LateEnd, PANEL, RIM, WARNING, button, cell_style};

const HEADS: [&str; 5] = ["File", "Length", "LUFS-I", "True peak", "Clips"];

/// What a song says beside its title: why it has no files, or what it left out.
fn said(song: &BouncedSong) -> (String, bool) {
    let listed = |what: &str, names: &[String]| (!names.is_empty()).then(|| format!("{what}: {}", names.join(", ")));
    match &song.phase {
        BouncePhase::Waiting => (String::new(), false),
        BouncePhase::Running => ("Rendering".into(), false),
        BouncePhase::Cancelled => ("Cancelled".into(), false),
        BouncePhase::Failed { why } => (why.clone(), true),
        BouncePhase::Finished => {
            let left_out: Vec<String> = [
                listed("Silent", &song.silent),
                listed("Not in this song", &song.missing),
                listed("Several tracks of one name", &song.shared),
            ]
            .into_iter()
            .flatten()
            .collect();
            // Which it was, where there was one to choose.
            let mastered = song.mastering.then(|| "With mastering".to_owned());
            (mastered.into_iter().chain(left_out).collect::<Vec<_>>().join(" · "), false)
        }
    }
}

#[component]
pub(crate) fn BounceStatus(report: BounceReport, on: EventHandler<Ask>) -> Element {
    let running = report.running();
    let progress = (report.progress.clamp(0.0, 1.0) * 100.0) as f32;
    let status = report.status();
    rsx! {
        Head { title: "Render", onclose: move |()| on.call(Ask::Close) }
        div { style: "display:flex; flex-direction:column; gap:6px;",
            div { "data-render-progress": "{progress:.0}", style: "height:10px; border-radius:5px; background:{PANEL}; border:1px solid {RIM}; overflow:hidden;",
                div { style: "height:100%; width:{progress}%; background:{ACCENT};" }
            }
            div { "data-render-status": "{status}", style: "text-align:center;", "{status}" }
        }
        div { "data-bounce-table": "", style: "flex:1; min-height:80px; overflow:auto; border:1px solid {RIM}; border-radius:6px; background:{PANEL};",
            div { style: "display:flex; padding:4px 8px; color:{FAINT}; border-bottom:1px solid {RIM}; position:sticky; top:0; background:{PANEL};",
                for (n, head) in HEADS.iter().enumerate() {
                    span { key: "{head}", style: "{cell_style(n)}", "{head}" }
                }
            }
            for (n, song) in report.songs.iter().enumerate() {
                {
                    let (says, wrong) = said(song);
                    let ink = if wrong { CLIP } else { FAINT };
                    rsx! {
                        div { key: "{n}", "data-bounce-song": "{song.title}",
                            div { style: "display:flex; gap:10px; padding:6px 8px 2px;",
                                span { style: "font-weight:600; color:{INK};", "{song.title}" }
                                span { style: "color:{ink};", "{says}" }
                            }
                            for file in song.files.iter() {
                                {
                                    let name = file.path.rsplit(['/', '\\']).next().unwrap_or(&file.path).to_owned();
                                    let cells = [
                                        name,
                                        render_page::length(file.length_s()),
                                        render_page::lufs(file.loudness.integrated_lufs),
                                        render_page::signed(file.loudness.true_peak_dbtp),
                                        file.clips.to_string(),
                                    ];
                                    // Over full scale between samples, or cut there.
                                    let over = file.loudness.true_peak_dbtp > 0.0;
                                    rsx! {
                                        div {key:"{file.path}",
                                        for loss in &file.losses {
                                            div {style:"padding:3px 8px;color:{WARNING};",{cells[0].clone()} " · {loss}"}
                                        }
                                        div { role: "row", style: "display:flex; padding:3px 8px;",
                                            for (c, cell) in cells.into_iter().enumerate() {
                                                span {
                                                    key: "{c}",
                                                    style: if over && c >= 3 { "{cell_style(c)} color:{CLIP};" } else { "{cell_style(c)}" },
                                                    "{cell}"
                                                }
                                            }
                                        }
                                        if let Some(silent_s) = file.silent_end_s {
                                            div { style: "padding:3px 8px;", LateEnd { length_s: file.length_s(), silent_s } }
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
        div { style: "display:flex; gap:8px; align-items:center;",
            if !running {
                {button("Open folder…", "open-folder", false, move |_| on.call(Ask::OpenFolder))}
            }
            div { style: "flex:1;" }
            if running {
                {button("Cancel", "cancel", false, move |_| on.call(Ask::Cancel))}
            } else {
                {button("Back", "back", false, move |_| on.call(Ask::Back))}
                {button("Close", "close", true, move |_| on.call(Ask::Close))}
            }
        }
    }
}
