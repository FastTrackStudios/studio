//! Ignition starting: its lamp throws its beam, over the window already
//! laid out, while the set, its first song and the rig load; then it
//! fades away and leaves the page as it is (nothing under it moves).
//! The Console's look (amber on near-black); the logo is the app icon's
//! lamp and beam (`apps/ignition/bundle/ios/icon.svg`), its colours plain
//! values: Blitz draws no `var()` in an SVG paint.

use dioxus::prelude::*;

/// How long the fade out takes, ms (`STYLE`'s transition).
pub const FADE_MS: u64 = 600;

/// The least time it shows, ms: a quick start still shows the lamp light.
pub const AT_LEAST_MS: u64 = 1_400;

const STYLE: &str = "
.ig-start { position:absolute; inset:0; z-index:50; display:flex; flex-direction:column; align-items:center; justify-content:center; gap:22px; background:radial-gradient(ellipse at 50% 42%, #24170b 0%, #0d0d0f 46%, #08080a 100%); color:#ece6da; font:500 14px/1.4 system-ui, -apple-system, sans-serif; opacity:1; transition:opacity 600ms ease; }
.ig-start.done { opacity:0; pointer-events:none; }
.ig-start svg { width:220px; height:220px; overflow:visible; }
.ig-start .ig-halo { transform-origin:512px 250px; animation:ig-halo 2.4s ease-in-out infinite; }
.ig-start .ig-beam { transform-origin:512px 302px; animation:ig-beam 2.4s ease-in-out infinite; }
.ig-start .ig-lens { animation:ig-lens 2.4s ease-in-out infinite; }
.ig-start .ig-name { font:650 26px/1 system-ui, -apple-system, sans-serif; letter-spacing:0.32em; text-transform:uppercase; color:#ffb02e; padding-left:0.32em; }
.ig-start .ig-words { color:#9b958a; min-height:20px; text-align:center; max-width:80%; }
.ig-start .ig-bar { position:relative; width:220px; height:3px; border-radius:2px; background:#232326; overflow:hidden; }
.ig-start .ig-bar > span { position:absolute; top:0; bottom:0; width:38%; border-radius:2px; background:linear-gradient(90deg, rgba(255,138,43,0), #ff8a2b, #ffd3a8); animation:ig-run 1.3s ease-in-out infinite; }
@keyframes ig-halo { 0% { opacity:0.45; transform:scale(0.92); } 50% { opacity:1; transform:scale(1.08); } 100% { opacity:0.45; transform:scale(0.92); } }
@keyframes ig-beam { 0% { opacity:0.35; transform:rotate(-7deg); } 50% { opacity:1; transform:rotate(7deg); } 100% { opacity:0.35; transform:rotate(-7deg); } }
@keyframes ig-lens { 0% { opacity:0.6; } 50% { opacity:1; } 100% { opacity:0.6; } }
@keyframes ig-run { 0% { left:-40%; } 100% { left:102%; } }
";

/// Ignition starting, over the page: shown until `ready`, then faded out
/// (and gone, so it takes no presses). `words` say what is loading.
#[component]
pub fn IgnitionStarting(ready: bool, #[props(default)] words: String) -> Element {
    // Shown long enough to be seen, however quick the start.
    let mut seen = use_signal(|| false);
    let mut gone = use_signal(|| false);
    use_hook(move || {
        spawn(async move {
            futures_timer::Delay::new(std::time::Duration::from_millis(AT_LEAST_MS)).await;
            seen.set(true);
        });
    });
    let done = ready && seen();
    use_effect(use_reactive!(|done| {
        if done && !*gone.peek() {
            spawn(async move {
                futures_timer::Delay::new(std::time::Duration::from_millis(FADE_MS)).await;
                gone.set(true);
            });
        }
    }));
    if gone() {
        return rsx! {};
    }
    rsx! {
        style { {STYLE} }
        div { class: if done { "ig-start done" } else { "ig-start" }, "data-ignition-starting": if done { "done" } else { "on" },
            svg { view_box: "160 150 704 740", xmlns: "http://www.w3.org/2000/svg",
                defs {
                    linearGradient { id: "ig-body", gradient_units: "userSpaceOnUse", x1: "180", y1: "200", x2: "860", y2: "880",
                        stop { offset: "0", stop_color: "#FFD3A8" }
                        stop { offset: "0.42", stop_color: "#FF8A2B" }
                        stop { offset: "1", stop_color: "#BC4407" }
                    }
                    linearGradient { id: "ig-beam", x1: "0", y1: "0", x2: "0", y2: "1",
                        stop { offset: "0", stop_color: "#FFD3A8", stop_opacity: "0.85" }
                        stop { offset: "0.30", stop_color: "#FF8A2B", stop_opacity: "0.38" }
                        stop { offset: "0.78", stop_color: "#FF8A2B", stop_opacity: "0.04" }
                        stop { offset: "1", stop_color: "#FF8A2B", stop_opacity: "0" }
                    }
                }
                g { class: "ig-halo",
                    ellipse { cx: "512", cy: "250", rx: "150", ry: "95", fill: "#FF8A2B", opacity: "0.18" }
                    ellipse { cx: "512", cy: "250", rx: "110", ry: "70", fill: "#FF8A2B", opacity: "0.22" }
                }
                g { class: "ig-beam",
                    path { d: "M 418 302 L 606 302 L 828 862 L 196 862 Z", fill: "url(#ig-beam)" }
                    path { d: "M 418 302 L 196 862", stroke: "#FFB46A", stroke_opacity: "0.7", stroke_width: "12", stroke_linecap: "round", fill: "none" }
                    path { d: "M 606 302 L 828 862", stroke: "#FFB46A", stroke_opacity: "0.7", stroke_width: "12", stroke_linecap: "round", fill: "none" }
                }
                path { d: "M 426 198 H 598 A 26 26 0 0 1 624 224 V 276 A 26 26 0 0 1 598 302 H 426 A 26 26 0 0 1 400 276 V 224 A 26 26 0 0 1 426 198 Z", fill: "url(#ig-body)" }
                ellipse { class: "ig-lens", cx: "512", cy: "304", rx: "92", ry: "16", fill: "#FFE3C4" }
            }
            div { class: "ig-name", "Ignition" }
            div { class: "ig-bar", span {} }
            div { class: "ig-words", "data-ignition-starting-words": "", "{words}" }
        }
    }
}
