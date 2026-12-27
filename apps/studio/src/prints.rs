//! Review exactly the path being opened, including inserts hidden by the current print.
use crate::screen::Screen;
use dioxus::prelude::*;
use mixer::view::PrintOperation as Op;
use project::prints;
use track::TrackId;

struct Review {
    back: bool,
    names: Vec<String>,
    missing: Vec<String>,
    edits: Vec<actions::Action>,
    replacement: crate::replace::Plan,
}
fn review(screen: &Screen, track: TrackId) -> Result<Review, String> {
    let song = screen.project.read();
    let path = prints::returns(&song, track);
    let back = song
        .items
        .all()
        .iter()
        .any(|i| prints::printed(i) && prints::owners(i).contains(&track.0));
    let switches = prints::switch(&song, track, !back);
    let names = path
        .iter()
        .map(|i| {
            let name = song.tracks.get(i.track).map_or("", |t| t.name.as_str());
            let status = if prints::stale(i) {
                "Out of date"
            } else if i.muted {
                "Live"
            } else {
                "Print"
            };
            format!("{} · {name} · {status}", i.track.0)
        })
        .collect();
    let mut live = song.clone();
    live.items.apply_each(&switches).map_err(|e| e.to_string())?;
    let edits = switches.into_iter().map(actions::Action::Item).collect();
    let mut missing = Vec::new();
    let mut slots = Vec::new();
    if !back {
        let engine = screen.platform.hub.as_ref().map(|h| h.borrow().engine().clone());
        let known = engine.as_ref().map(|e| e.installed_plugins()).unwrap_or_default();
        let failed = engine.as_ref().and_then(|e| e.not_running()).unwrap_or_default();
        for t in prints::path(&song, track) {
            let Some(chain) = song.effects.chain(effect_chains::Owner::Track(t)) else {
                continue;
            };
            for lane in &chain.lanes {
                for b in &lane.blocks {
                    if chain.is_block_off(lane, b) || b.unloaded {
                        continue;
                    }
                    let Ok(slot) = b.id.parse::<u64>() else { continue };
                    let key = b.kind.processor();
                    let why = failed.iter().find(|(id, _)| *id == slot).map(|(_, why)| why.as_str()).or_else(|| {
                        (matches!(b.kind, signal::BlockKind::Plugin(_)) && !known.iter().any(|p| p.id == key)).then_some("not installed")
                    });
                    let label = format!(
                        "{} · {}",
                        song.tracks.get(t).map_or("", |t| &t.name),
                        mixer_view_model::inserts::block_name(b)
                    );
                    if let Some(why) = why {
                        missing.push(format!("{label} · {why}"));
                        slots.push((slot, why.to_string()));
                    } else if matches!(b.kind, signal::BlockKind::Plugin(_)) {
                        missing.push(format!("{label} · installed, licence unverified"));
                    }
                }
            }
        }
    }
    let replacement = crate::replace::preview(&live, &slots, &Default::default())?;
    Ok(Review {
        back,
        names,
        missing,
        edits,
        replacement,
    })
}

pub fn execute(screen: &Screen, track: TrackId, operation: Op) -> Result<Option<serde_json::Value>, String> {
    let mut plan = review(screen, track)?;
    let response = serde_json::json!({"path":plan.names,"live":plan.back,"plugins":plan.missing,"replacement":plan.replacement.report(),"applied":operation!=Op::Preview});
    if operation != Op::Preview {
        if plan.edits.is_empty() || plan.back != (operation == Op::Restore) {
            return Err("No matching print switch".into());
        }
        if operation == Op::Replace {
            if plan.replacement.actions.is_empty() {
                return Err("No matching replacement".into());
            }
            plan.edits.extend(plan.replacement.actions);
        }
        let by = screen.platform.studio.borrow().who().author;
        let now = screen.now();
        screen
            .platform
            .studio
            .borrow_mut()
            .execute_all(by, plan.edits, now)
            .map_err(|e| e.to_string())?;
        screen.redraw();
        screen.print_path.clone().set(None);
    }
    Ok(Some(response))
}

fn replacement_summary(line: &str) -> String {
    let name = line.split(" · Differs").next().unwrap_or(line);
    if name.contains('→') {
        name.into()
    } else {
        format!("{name} · No replacement")
    }
}

#[test]
fn print_path_names_unmatched_inserts() {
    assert_eq!(
        replacement_summary("Kick · Drive · Differs, listen · no equivalent"),
        "Kick · Drive · No replacement"
    );
    assert_eq!(replacement_summary("Kick · Filter → EQ · Differs, listen"), "Kick · Filter → EQ");
}

