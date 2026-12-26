//! Inspect a folded mix without changing selection, solo or visibility.
use dioxus::prelude::*;
use mixer_view_model::{db_label, sends};
use project::ProjectState;

#[derive(PartialEq)]
struct Line {
    depth: u32,
    cells: [String; 5],
}

fn lines(song: &ProjectState, missing: &[u64]) -> Vec<Line> {
    use automation::ModeOwner;
    use effect_chains::Owner;
    let master = mixer_view_model::master(song);
    std::iter::once(master)
        .chain(mixer_view_model::strips(song, None))
        .map(|strip| {
            let (name, owner, mode, mut routes) = match strip.id {
                mixer::StripId::Track(id) => {
                    let mut routes = Vec::new();
                    if strip.parent_send {
                        routes.push(strip.output.clone());
                    }
                    for send in sends::out_of(song, id) {
                        let channels = send.onto.map(|c| format!(" {}", sends::channels(c))).unwrap_or_default();
                        let level = if send.audio {
                            format!("{} dB {}", db_label(send.gain), sends::tap_name(send.tap))
                        } else {
                            "MIDI".into()
                        };
                        let mute = if send.muted { " muted" } else { "" };
                        routes.push(format!("→ {}{channels} {level}{mute}", send.name));
                    }
                    let folder = if strip.is_folder { "▾ " } else { "" };
                    (
                        format!("{}  {folder}{}", strip.index + 1, strip.name),
                        Owner::Track(id),
                        ModeOwner::Track(id),
                        routes,
                    )
                }
                _ => (
                    "Master".into(),
                    Owner::Master,
                    ModeOwner::Master,
                    song.mixer
                        .master_outputs
                        .iter()
                        .map(|out| {
                            let mute = if out.muted { " muted" } else { "" };
                            format!("Outputs {} · {} dB{mute}", sends::channels(out.outputs), db_label(out.gain))
                        })
                        .collect(),
                ),
            };
            if routes.is_empty() {
                routes.push("None".into());
            }
            let mut effects = Vec::new();
            if let Some(chain) = song.effects.chain(owner) {
                for layer in &chain.lanes {
                    for block in &layer.blocks {
                        let state = if block.unloaded {
                            "offline"
                        } else if chain.is_block_off(layer, block) {
                            "bypassed"
                        } else if block.id.parse().is_ok_and(|id| missing.contains(&id)) {
                            "missing"
                        } else {
                            ""
                        };
                        let name = mixer_view_model::inserts::block_name(block);
                        effects.push(if state.is_empty() { name } else { format!("{name} ({state})") });
                    }
                }
            }
            let lanes = song
                .automation
                .envelopes()
                .iter()
                .filter(|e| song.mode_owner(&e.target) == Some(mode))
                .map(|e| {
                    let name = timeline_view_model::envelope_name(song, &e.target);
                    if song.plays(e) { name } else { format!("{name} (inactive)") }
                })
                .collect::<Vec<_>>();
            let mute = if strip.muted { " · muted" } else { "" };
            let pan = if strip.pan == 0.0 {
                String::new()
            } else {
                format!(" · {:.0}% {}", strip.pan.abs() * 100., if strip.pan < 0. { "L" } else { "R" })
            };
            let level = format!("{} dB{pan}{mute}", db_label(strip.volume));
            Line {
                depth: strip.depth,
                cells: [name, level, routes.join("\n"), effects.join(" › "), lanes.join(", ")],
            }
        })
        .collect()
}

#[component]
pub fn Overview(mut open: Signal<bool>) -> Element {
    let screen: crate::screen::Screen = use_context();
    let mut filter = use_signal(String::new);
    let keys = try_use_context::<components::WindowKeys>();
    use_drop(move || {
        if let Some(keys) = keys {
            keys.0.call(())
        }
    });
    let rows = use_memo(move || lines(&screen.project.read(), &screen.unavailable_slots.read()));
    let query = filter().to_lowercase();
    let grid = "display:grid;grid-template-columns:1.5fr 1fr 2fr 2.4fr 1.4fr;gap:10px;padding:8px;border-bottom:1px solid #363a43;";
    rsx! {
        div{style:"position:fixed;inset:0;z-index:9999;background:#0009;display:grid;place-items:center;color:#eee;font-size:13px;",
            onkeydown:move|e|{e.stop_propagation();if e.key()==Key::Named(NamedKey::Escape){open.set(false);}},
            div{style:"background:#181a20;padding:16px;border-radius:8px;width:min(1250px,90vw);",
                div{style:"display:flex;align-items:center;gap:16px;padding-bottom:10px;",
                    strong{"Mix overview"}
                    input{style:"flex:1;padding:8px;background:#252933;color:white;",placeholder:"Filter tracks, routes, inserts or automation",onmounted:move|e:MountedEvent|async move{let _=e.set_focus(true).await;},oninput:move|e|filter.set(e.value())}
                    button{style:"padding:8px 14px;background:#313640;color:white;",onclick:move |_|open.set(false),"Close"}
                }
                div{style:"{grid}color:#96bdf5;",for label in ["Track","Fader","Output and sends","Inserts","Automation"]{strong{"{label}"}}}
                div{style:"height:65vh;overflow:auto;",
                    for row in rows.read().iter().filter(|row|row.cells.iter().any(|s|s.to_lowercase().contains(&query))){
                        div{style:"{grid}white-space:pre-line;overflow-wrap:anywhere;",
                            for (i,cell) in row.cells.iter().enumerate(){
                                span{style:if i==0{"padding-left:{row.depth*10}px;"}else if i==3 && cell.contains("(missing)"){"color:#ffbc71;"}else{""},"{cell}"}
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn overview_shows_the_parent_even_when_folded() {
    use track::{Track, TrackId};
    let song = ProjectState::from_parts(
        [
            Track::new(TrackId(1), "Bus"),
            Track {
                parent: Some(TrackId(1)),
                ..Track::new(TrackId(2), "Child")
            },
        ],
        [],
    );
    let rows = lines(&song, &[]);
    assert!(rows[0].cells[2].contains("1/2"));
    assert_eq!(rows[2].cells[2], "Bus");
    assert_eq!(rows[2].depth, 1);
    assert!(rows[1].cells[0].contains("▾ Bus"));
}
