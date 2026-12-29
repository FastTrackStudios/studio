//! The existing song's mix versions, with a separate monitor-only comparison.
mod effect;
use crate::screen::Screen;
use dioxus::prelude::*;
pub(crate) use effect::EffectMatch;
use mix_snapshot::{Category as Kind, SnapshotAction as Edit, SnapshotId};
use mixer::view::VersionOperation as Op;
use std::{collections::BTreeSet, sync::Arc};

#[derive(Clone, Default)]
pub(crate) enum Preview {
    #[default]
    Idle,
    Working(Arc<()>),
    Ready(Arc<Pair>, Option<Op>),
    Failed(String),
}
pub(crate) struct Pair {
    name: String,
    levels: [f64; 2],
    samples: [Vec<[f32; 2]>; 2],
}

fn loudness(data: &[f32], rate: u32) -> Result<f64, String> {
    let mut meter = ebur128::EbuR128::new(2, rate, ebur128::Mode::I).map_err(|e| e.to_string())?;
    meter.add_frames_f32(data).map_err(|e| e.to_string())?;
    meter
        .loudness_global()
        .ok()
        .filter(|l| l.is_finite())
        .ok_or_else(|| "Silent excerpt. Move the cursor and try again.".into())
}
fn matched(name: String, data: [Vec<f32>; 2], rate: u32) -> Result<Pair, String> {
    let levels = [loudness(&data[0], rate)?, loudness(&data[1], rate)?];
    let (_, trim) = mix_variants::trims(&levels.map(Some));
    let samples = std::array::from_fn(|n| {
        let gain = mix_variants::db_to_gain(trim[n]) as f32;
        data[n].chunks_exact(2).map(|f| [f[0] * gain, f[1] * gain]).collect()
    });
    Ok(Pair { name, levels, samples })
}

pub(crate) fn execute(screen: &Screen, op: Op, id: Option<u64>) -> Result<Option<serde_json::Value>, String> {
    let mut open = screen.versions;
    let mut preview = screen.matched;
    let engine = || {
        screen
            .platform
            .hub
            .as_ref()
            .map(|h| h.borrow().engine().clone())
            .ok_or("No audio engine")
    };
    match op {
        Op::Show => open.set(true),
        Op::Close | Op::Stop => {
            if let Ok(e) = engine() {
                e.audition.stop();
            }
            let current = preview.peek().clone();
            if let Preview::Ready(pair, _) = current {
                preview.set(Preview::Ready(pair, None));
            }
            if op == Op::Close {
                open.set(false);
                preview.set(Preview::Idle)
            }
        }
        Op::Status => {}
        Op::Prepare => {
            let id = SnapshotId(id.ok_or("Choose a snapshot")?);
            let name = screen.project.peek().snapshots.get(id).ok_or("No such snapshot")?.name.clone();
            let e = engine()?;
            e.audition.stop();
            let from = screen.timeline.peek().presence.edit_cursor;
            let token = Arc::new(());
            preview.set(Preview::Working(token.clone()));
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let result = e.snapshot_pair(id, from).and_then(|data| matched(name, data, e.audition.rate));
                let _ = tx.send(result);
            });
            spawn(async move {
                while matches!(&*preview.peek(),Preview::Working(now) if Arc::ptr_eq(now,&token)) {
                    match rx.try_recv() {
                        Ok(result) => {
                            preview.set(match result {
                                Ok(p) => Preview::Ready(Arc::new(p), None),
                                Err(why) => Preview::Failed(why),
                            });
                            break;
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => futures_timer::Delay::new(std::time::Duration::from_millis(50)).await,
                        Err(_) => {
                            preview.set(Preview::Failed("Preview stopped".into()));
                            break;
                        }
                    }
                }
            });
        }
        Op::A | Op::B => {
            let e = engine()?;
            let Preview::Ready(pair, _) = preview.peek().clone() else {
                return Err("Prepare a comparison first".into());
            };
            e.audition.play(e.audition.stop(), pair.samples[usize::from(op == Op::B)].clone())?;
            preview.set(Preview::Ready(pair, Some(op)));
        }
    }
    Ok(Some(match &*preview.peek() {
        Preview::Idle => serde_json::json!({"status":"idle"}),
        Preview::Working(_) => serde_json::json!({"status":"measuring"}),
        Preview::Ready(pair, side) => serde_json::json!({"status":"ready","selected":side,"name":pair.name,"lufs":pair.levels}),
        Preview::Failed(why) => serde_json::json!({"status":"error","reason":why}),
    }))
}