#[component]
pub fn Window() -> Element {
    let screen: Screen = use_context();
    let mut open = screen.print_path;
    let stale = screen
        .project
        .read()
        .items
        .all()
        .iter()
        .filter(|i| prints::printed(i) && !i.muted && prints::stale(i))
        .map(|i| i.track)
        .collect::<Vec<_>>();
    let Some(id) = open() else {
        return rsx! {if let Some(&track)=stale.first(){
            button{"data-stale-print":"yes",style:"position:absolute;bottom:32px;right:18px;z-index:31;background:#794517;color:white;border:0;border-radius:4px;padding:6px 10px;",onclick:move |_|open.set(Some(track)),"Out of date · {stale.len()} prints"}
        }};
    };
    let plan = match review(&screen, id) {
        Ok(p) => p,
        Err(why) => return rsx! {button{onclick:move |_|open.set(None),"{why} ×"}},
    };
    let title = screen.project.read().tracks.get(id).map(|t| t.name.clone()).unwrap_or_default();
    let btn = "padding:7px 10px;color:white;background:#37373e;border:0;border-radius:4px;";
    let apply = move |operation| screen.run_action(mixer::MixerViewAction::PrintPath { track: id, operation }.into());
    let alternative = apply.clone();
    let back = plan.back;
    rsx! {
        div{"data-print-path":"{id.0}",style:"position:absolute;z-index:700;right:24px;bottom:65px;width:500px;max-height:70%;overflow:auto;padding:16px;background:#202024;color:#eee;border:1px solid #47474e;border-radius:6px;box-shadow:0 7px 25px #0008;font:13px sans-serif;display:flex;flex-direction:column;gap:10px;",
            tabindex:0,autofocus:true,onkeydown:move|e|if e.key().to_string()=="Escape"{e.stop_propagation();open.set(None)},
            strong{"{title} · Printed returns"}
            if plan.names.is_empty(){"No prints on this path"}
            for name in plan.names{div{style:"border-top:1px solid #39393f;padding-top:6px;","{name}"}}
            div{style:"min-height:0;max-height:300px;overflow:scroll;line-height:21px;",
            for why in plan.missing{div{style:"color:#ffbc72;","{why}"}}
            if !plan.replacement.actions.is_empty(){
                strong{"Available replacements · compare by ear"}
                for text in plan.replacement.lines{
                    div{title:text.clone(),style:"color:#b8bbc3;overflow-wrap:anywhere;",{replacement_summary(&text)}}
                }
            }
            }
            div{style:"display:flex;gap:8px;justify-content:flex-end;",
                button{style:btn,onclick:move |_|open.set(None),"Cancel"}
                if !plan.replacement.actions.is_empty(){
                    button{style:btn,onclick:move |_|alternative(Op::Replace),"Live with replacements"}
                }
                button{"data-print-switch":"yes",style:"{btn}background:#176cbc;",disabled:plan.edits.is_empty(),onclick:move |_|apply(if back{Op::Restore}else{Op::Live}),if back{"Back to print"}else{"Mix live from here"}}
            }
        }
    }
}

#[test]
#[ignore = "Requires an isolated album copy"]
fn print_path_album() {
    use project::Project;
    let engine = crate::tests::common::engine();
    engine
        .open_song_file(std::path::Path::new(&std::env::var_os("PRINT_SONG").unwrap()))
        .unwrap();
    let mut room = crate::tests::common::Room::new(engine.clone(), 0);
    let studio = room.join(1, "Mix");
    room.pump();
    let (mut window, screen) = crate::tests::window_point::draw_with_hub(studio.clone(), "Mix", Some(room.hub.clone()));
    let track = TrackId(9);
    let ask = |operation| mixer::MixerViewAction::PrintPath { track, operation }.into();
    let info = window.in_runtime(|| screen.run_request(ask(Op::Preview))).unwrap().unwrap();
    println!("{info}");
    assert!(!info["plugins"].as_array().unwrap().is_empty());
    let muted = || {
        prints::returns(&studio.borrow().project(), track)
            .iter()
            .filter(|i| i.muted)
            .map(|i| i.track.0)
            .collect::<Vec<_>>()
    };
    window.settle(80.);
    let _ = window.pixels();
    window.in_runtime(|| screen.print_path.clone().set(Some(track)));
    window.settle(120.);
    let p = window.pixels();
    let mut enc = png::Encoder::new(
        std::fs::File::create(std::env::var_os("PRINT_PNG").unwrap()).unwrap(),
        p.width,
        p.height,
    );
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&p.rgba).unwrap();
    let at = window.middle("[data-print-switch=yes]").unwrap();
    window.down(at, 200.);
    window.up(at, 230.);
    window.settle(265.);
    assert_eq!(muted(), [4, 6, 9]);
    window.in_runtime(|| screen.run_action(project::HistoryAction::Undo.into()));
    assert!(muted().is_empty());
    window.in_runtime(|| screen.run_request(ask(Op::Replace))).unwrap();
    assert_eq!(muted(), [4, 6, 9]);
    window.in_runtime(|| screen.run_request(ask(Op::Restore))).unwrap();
    assert!(muted().is_empty());
    let _ = engine.project.state();
}
