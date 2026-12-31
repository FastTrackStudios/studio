//! The existing song's mix versions, with a separate monitor-only comparison.
mod effect;
use crate::screen::Screen;
use dioxus::prelude::*;
pub(crate) use effect::EffectMatch;
use mix_snapshot::{Category as Kind, SnapshotAction as Edit, SnapshotId};
use mixer::view::VersionOperation as Op;
use std::{collections::BTreeSet, sync::Arc};
use window_parts::{Button, Choices, Corner, Field, Tone};

#[derive(Clone, Default)]
pub(crate) enum Preview {
    #[default]
    Idle,
    /// Which measurement it is, and what is measured.
    Working(Arc<()>, &'static str),
    Ready(Arc<Pair>, Option<Op>),
    Failed(String),
}
pub(crate) struct Pair {
    name: String,
    levels: [f64; 2],
    samples: [Vec<[f32; 2]>; 2],
}

/// Where a comparison starts, what it never goes past, and what that is
/// called: in the loop, when one is on, for that is what's being mixed; else
/// from the cursor.
fn starts(shown: &crate::screen::Shown, cursor: f64) -> (f64, Option<f64>, &'static str) {
    match shown.loop_range.filter(|_| shown.looping) {
        Some((start, end)) => (start, Some(end), "Measuring in the loop…"),
        None => (cursor, None, "Measuring from the cursor…"),
    }
}

fn loudness(data: &[f32], rate: u32) -> Result<f64, String> {
    let mut meter = ebur128::EbuR128::new(2, rate, ebur128::Mode::I).map_err(|e| e.to_string())?;
    meter.add_frames_f32(data).map_err(|e| e.to_string())?;
    meter
        .loudness_global()
        .ok()
        .filter(|l| l.is_finite())
        .ok_or_else(|| "Silent excerpt. Try another part of the song.".into())
}
fn matched(name: String, data: [Vec<f32>; 2], rate: u32) -> Result<Pair, String> {
    let levels = [loudness(&data[0], rate)?, loudness(&data[1], rate)?];
    let (_, trim) = mix_variants::trims(&levels.map(Some));
    let samples = std::array::from_fn(|n| {
        let gain = mix_variants::db_to_gain(trim[n]) as f32;
        data[n].as_chunks::<2>().0.iter().map(|f| [f[0] * gain, f[1] * gain]).collect()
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
            let (from, until, measuring) = starts(&screen.transport.peek(), screen.timeline.peek().presence.edit_cursor);
            let token = Arc::new(());
            preview.set(Preview::Working(token.clone(), measuring));
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let result = e
                    .snapshot_pair(id, from, until)
                    .and_then(|data| matched(name, data, e.audition.rate));
                let _ = tx.send(result);
            });
            spawn(async move {
                while matches!(&*preview.peek(),Preview::Working(now, _) if Arc::ptr_eq(now,&token)) {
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
        Preview::Working(..) => serde_json::json!({"status":"measuring"}),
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
    let safe = song.snapshots.safes().to_vec();
    let only = kinds();
    let invalid = only.is_empty() || scope.as_ref().is_some_and(BTreeSet::is_empty);
    let next = SnapshotId(song.snapshots.all().map(|(id, _)| id.0).max().unwrap_or(0) + 1);
    let current = mix_snapshot::capture(String::new(), scope.as_ref(), Some(&only), song.mix());
    let versions = song
        .snapshots
        .all()
        .map(|(id, saved)| {
            let changes = mix_snapshot::differences(&song.snapshots.but_safe(saved, song.mix()), &current, Some(&only))
                .into_iter()
                .filter_map(|diff| {
                    let mix_snapshot::Subject::Strip(strip) = diff.subject else {
                        return None;
                    };
                    let name = match strip {
                        mixer::StripId::Track(track) if saved.strips.contains_key(&track) && current.strips.contains_key(&track) => {
                            song.tracks.get(track)?.name.as_str()
                        }
                        mixer::StripId::Master(_) if saved.master.is_some() && current.master.is_some() => "Master",
                        _ => return None,
                    };
                    Some(format!("{name} · {:?}", diff.category))
                })
                .collect::<Vec<_>>()
                .join(", ");
            (id, saved.name.clone(), changes)
        })
        .collect::<Vec<_>>();
    // What's picked over the list, of the picked tracks and what is in them.
    let protect = Edit::SetRecallSafe {
        strips: mix_snapshot::subtree(&song.tracks, &tracks).into_iter().map(Into::into).collect(),
        only: only.clone(),
    };
    let unprotect = Edit::SetRecallSafe {
        strips: safe.iter().map(|safe| safe.strip).collect(),
        only: BTreeSet::new(),
    };
    let names = safe
        .iter()
        .filter_map(|safe| match safe.strip {
            mixer::StripId::Track(track) => song.tracks.get(track).map(|t| t.name.as_str()),
            mixer::StripId::Master(_) => Some("Master"),
        })
        .collect::<Vec<_>>()
        .join(", ");
    let stretch = screen.timeline.read().presence.time_selection;
    let here = use_memo({
        let project = screen.project;
        move || project.read().at_snapshot()
    })();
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
    let lit = groups
        .iter()
        .enumerate()
        .filter(|(_, (_, parts))| only.contains(&parts[0]))
        .map(|(n, _)| n)
        .collect::<Vec<_>>();
    let nameless = name().trim().is_empty();
    let keep = use_callback(move |action: Edit| {
        edit.call(action);
        name.set(String::new());
    });
    let entered = store.clone();
    rsx! {
        Corner {
            title: "Mix snapshots",
            width: 640,
            over: 605,
            onclose: move |()| command.call((Op::Close, None)),
            "data-mix-versions": "open",
            beside: rsx! {
                Choices {
                    mark: "mix-scope",
                    names: vec!["Whole mix".to_owned(), format!("Selected ({})", tracks.len())],
                    lit: vec![usize::from(selected())],
                    onpick: move |n| selected.set(n == 1),
                }
            },
            div { style: "flex:none; display:flex;",
                Choices {
                    mark: "mix-part",
                    names: groups.iter().map(|(label, _)| (*label).to_owned()).collect::<Vec<_>>(),
                    lit,
                    onpick: move |n: usize| {
                        let parts = groups[n].1;
                        let on = kinds.peek().contains(&parts[0]);
                        for part in parts {
                            if on { kinds.write().remove(part); } else { kinds.write().insert(*part); }
                        }
                    },
                }
            }
            div { class: "fts-w-row",
                Button { bar: true, "data-protect-selected": "yes", disabled: tracks.is_empty() || only.is_empty(),
                    title: "Have no snapshot change the parts picked above, on the selected tracks",
                    onpress: move |()| edit.call(protect.clone()),
                    "Protect selected"
                }
                if !safe.is_empty() {
                    Button { bar: true, tone: Tone::Quiet, "data-clear-protection": "yes",
                        onpress: move |()| edit.call(unprotect.clone()),
                        "Clear"
                    }
                }
                span { class:"fts-w-row-name fts-w-note",
                    if safe.is_empty() { "Keep selected tracks unchanged on recall" }
                    else { "Safe · {names}" }
                }
            }
            // Over the list: the panel grows upwards, and its rows stay under the hand.
            match &*status {
                Preview::Idle => rsx! {},
                Preview::Failed(why) => rsx! { div { class: "fts-w-row fts-w-warn", "{why}" } },
                Preview::Working(_, measuring) => rsx! { div { class: "fts-w-row fts-w-note", "{measuring}" } },
                Preview::Ready(pair, side) => rsx! {
                    div { class: "fts-w-row", style: "padding-top:8px;",
                        span { class: "fts-w-row-name",
                            "{pair.name} "
                            span { class: "fts-w-note", {format!("both at {:.1} LUFS", pair.levels[0].min(pair.levels[1]))} }
                        }
                        Choices {
                            mark: "mix-side",
                            names: vec!["A  Now".to_owned(), "B  Snapshot".to_owned()],
                            lit: side.iter().filter_map(|side| match side { Op::A => Some(0), Op::B => Some(1), _ => None }).collect::<Vec<_>>(),
                            onpick: move |n| command.call((if n == 0 { Op::A } else { Op::B }, None)),
                        }
                        Button { bar: true, onpress: move |()| command.call((Op::Stop, None)), "Stop" }
                    }
                },
            }
            if !versions.is_empty() {
                div { class: "fts-w-list",
                    for (id, title, changes) in versions.into_iter().rev() {
                        {
                            let recall = Edit::RecallSnapshot { id, scope: scope.clone(), only: Some(only.clone()) };
                            let write = stretch.map(|over| Edit::WriteSnapshot { id, from: over.start, to: over.end, scope: scope.clone(), only: Some(only.clone()) });
                            rsx! {
                                div { key: "{id.0}", class: "fts-w-row",
                                    div { class: "fts-w-row-name", style: "display:flex; align-items:center; gap:6px; flex-wrap:wrap;",
                                        span { "{title}" }
                                        if !changes.is_empty() {
                                            span { class: "fts-w-note", "data-version-diff": "{id.0}", title: "{changes}", style:"max-width:100%; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;", "{changes}" }
                                        }
                                        match here.filter(|(head, _)| *head == id) {
                                            Some((_, true)) => rsx! { span { class: "fts-w-here", "data-version-here": "{id.0}", "The mix is here" } },
                                            Some(_) => rsx! { span { class: "fts-w-note", "data-version-left": "{id.0}", "The mix has changed since" } },
                                            None => rsx! {},
                                        }
                                    }
                                    Button { bar: true, "data-version-compare": "{id.0}",
                                        title: "Hear it against the mix as it is now, both at the same loudness",
                                        onpress: move |()| command.call((Op::Prepare, Some(id.0))),
                                        "Compare A/B"
                                    }
                                    Button { bar: true, "data-version-recall": "{id.0}", disabled: invalid,
                                        onpress: move |()| edit.call(recall.clone()),
                                        "Recall"
                                    }
                                    if let Some(write) = write {
                                        Button { bar: true, "data-version-write": "{id.0}", disabled: invalid,
                                            title: "Write it into the automation there is, over the time selection",
                                            onpress: move |()| edit.call(write.clone()),
                                            "Write"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            // Under the list, at the foot the panel stands on: it stays where it
            // is while the list grows.
            div { style: "flex:none; display:flex; gap:8px;",
                Field {
                    style: "flex:1 1 0;",
                    "data-version-name": "yes",
                    placeholder: "Snapshot name",
                    value: name(),
                    oninput: move |text| name.set(text),
                    onenter: move |()| if !invalid && !nameless { keep.call(entered.clone()) },
                }
                Button { tone: Tone::Main, disabled: invalid || nameless, "data-keep-version": "yes",
                    onpress: move |()| keep.call(store.clone()),
                    if duplicate { "Replace" } else { "Store" }
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comparison_plays_the_loop_when_one_is_on_and_else_from_the_cursor() {
        let mut shown = crate::screen::Shown {
            loop_range: Some((80.0, 100.0)),
            ..Default::default()
        };
        let from_the_cursor = (3.0, None, "Measuring from the cursor…");
        assert_eq!(starts(&shown, 3.0), from_the_cursor);
        shown.looping = true;
        assert_eq!(starts(&shown, 3.0), (80.0, Some(100.0), "Measuring in the loop…"));
        shown.loop_range = None;
        assert_eq!(starts(&shown, 3.0), from_the_cursor);
    }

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
    let pair = matched(
        "Full mix".into(),
        engine.snapshot_pair(id, 48., None).unwrap(),
        engine.audition.rate,
    )
    .unwrap();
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
