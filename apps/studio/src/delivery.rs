//! Deliver the native float mixes from the latest bounce or a saved bounce.
use dioxus::prelude::*;
use studio_engine::delivery::{Tags, deliver};

#[component]
pub fn Masters(bounce: Option<render::BounceReport>) -> Element {
    let mut open = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut fields = use_signal(|| ["", "", "", "", "", "1", "", "-1"].map(String::from));
    let mut status = use_signal(String::new);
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
    let mut start = move |_| {
        if busy() {
            return;
        }
        let [path, folder, title, artist, album, number, isrc, limit] = fields();
        let (Ok(track), Ok(ceiling)) = (number.parse(), limit.parse()) else {
            status.set("Check number and ceiling".into());
            return;
        };
        busy.set(true);
        status.set("Writing masters…".into());
        let job = std::thread::spawn(move || {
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
            while !job.is_finished() {
                futures_timer::Delay::new(std::time::Duration::from_millis(100)).await;
            }
            busy.set(false);
            status.set(match job.join() {
                Ok(Ok(files)) => files
                    .iter()
                    .map(|f| {
                        format!(
                            "{} bit · {:.2} s · {:.1} LUFS · {:.2} dBTP · {} clips",
                            f.bits, f.seconds, f.loudness.integrated_lufs, f.loudness.true_peak_dbtp, f.clips
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
                Ok(Err(e)) => e,
                Err(_) => "Export failed".into(),
            });
        });
    };
    rsx! {
        button { style:"position:absolute;top:8px;left:12px;background:#252831;color:white;padding:6px 12px;z-index:2",
            onclick:move |_| open.set(true), "Export masters…"
        }
        if open() {
            div { style:"position:absolute;inset:0;background:#0009;display:grid;place-items:center;z-index:3",
                onkeydown:move |e| {
                    e.stop_propagation();
                    if e.key().to_string()=="Escape" { open.set(false) }
                },
                div { style:"background:#1b1d21;color:#ddd;padding:20px;width:min(560px,90%);max-height:90%;overflow:auto;display:grid;gap:10px;font:14px sans-serif",
                    strong { "WAV masters · 24-bit native + 16-bit 44.1 kHz" }
                    if !files.is_empty() {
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
                    for (i,label) in ["Float WAV","Output folder","Title","Artist","Album","Track","ISRC","Ceiling dBTP"].into_iter().enumerate() {
                        label { style:"display:grid;grid-template-columns:115px 1fr;align-items:center", "{label}"
                            input { style:"background:#111316;color:white;padding:5px;border:1px solid #474950",
                                disabled:busy(), value:"{fields.read()[i]}",
                                oninput:move |e| fields.write()[i]=e.value(),
                                onkeydown:move |e| if e.key().to_string()=="Enter" { e.prevent_default(); start(()) }
                            }
                        }
                    }
                    div { style:"white-space:pre-wrap", "{status}" }
                    div { style:"display:flex;justify-content:end;gap:10px",
                        button { onclick:move |_| open.set(false), "Close" }
                        button { style:"background:#2064b8;color:white;padding:6px 14px",disabled:busy(),onclick:move |_|start(()),"Export both" }
                    }
                }
            }
        }
    }
}
