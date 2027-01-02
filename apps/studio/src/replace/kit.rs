//! A kit follows the edit group's markers. Never write a second MIDI part.
mod measure;
mod review;
pub(crate) mod suggest;
pub(crate) mod swap;
pub(crate) mod swap_view;
pub(crate) mod view;
use super::{Plan, change};
use editing::{EditGroup, Flag, Playing};
use effect_chains::Owner;
use project::{ProjectAction, ProjectState};
use routing::{Channels, RoutingAction, Send};
use serde::Deserialize;
use signal::{Block, ChainAction};
use std::{
    collections::{BTreeMap, BTreeSet},
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
};
use track::{Track, TrackAction, TrackId};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Kit {
    group: Option<u64>,
    preset: String,
    #[serde(default)]
    routes: Vec<Route>,
    #[serde(default)]
    measure: bool,
    #[serde(default)]
    repair: bool,
    #[serde(default)]
    align_ms: BTreeMap<u8, f64>,
    #[serde(default)]
    mute_prints: BTreeSet<u64>,
    #[serde(rename = "confirm")]
    _confirm: Option<String>,
}

#[derive(Deserialize, serde::Serialize, Clone)]
#[serde(deny_unknown_fields)]
struct Route {
    output: u32,
    track: u64,
    gain: Option<f64>,
    #[serde(default)]
    invert: bool,
}