#[component]
pub(crate) fn Window() -> Element {
    let screen: Screen = use_context();
    rsx! {if (screen.versions)(){Panel{}}}
}

#[component]
fn Panel() -> Element {
    use Kind::*;
    let screen: Screen = use_context();
    let mut name = use_signal(String::new);
    let mut selected = use_signal(|| false);
    let mut kinds = use_signal(Kind::all);
    let song = screen.project.read();
    let tracks = screen.timeline.read().presence.tracks.iter().copied().collect::<BTreeSet<_>>();
    let scope = selected().then_some(tracks.clone());
    let only = kinds();
    let invalid = only.is_empty() || scope.as_ref().is_some_and(BTreeSet::is_empty);
    let next = SnapshotId(song.snapshots.all().map(|(id, _)| id.0).max().unwrap_or(0) + 1);
    let versions = song.snapshots.all().map(|(id, s)| (id, s.name.clone())).collect::<Vec<_>>();
    let duplicate = song.snapshots.named(name().trim()).is_some();
    let command = use_callback({
        let screen = screen.clone();
        move |(operation, id)| screen.run_action(mixer::MixerViewAction::MixVersions { operation, id }.into())
    });
    let edit = use_callback({
        let screen = screen.clone();
        move |action: Edit| screen.run_action(actions::Action::MixSnapshot(action))
    });
    let store = Edit::TakeSnapshot {
        id: next,
        name: name().trim().into(),
        scope: scope.clone(),
        only: Some(only.clone()),
        parent: None,
    };
    let btn = "padding:6px 9px;border:none;border-radius:4px;color:#efeff3;background:#34343a;font:inherit;white-space:nowrap;";
    let blue = format!("{btn}background:#176cbc;");
    let groups: &[(&str, &[Kind])] = &[
        ("Levels", &[Volume]),
        ("Pan", &[Pan, Width]),
        ("Mute", &[Mute]),
        ("Solo", &[Solo]),
        ("Polarity", &[Polarity]),
        ("Sends", &[Sends]),
        ("Effects", &[FxEnabled, FxParams, FxState]),
        ("Automation", &[Automation]),
    ];
    let status = screen.matched.read();
    rsx! {
        div{"data-mix-versions":"open",tabindex:0,style:"position:absolute;z-index:605;right:20px;bottom:65px;max-height:78%;width:670px;max-width:92%;overflow:auto;padding:16px;border:1px solid #46464b;border-radius:6px;background:#202024;color:#eee;font:13px sans-serif;box-shadow:0 8px 30px #0009;display:flex;flex-direction:column;gap:12px;",
            // Escape is the panel's, what is typed the field's. The rest are the window's: undo takes a recall back.
            onkeydown:move|e|if e.key().to_string()=="Escape"{e.stop_propagation();command.call((Op::Close,None))},
            div{style:"display:flex;align-items:center;gap:6px;",
                strong{style:"flex:1;","Mix snapshots"}
                button{style:if selected(){btn}else{&blue},onclick:move |_|selected.set(false),"Whole mix"}
                button{"data-selected-mix":"yes",style:if selected(){&blue}else{btn},onclick:move |_|selected.set(true),"Selected ({tracks.len()})"}
                button{style:btn,onclick:move |_|command.call((Op::Close,None)),"×"}
            }
            div{style:"display:flex;flex-wrap:wrap;gap:4px;",
                for &(label,parts) in groups{
                    button{"data-mix-kind":label,style:if kinds.read().contains(&parts[0]){&blue}else{btn},onclick:move |_|{
                        let on=kinds.peek().contains(&parts[0]);
                        for part in parts{if on{kinds.write().remove(part);}else{kinds.write().insert(*part);}}
                    },"{label}"}
                }
            }
            div{style:"display:flex;gap:8px;",
                input{"data-version-name":"yes",style:"{btn}flex:1;background:#151518;",placeholder:"Snapshot name",value:"{name}",oninput:move|e|name.set(e.value()),
                    onkeydown:move|e|if e.key().to_string()!="Escape"{e.stop_propagation()}}
                button{"data-keep-version":"yes",style:blue.as_str(),disabled:invalid||name().trim().is_empty(),onclick:move |_|{edit.call(store.clone());name.set(String::new())},if duplicate{"Replace"}else{"Store"}}
            }
            for (id,title) in versions.into_iter().rev(){
                {
                    let recall=Edit::RecallSnapshot{id,scope:scope.clone(),only:Some(only.clone())};
                    rsx!{div{style:"display:flex;gap:6px;align-items:center;border-top:1px solid #38383c;padding-top:8px;",
                        span{style:"flex:1;overflow-wrap:anywhere;","{title}"}
                        button{"data-version-recall":"{id.0}",style:btn,disabled:invalid,onclick:move |_|edit.call(recall.clone()),"Recall"}
                        button{style:btn,onclick:move |_|command.call((Op::Prepare,Some(id.0))),"Match A/B"}
                    }}
                }
            }
            match &*status{
                Preview::Idle=>rsx!{},
                Preview::Failed(why)=>rsx!{span{"{why}"}},
                Preview::Working(_)=>rsx!{span{"Measuring from cursor…"}},
                Preview::Ready(pair, side)=>rsx!{
                    div{style:"display:flex;gap:8px;align-items:center;",
                        span{style:"flex:1;",{format!("{} · Matched to {:.1} LUFS",pair.name,pair.levels[0].min(pair.levels[1]))}}
                        button{style:if *side==Some(Op::A){&blue}else{btn},onclick:move |_|command.call((Op::A,None)),"A · Current"}
                        button{style:if *side==Some(Op::B){&blue}else{btn},onclick:move |_|command.call((Op::B,None)),"B · Snapshot"}
                        button{style:btn,onclick:move |_|command.call((Op::Stop,None)),"Stop"}
                    }
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snapshot_matched_pair_is_level_without_changing_the_song() {
        let tone = |gain: f32| (0..48000).flat_map(|i| [(i as f32 * 0.12).sin() * gain; 2]).collect::<Vec<_>>();
        let pair = matched("test".into(), [tone(0.1), tone(0.4)], 48000).unwrap();
        let levels = pair.samples.map(|v| loudness(v.as_flattened(), 48000).unwrap());
        assert!((levels[0] - levels[1]).abs() < 0.01);
        assert!((pair.levels[1] - pair.levels[0] - 12.04).abs() < 0.01);
        assert!((levels[0] - pair.levels[0]).abs() < 0.01);
    }
}

#[cfg(test)]
#[test]
#[ignore = "Needs a scratch mix"]
fn snapshot_song_preview() {
    use project::Project;
    let engine = crate::start_engine(studio_engine::Config {
        output: studio_engine::Output::Offline,
        ..Default::default()
    })
    .unwrap();
    let path = std::path::PathBuf::from(std::env::var_os("VERSIONS_RPP").unwrap());
    engine.open_song_file(&path).unwrap();
    let id = SnapshotId(9999);
    let gain = engine.project.state().mixer.master.gain;
    engine
        .project
        .execute_all(vec![
            Edit::TakeSnapshot {
                id,
                name: "Full mix".into(),
                scope: None,
                only: None,
                parent: None,
            }
            .into(),
            mixer::MixerAction::SetVolume {
                id: mixer::StripId::MASTER,
                gain: gain * 0.5,
            }
            .into(),
        ])
        .unwrap();
    let before = engine.project.state();
    let pair = matched("Full mix".into(), engine.snapshot_pair(id, 48.).unwrap(), engine.audition.rate).unwrap();
    assert_eq!(engine.project.state(), before);
    let heard = pair
        .samples
        .each_ref()
        .map(|v| loudness(v.as_flattened(), engine.audition.rate).unwrap());
    println!("Raw {:?} LUFS, matched {heard:?} LUFS", pair.levels);
    assert!((heard[0] - heard[1]).abs() < 0.15);
    assert!((pair.levels[0] - pair.levels[1]).abs() > 2.);
    let mut room = crate::tests::common::Room::new(Arc::new(engine), 0);
    let studio = room.join(1, "Mix");
    room.pump();
    let (mut window, screen) = crate::tests::window_point::draw_with_hub(studio, "Mix", Some(room.hub.clone()));
    window.in_runtime(|| {
        screen.versions.clone().set(true);
        screen.matched.clone().set(Preview::Ready(Arc::new(pair), None));
    });
    window.settle(120.);
    assert!(window.find("[data-mix-versions]").is_some());
    for (op, expected) in [(Op::A, Some("a")), (Op::Stop, None), (Op::B, Some("b"))] {
        let state = window.in_runtime(|| execute(&screen, op, None)).unwrap().unwrap();
        assert_eq!(state["selected"].as_str(), expected);
        window.settle(50.);
    }
    let p = window.pixels();
    let mut enc = png::Encoder::new(
        std::fs::File::create(path.with_extension("versions.png")).unwrap(),
        p.width,
        p.height,
    );
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&p.rgba).unwrap();
}
