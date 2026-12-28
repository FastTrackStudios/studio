//! Deliver the native float mixes from the latest bounce or a saved bounce.
use std::path::{Path, PathBuf};

use dioxus::prelude::*;
use studio_engine::delivery::{Tags, deliver};

/// Start at the chosen folder, or its nearest existing parent for a new destination.
pub(crate) fn browse_from(path: &Path, home: Option<PathBuf>) -> PathBuf {
    path.ancestors()
        .find(|dir| dir.is_dir())
        .map(Path::to_owned)
        .or(home)
        .unwrap_or_else(|| PathBuf::from("/"))
}

#[component]
pub fn Masters(
    bounce: Option<render::BounceReport>,
    #[props(default)] album_page: bool,
    planned_limit: Option<f64>,
    #[props(default)] album_ready: bool,
) -> Element {
    let screen: crate::screen::Screen = use_context();
    let mut sequence = use_signal(|| album_page);
    let for_open = screen.clone();
    let mut album_limit = use_signal(|| None::<f64>);
    let mut custom = use_signal(|| false);
    let mut open = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut fields = use_signal(|| ["", "", "", "", "", "1", "", "-1"].map(String::from));
    let mut status = use_signal(String::new);
    let mut picking = screen.picking;
    let destination = use_callback(move |folder: PathBuf| {
        fields.write()[1] = folder.display().to_string();
    });
    let browse = move |_| {
        let at = browse_from(Path::new(&fields.peek()[1]), std::env::home_dir());
        picking.set(Some(crate::folder_pick::Pick {
            what: crate::folder_pick::For::Masters(destination),
            at,
        }));
    };
    let mut choose = move |path: String, title: String, track: usize| {
        let mut f = fields.write();
        if let Some(parent) = std::path::Path::new(&path).parent() {
            f[1] = parent.join("Masters").display().to_string();
        }
        f[0] = path;
        f[2] = title;
        f[5] = track.to_string();
        f[6].clear();
    };
    let files = bounce
        .into_iter()
        .flat_map(|b| b.songs)
        .enumerate()
        .filter_map(|(i, s)| Some((s.files.into_iter().find(|f| f.holds == render::Holds::Mix)?.path, s.title, i + 1)))
        .collect::<Vec<_>>();
    let start = use_callback(move |(): ()| {
        if busy() {
            return;
        }
        let [path, folder, title, artist, album, number, isrc, limit] = fields();
        if folder.trim().is_empty() {
            status.set("Choose an output folder".into());
            return;
        }
        let (Ok(track), Ok(ceiling)) = (if sequence() { Ok(0) } else { number.parse() }, limit.parse()) else {
            status.set("Check number and ceiling".into());
            return;
        };
        let ceiling = if sequence() && !custom() {
            album_limit().unwrap_or(ceiling)
        } else {
            ceiling
        };
        let prepared = if sequence() {
            if album_page && !album_ready {
                status.set("Prepare this album first".into());
                return;
            }
            let Some(ready) = screen.platform.hub.as_ref().and_then(|h| h.borrow().engine().prepared_album()) else {
                status.set("Prepare the album first".into());
                return;
            };
            Some(ready)
        } else {
            None
        };
        busy.set(true);
        status.set("Writing masters…".into());
        let (sent, progress) = std::sync::mpsc::channel();
        let job = std::thread::spawn(move || {
            if let Some(source) = prepared {
                return studio_engine::delivery::export_album_progress(&source, folder.as_ref(), &album, &artist, ceiling, |n, total| {
                    let _ = sent.send((n, total));
                });
            }
            deliver(
                path.as_ref(),
                folder.as_ref(),
                &Tags {
                    track,
                    title,
                    artist,
                    album,
                    isrc,
                },
                ceiling,
            )
        });
        spawn(async move {
            let since = std::time::Instant::now();
            let mut count = String::new();
            while !job.is_finished() {
                if let Some((n, total)) = progress.try_iter().last() {
                    count = format!(" {n}/{total}");
                }
                status.set(format!("Writing masters{count} · {} s", since.elapsed().as_secs()));
                futures_timer::Delay::new(std::time::Duration::from_millis(100)).await;
            }
            busy.set(false);
            status.set(match job.join() {
                Ok(Ok(files)) => files
                    .iter()
                    .map(|f| {
                        format!(
                            "{} · {} bit · {:.2} s · {:.1} LUFS · {:.2} dBTP · {} clips",
                            f.tags.title, f.bits, f.seconds, f.loudness.integrated_lufs, f.loudness.true_peak_dbtp, f.clips
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
                Ok(Err(e)) => e,
                Err(_) => "Export failed".into(),
            });
        });
    });
    rsx! {
        button { style:"background:#252831;color:white;padding:6px 12px",
            onclick:move |_| {
                if !busy(){
                    sequence.set(album_page);
                    let actual=if album_page && !album_ready {None}else{for_open.platform.hub.as_ref().and_then(|h|h.borrow().engine().prepared_album()).and_then(|album|album.ceiling())};
                    album_limit.set(actual.or(planned_limit));
                }
                open.set(true);
            }, "Export masters…"
        }
        if open() {
            div { style:"position:absolute;inset:0;background:#0009;display:grid;place-items:center;z-index:3",
                onkeydown:move |e| {
                    e.stop_propagation();
                    if e.key().to_string()=="Escape" { open.set(false) }
                },
        crate::dialogs::Escape {close:move |_|open.set(false)}
                div { style:"background:#1b1d21;color:#ddd;padding:20px;width:min(860px,92%);max-height:90%;overflow:auto;display:grid;gap:10px;font:14px sans-serif",
                    strong { "WAV masters · 24-bit native + 16-bit 44.1 kHz" }
                    div { style:"display:flex;gap:8px",
                        for (mode,name) in [(false,"Float bounce"),(true,"Prepared album + cue + tracks")] {
                            button { disabled:busy(),style:if mode==sequence(){"background:#2064b8;color:white;padding:6px"}else{"background:#30333b;color:#ddd;padding:6px"},
                                onclick:move |_|{sequence.set(mode);status.set(String::new());},"{name}"
                            }
                        }
                    }
                    if !sequence() && !files.is_empty() {
                        select { disabled:busy(), onchange:move |e| {
                            if let Ok(i)=e.value().parse::<usize>() && let Some((p,t,n))=files.get(i) {
                                choose(p.clone(),t.clone(),*n)
                            }
                        },
                            option { value:"", "Latest bounce…" }
                            for (i,(_,title,_)) in files.iter().enumerate() {
                                option { value:"{i}", "{title}" }
                            }
                        }
                    }
                    if sequence() && let Some(limit)=album_limit(){
                        div { "Album ceiling {limit:.1} dBTP" }
                    }
                    for (i,label) in ["Float WAV","Output folder","Title","Artist","Album","Track","ISRC","Ceiling dBTP"].into_iter().enumerate().filter(|(i,_)|!sequence()||matches!(*i,1|3|4|7)) {
                        label { key:"{i}", style:"display:grid;grid-template-columns:140px minmax(0,1fr);align-items:center", "{label}"
                            input { style:"width:100%;min-width:0;box-sizing:border-box;background:#111316;color:white;padding:5px;border:1px solid #474950",
                                disabled:busy(), value:if i==7&&sequence()&&!custom()&&let Some(limit)=album_limit(){format!("{limit:.1}")}else{fields.read()[i].clone()},
                                oninput:move |e| {if i==7{custom.set(true);} fields.write()[i]=e.value();},
                                onkeydown:move |e| if e.key().to_string()=="Enter" { e.prevent_default(); start.call(()) }
                            }
                            if i == 1 {
                                button { style:"grid-column:2;justify-self:start;padding:5px;color:white;background:#30333b", disabled:busy(), onclick:browse,"Browse…" }
                            }
                        }
                    }
                    div { style:"white-space:pre-wrap;max-height:25vh;overflow:auto", "{status}" }
                    div { style:"display:flex;justify-content:end;gap:10px",
                        button { onclick:move |_| open.set(false), "Close" }
                        button { style:"background:#2064b8;color:white;padding:6px 14px",disabled:busy(),onclick:move |_|start.call(()),"Export both" }
                    }
                }
            }
        }
    }
}