fn group(song: &ProjectState, selected: Option<u64>) -> Result<&EditGroup, String> {
    let mut groups = song
        .editing
        .groups()
        .iter()
        .filter(|g| selected.is_none_or(|id| g.id.0 == id) && !g.events.is_empty());
    let group = groups.next().ok_or("No hit markers in the selected song or group")?;
    if groups.next().is_some() {
        return Err(format!(
            "Choose an edit group by number: {}",
            song.editing
                .groups()
                .iter()
                .filter(|g| !g.events.is_empty())
                .map(|g| format!("{} ({})", g.id.0, g.name))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if !group
        .tracks
        .iter()
        .any(|t| !t.key && !t.classes.is_empty() && song.tracks.get(t.track).is_some())
    {
        return Err("No close mic assigned to a drum in this group".into());
    }
    Ok(group)
}

#[cfg(test)]
fn plan(song: &ProjectState, args: &serde_json::Value) -> Result<Plan, String> {
    build(song, args, Path::new(""))
}
pub(crate) fn build(song: &ProjectState, args: &serde_json::Value, folder: &Path) -> Result<Plan, String> {
    let mut kit: Kit = serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
    let group = group(song, kit.group)?;
    let key = format!("hits:{}", group.id.0);
    if song
        .effects
        .chains()
        .iter()
        .flat_map(|c| &c.chain.lanes)
        .flat_map(|l| &l.blocks)
        .any(|b| b.key.as_ref() == Some(&key))
    {
        return Err("A sampler already follows these hits. mix.swap_drums gives it another sound".into());
    }
    let path = Path::new(&kit.preset);
    if !path.is_absolute() || !path.is_file() || path.extension().is_none_or(|ext| ext != "signalpreset") {
        return Err("Choose an existing .signalpreset file by its absolute path".into());
    }
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let preset = sampler_bank::PresetSpec::parse(&text).map_err(|e| e.to_string())?;
    let root = path.parent().ok_or("Preset folder is missing")?;
    let mut hash = DefaultHasher::new();
    text.hash(&mut hash);
    for engine in &preset.engines {
        let file = root.join(&engine.engine);
        let spec = std::fs::read_to_string(&file).map_err(|e| format!("Kit engine {}: {e}", engine.id))?;
        spec.hash(&mut hash);
        let spec = sampler_bank::EngineSpec::parse(&spec).map_err(|e| e.to_string())?;
        if !file.parent().unwrap_or(root).join(spec.block.pack).is_file() {
            return Err(format!("Missing sample pack for {}", engine.id));
        }
    }
    let source = editing::Song {
        items: song.items.clone(),
        ..Default::default()
    };
    let playing = Playing::of(&source, group);
    let notes = group.written_notes();
    let mut counts = BTreeMap::new();
    for event in &group.events {
        if !event.peak_db.is_finite() || [Flag::Unsure, Flag::Bleed, Flag::FalseDouble].into_iter().any(|f| event.has(f)) {
            continue;
        }
        let Some(&note) = notes.get(&event.class) else { continue };
        let hits = playing.heard(event).into_iter().filter(|at| at.is_finite() && *at >= 0.).count();
        if hits > 0 {
            *counts.entry((&event.class, note)).or_insert(0usize) += hits;
        }
    }
    if counts.is_empty() {
        return Err("No playable hits with assigned notes".into());
    }
    let track = song.next_track();
    let mut block = Block::signal(song.next_block().to_string(), "sampler");
    block.name = preset.name.clone();
    block.key = Some(key);
    block.state = Some(kit.preset.clone());
    let mut lines = vec![format!(
        "{} · group {} · new kit track {} · {}",
        group.name, group.id.0, track.0, kit.preset
    )];
    if kit.routes.is_empty() {
        kit.routes = measure::suggest(song, group, &preset);
    }
    let mut edits = if kit.repair || kit.measure {
        measure::inspect(song, group, &mut kit, folder, &mut lines)?
    } else {
        vec![]
    };
    for ((class, note), count) in &counts {
        if !preset
            .note_routing
            .iter()
            .any(|r| r.note == *note && r.targets.iter().any(|id| preset.engines.iter().any(|e| &e.id == id && !e.mute)))
        {
            return Err(format!("{} needs note {note} in the preset", class.0));
        }
        let ms = kit.align_ms.get(note).copied().unwrap_or_default();
        lines.push(format!("{} · {count} playable markers · note {note} · {ms:.2} ms", class.0));
    }
    for (note, ms) in kit.align_ms {
        if !counts.keys().any(|(_, n)| *n == note) || !(-50.0..=50.0).contains(&ms) {
            return Err(format!("Check timing for note {note}"));
        }
        block.params.insert(format!("align_ms_{note}"), ms);
    }
    edits.extend::<[ProjectAction; 3]>([
        TrackAction::AddTrack {
            track: Track::new(track, "Kit"),
        }
        .into(),
        change(
            Owner::Track(track),
            ChainAction::AddBlock {
                layer: signal::MAIN.into(),
                block,
                at: None,
            },
        ),
        RoutingAction::SetParentSend { track, on: false }.into(),
    ]);
    let mut expected: BTreeSet<u32> = preset
        .routing
        .iter()
        .filter_map(|r| match r.to.as_str() {
            "master" => Some(1),
            target => target.strip_prefix("main")?.parse().ok(),
        })
        .collect();
    if preset.routing.is_empty() {
        expected.insert(1);
    }
    let mut outputs = BTreeSet::new();
    if kit.routes.is_empty() {
        return Err("Choose at least one stereo output".into());
    }
    for (route, id) in kit.routes.into_iter().zip(song.next_sends()) {
        if !(1..=16).contains(&route.output) || !outputs.insert(route.output) {
            return Err("Choose each output once, from 1 to 16".into());
        }
        let to = song.tracks.get(TrackId(route.track)).ok_or("Missing destination track")?;
        if kit.mute_prints.contains(&route.track) {
            return Err("A destination cannot also be muted".into());
        }
        let mut send = Send::to_track(id, track, to.id);
        send.audio = Some(Channels {
            start: 2 * (route.output - 1),
            count: 2,
        });
        send.gain = route.gain.unwrap_or(1.);
        send.inverted = route.invert;
        lines.push(format!(
            "Output {} → {} ({}) · gain {:.2} · polarity {}",
            route.output,
            to.name,
            route.track,
            send.gain,
            if send.inverted { "inverted" } else { "normal" }
        ));
        edits.push(RoutingAction::AddSend { send }.into());
    }
    if outputs != expected {
        return Err(format!("Route each stereo output of this preset once: {expected:?}"));
    }
    for &id in &kit.mute_prints {
        let t = TrackId(id);
        let mut items = song.items.on(t).peekable();
        if song.routing.receives(t).next().is_some()
            || song.tracks.all().iter().any(|child| child.parent == Some(t))
            || items.peek().is_none()
            || !items.all(project::prints::printed)
        {
            return Err(format!("Track {id} is not exclusively printed audio"));
        }
        lines.push(format!("Mute print track {id}"));
        edits.push(mixer::MixerAction::SetMute { id: t.into(), muted: true }.into());
    }
    if !kit.repair && !kit.measure {
        lines.push("No markers moved. Timing, polarity and gain use supplied values.".into());
    }
    song.apply_all(&edits).map_err(|e| format!("{e:?}"))?;
    serde_json::to_vec(&(song, &edits)).map_err(|e| e.to_string())?.hash(&mut hash);
    let actions = edits
        .into_iter()
        .map(crate::studio::named)
        .collect::<Option<_>>()
        .ok_or("Unsupported kit edit")?;
    Ok(Plan {
        actions,
        lines,
        prints: kit.mute_prints,
        token: format!("{:016x}", hash.finish()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use editing::{ClassLabel, EditGroupId, Editing, Event, EventId, GroupTrack};
    use serde_json::json;
    use std::fs;

    fn drums(id: u64) -> EditGroup {
        let mut group = EditGroup::new(EditGroupId(id), "Drums", edit_classes_dsp::presets::drums());
        for (i, (name, note)) in [("Kick", 36), ("Snare", 38), ("Tom", 41)].into_iter().enumerate() {
            let class = ClassLabel::new(name);
            group.tracks.push(GroupTrack::new(TrackId(1 + i as u64), [class.clone()]));
            group.note_map.insert(class.clone(), note);
            group.events.push(Event::new(EventId::new(name), class, 0.5 + i as f64));
        }
        group
    }

    #[test]
    fn kit_on_hits_requires_markers_one_group_and_a_close_mic() {
        let mut song = ProjectState::from_parts([Track::new(TrackId(1), "Kick")], []);
        assert!(group(&song, None).unwrap_err().contains("No hit markers"));
        let mut stem = drums(1);
        stem.tracks.clear();
        song.editing = Editing::from_groups([stem, drums(2)]);
        assert!(group(&song, None).unwrap_err().contains("Choose"));
        assert!(group(&song, Some(1)).unwrap_err().contains("No close mic"));
        assert_eq!(group(&song, Some(2)).unwrap().id.0, 2);
    }

    #[test]
    fn kit_on_hits_plans_one_sampler_and_routes_each_pair_once() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let wave = root.join("hit.wav");
        let mut w = hound::WavWriter::create(
            &wave,
            hound::WavSpec {
                channels: 1,
                sample_rate: 48000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        for i in 0..4800 {
            w.write_sample(if (72..120).contains(&i) { 8000i16 } else { 0 }).unwrap();
        }
        w.finalize().unwrap();
        let spec = root.join("kit.styx");
        fs::write(&spec,"name Hit\narticulations ( { id Sus, label Sustain, kind @Sustain, rr 1 } )\nzones ( { file hit.wav, key_min 36, key_max 36, root_key 36, articulation Sus }\n { file hit.wav, key_min 38, key_max 38, root_key 38, articulation Sus }\n { file hit.wav, key_min 41, key_max 41, root_key 41, articulation Sus } )\n").unwrap();
        sample_stream::cache::create_signal_pack(&root.join("hit.signalpack"), &spec, root, std::iter::once(wave.as_path())).unwrap();
        fs::write(root.join("hit.signalengine"), "name Hit\nblock { pack hit.signalpack }\n").unwrap();
        let path = root.join("kit.signalpreset");
        fs::write(
            &path,
            r#"name Kit
engines (
    { id drum, engine hit.signalengine }
)
note_routing (
    { note 36, targets (drum) }
    { note 38, targets (drum) }
    { note 41, targets (drum) }
)
routing (
    { from drum, to master }
    { from drum, to main2 }
    { from drum, to main3 }
)
"#,
        )
        .unwrap();
        let mut print = audio_item::AudioItem::new("print.wav").item(item::ItemId(1), TrackId(4), 0., 3.);
        print.data.insert("freeze_post_fx".into(), item::KindValue::Flag(true));
        use project::Project as _;
        let engine = crate::tests::common::engine();
        let mut setup: Vec<ProjectAction> = (1..=4)
            .map(|n| {
                TrackAction::AddTrack {
                    track: Track::new(TrackId(n), format!("Track {n}")),
                }
                .into()
            })
            .collect();
        setup.push(item::ItemAction::AddItem { item: print }.into());
        let mut group = drums(1);
        group.events[0].at += 0.005;
        group.events.push(Event::new(EventId::new("right"), ClassLabel::new("Kick"), 1.));
        let mic = root.join("mic.wav");
        let mut w = hound::WavWriter::create(
            &mic,
            hound::WavSpec {
                channels: 1,
                sample_rate: 48000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        for i in 0..144000 {
            let pos = i % 24000;
            let start = if i >= 120000 {
                48
            } else if i >= 72000 {
                24
            } else {
                0
            };
            w.write_sample(if i >= 24000 && (start..start + 48).contains(&pos) {
                -8000i16
            } else {
                0
            })
            .unwrap();
        }
        w.finalize().unwrap();
        for n in 1..=3 {
            let item = audio_item::AudioItem::new(&*mic.to_string_lossy()).item(item::ItemId(10 + n), TrackId(n), 0., 3.);
            setup.push(item::ItemAction::AddItem { item }.into());
        }
        setup.push(ProjectAction::Editing(editing::EditingAction::AddEditGroup { group }));
        engine.project.execute_all(setup).unwrap();
        let song = engine.project.state();
        let args = json!({"preset":path,"align_ms":{"36":-1.5},"routes":[{"output":1,"track":1},{"output":2,"track":2,"invert":true},{"output":3,"track":3,"gain":0.5}],"mute_prints":[4]});
        let preview = plan(&song, &args).unwrap();
        let slot = song.next_block();
        let track = song.next_track();
        let by = session::Author::LOCAL;
        engine
            .run_batch(actions::Batch {
                by,
                actions: preview.actions,
                label: Some("Kit on the hits".into()),
                if_revision: None,
            })
            .unwrap();
        let after = engine.project.state();
        assert_eq!(after.tracks.all().len(), 5);
        let kit = after.effects.block(slot).unwrap().2;
        assert_eq!(kit.key.as_deref(), Some("hits:1"));
        assert_eq!(kit.params["align_ms_36"], -1.5);
        let sends = after.routing.sends();
        assert_eq!(sends.len(), 3);
        assert!(!after.routing.parent_send(track));
        assert!(sends[1].inverted);
        assert_eq!(sends[2].audio.unwrap().start, 4);
        assert!(after.mixer.strip(TrackId(4)).muted);
        assert_eq!(after.editing, song.editing);
        assert!(plan(&after, &args).is_err());
        engine
            .run(actions::Request {
                by,
                action: project::HistoryAction::Undo.into(),
            })
            .unwrap();
        assert!(engine.project.state() == song);
        let mut bank = sampler_bank::SamplerBank::new(48000);
        bank.load_instrument("kit", &path, Some(root), "", "").unwrap();
        for cache in bank.sample_caches("kit") {
            cache.set_live(false);
        }
        assert_eq!(bank.preload_instrument("kit").unwrap().failed, 0);
        bank.note_on("kit", 36, 110);
        let mut audio = [0.0; 1024];
        bank.render(&mut audio);
        assert!(audio.iter().any(|s| s.abs() > 0.001));
        let measured = plan(&song,&json!({"preset":path,"measure":true,"repair":true,"routes":[{"output":1,"track":1},{"output":2,"track":2},{"output":3,"track":3}]})).unwrap();

        let rows = review::rows(&song, &song.editing.groups()[0], &path, &measured, true).unwrap();
        assert_eq!(rows.len(), 3);
        let clip = review::listen(&song, &song.editing.groups()[0], root, &measured, 48000).unwrap();
        let (dry, wet) = clip.split_at(clip.len() / 2);
        assert!(dry.iter().any(|s| s[0].abs() > 0.01));
        assert!(dry.iter().zip(wet).any(|(a, b)| (a[0] - b[0]).abs() > 0.01));
        assert!(engine.project.state() == song);
        engine
            .run_batch(actions::Batch {
                by,
                actions: measured.actions,
                label: None,
                if_revision: None,
            })
            .unwrap();
        let aligned = engine.project.state();
        let hits = &aligned.editing.groups()[0].events;
        assert!((hits[0].at - 0.5).abs() < 0.0001);
        assert_eq!(hits.iter().find(|e| e.id.0 == "right").unwrap().at, 1.);
        let params = &aligned.effects.block(slot).unwrap().2.params;
        for (note, expected) in [(36, -1.5), (38, -1.), (41, -0.5)] {
            assert!((params[&format!("align_ms_{note}")] - expected).abs() < 0.1, "{params:?}");
        }
        assert!(aligned.routing.sends().iter().all(|s| s.inverted));
        engine
            .run(actions::Request {
                by,
                action: project::HistoryAction::Undo.into(),
            })
            .unwrap();
        assert!(engine.project.state() == song);
        let mut missing = args.clone();
        missing["routes"].as_array_mut().unwrap().pop();
        assert!(plan(&song, &missing).is_err());
        let mut bad = args;
        bad["mute_prints"] = json!([1]);
        assert!(plan(&song, &bad).is_err());
    }
}
