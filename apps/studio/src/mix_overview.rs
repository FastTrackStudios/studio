//! Inspect a folded mix without changing selection, solo or visibility.
use dioxus::prelude::*;
use mixer_view_model::{db_label, output, sends};
use project::ProjectState;
use window_parts::{Button, Choices, Dialog, Field, Tone, look};

#[derive(PartialEq)]
struct Line {
    strip: mixer::StripId,
    depth: u32,
    cells: [String; 5],
}

fn lines(song: &ProjectState, missing: &[u64], width: u16) -> Vec<Line> {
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
                            // After the fader is what a send is: only another place is said.
                            let tap = if send.tap == Default::default() {
                                String::new()
                            } else {
                                format!(" · {}", sends::tap_name(send.tap))
                            };
                            format!("{} dB{tap}", decibels(send.gain))
                        } else {
                            "MIDI".into()
                        };
                        let mute = if send.muted { " muted" } else { "" };
                        let absent = if output::unavailable(song, send.id, width) {
                            " · unavailable"
                        } else {
                            ""
                        };
                        routes.push(format!("→ {}{channels} {level}{mute}{absent}", send.name));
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
                            let absent = if output::available(out.outputs.start, out.outputs.count, width) {
                                ""
                            } else {
                                " · unavailable"
                            };
                            format!("Outputs {} · {} dB{mute}{absent}", sends::channels(out.outputs), decibels(out.gain))
                        })
                        .collect(),
                ),
            };
            if routes.is_empty() {
                routes.push("None".into());
            }
            let mut effects = Vec::new();
            if let Some(chain) = song.effects.chain(owner) {
                let kept = mixer_view_model::originals::on(song, owner);
                for layer in &chain.lanes {
                    for block in &layer.blocks {
                        // What ours replaced is counted after the rest.
                        if kept.iter().any(|original| std::ptr::eq(original.block, block)) {
                            continue;
                        }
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
                if !kept.is_empty() {
                    effects.push(format!("{} kept", mixer_view_model::originals::count_words(kept.len())));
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
            let lanes = counted(lanes);
            let mute = if strip.muted { " · muted" } else { "" };
            let pan = if strip.pan == 0.0 {
                String::new()
            } else {
                format!(" · {:.0}% {}", strip.pan.abs() * 100., if strip.pan < 0. { "L" } else { "R" })
            };
            let level = format!("{} dB{pan}{mute}", decibels(strip.volume));
            Line {
                strip: strip.id,
                depth: strip.depth,
                cells: [name, level, routes.join("\n"), effects.join(" › "), lanes.join(", ")],
            }
        })
        .collect()
}

/// Each name once, in its order, with how many there are of it: a drum track
/// of two hundred clips has two hundred volume envelopes of one name.
fn counted(names: Vec<String>) -> Vec<String> {
    let mut kinds: Vec<(String, usize)> = Vec::new();
    for name in names {
        match kinds.iter_mut().find(|(known, _)| *known == name) {
            Some((_, count)) => *count += 1,
            None => kinds.push((name, 1)),
        }
    }
    kinds
        .into_iter()
        .map(|(name, count)| if count == 1 { name } else { format!("{name} ×{count}") })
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
    let mut editing = use_signal(|| None::<mixer::StripId>);
    let width = screen
        .platform
        .hub
        .as_ref()
        .map_or(2, |hub| hub.borrow().engine().output_channels());
    let rows = use_memo(use_reactive((&width,), move |(width,)| {
        lines(&screen.project.read(), &screen.unavailable_slots.read(), width)
    }));
    let query = filter().to_lowercase();
    let grid = "display:grid; grid-template-columns:1.5fr 1fr 2fr 2.4fr 1.4fr; gap:12px; padding:7px 8px; border-bottom:1px solid #2a2c31;";
    let shown = rows
        .read()
        .iter()
        .filter(|row| row.cells.iter().any(|cell| cell.to_lowercase().contains(&query)))
        .count();
    rsx! {
        crate::dialogs::Escape { close: move |_| open.set(false) }
        Dialog { title: "Mix overview", width: 1250, over: 9999, onclose: move |()| open.set(false),
            beside: rsx! {
                span { class: "fts-w-note", "{width} outputs" }
                Field { style: "width:360px;", first: true, placeholder: "Find a track, route, insert or automation", value: filter(), oninput: move |text| filter.set(text) }
            },
            if let Some(strip) = editing() {
                HardwarePicker { strip, width, editing }
            }
            div { class: "fts-w-note", style: "{grid} flex:none; font-size:12px;",
                for label in ["Track", "Fader", "Output and sends", "Inserts", "Automation"] { span { "{label}" } }
            }
            div { style: "flex:none; height:66vh; margin-top:-12px; overflow:auto;",
                if shown == 0 { div { class: "fts-w-note", style: "padding:10px 8px;", "Nothing called that" } }
                for row in rows.read().iter().filter(|row| row.cells.iter().any(|cell| cell.to_lowercase().contains(&query))) {
                    div { style: "{grid} align-items:start; white-space:pre-line; overflow-wrap:anywhere; line-height:19px;",
                        for (i, cell) in row.cells.iter().enumerate() {
                            if i == 2 {
                                {
                                    let strip = row.strip;
                                    let colour = if cell.contains("unavailable") { look::WARN } else { look::TEXT };
                                    rsx! {
                                        button {
                                            style: "background:transparent; border:none; padding:0; font:inherit; line-height:19px; text-align:left; white-space:pre-line; color:{colour};",
                                            title: "Hardware outputs and sends",
                                            onclick: move |_| editing.set(Some(strip)),
                                            "{cell}"
                                            span { class: "fts-w-note", "  ▾" }
                                        }
                                    }
                                }
                            } else {
                                span {
                                    style: if i == 0 { format!("padding-left:{}px;", row.depth * 10) } else if i == 3 && cell.contains("(missing)") { format!("color:{};", look::WARN) } else { String::new() },
                                    "{cell}"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A level as it's written: a real minus, and silence as `−∞`.
fn decibels(gain: f64) -> String {
    db_label(gain).replace("-inf", "−∞").replace('-', "−")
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
    let rows = lines(&song, &[], 2);
    assert!(rows[0].cells[2].contains("1/2"));
    assert!(lines(&song, &[], 1)[0].cells[2].contains("unavailable"));
    assert_eq!(rows[2].cells[2], "Bus");
    assert_eq!(rows[2].depth, 1);
    assert!(rows[1].cells[0].contains("▾ Bus"));
}

#[component]
fn HardwarePicker(strip: mixer::StripId, width: u16, mut editing: Signal<Option<mixer::StripId>>) -> Element {
    let screen: crate::screen::Screen = use_context();
    let mut mono = use_signal(|| false);
    let mut send = use_signal(|| false);
    let count = if mono() { 1 } else { 2 };
    let project = screen.project;
    let song = project.read();
    let name = match strip {
        mixer::StripId::Track(id) => {
            let Some(t) = song.tracks.get(id) else { return rsx! {} };
            t.name.clone()
        }
        _ => "Master".to_string(),
    };
    let master = strip == mixer::StripId::MASTER;
    let pick = use_callback(move |start: u32| {
        let actions = output::hardware(&project.peek(), strip, start, if mono() { 1 } else { 2 }, !send());
        screen.run_actions(
            actions
                .into_iter()
                .map(|a| crate::studio::named(a).expect("mixer and routing actions"))
                .collect(),
        );
        editing.set(None);
    });
    rsx! {
        div { style: "flex:none; display:flex; gap:8px; align-items:center;",
            span { style: "font-weight:600;", "{name}" }
            if !master {
                Choices { mark: "output-does", names: vec!["Move output".to_owned(), "Add send".to_owned()], lit: vec![usize::from(send())], onpick: move |n| send.set(n == 1) }
            }
            Choices { mark: "output-width", names: vec!["Stereo".to_owned(), "Mono".to_owned()], lit: vec![usize::from(mono())], onpick: move |n| mono.set(n == 1) }
            div { style: "flex:1 1 0;" }
            Button { bar: true, onpress: move |()| editing.set(None), "Cancel" }
        }
        div { style: "flex:none; display:flex; flex-wrap:wrap; gap:4px; max-height:90px; overflow:auto;",
            for start in 0..=output::OUTPUTS - count {
                {
                    let active = master && song.mixer.master_outputs.iter().any(|o| o.outputs.start == start && o.outputs.count == count);
                    let there = output::available(start, count, width);
                    let label = if mono() { format!("{}", start + 1) } else { format!("{}/{}", start + 1, start + 2) };
                    let status = if there { "" } else { " · unavailable" };
                    rsx! {
                        Button { bar: true, tone: if active { Tone::Main } else { Tone::Plain }, title: "{label}{status}",
                            style: if there { "" } else { "color:#f59e0b;" },
                            onpress: move |()| pick.call(start),
                            "{label}"
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn a_name_that_repeats_is_listed_once_with_its_count() {
    let names = ["Volume", "Item Volume", "Item Volume", "Pan", "Item Volume"].map(str::to_owned);
    assert_eq!(counted(names.to_vec()), ["Volume", "Item Volume ×3", "Pan"]);
}
