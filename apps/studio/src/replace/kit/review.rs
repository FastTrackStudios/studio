//! Editable preview. A changed kit becomes a new preset in the song. The
//! library and its sample packs are read only.
use super::*;
use sampler_bank::{PresetSpec, RoutingRule};
use std::{io::Write as _, path::PathBuf};

#[derive(Clone)]
pub(super) struct Sound {
    pub name: String,
    path: PathBuf,
}
#[derive(Clone)]
pub(super) struct Drum {
    pub name: String,
    pub hits: usize,
    pub matched: bool,
    pub attention: String,
    pub sounds: Vec<Sound>,
    pub choice: usize,
    pub db: f32,
    pub on: bool,
    note: u8,
}
impl Drum {
    pub fn step(&mut self, by: isize) {
        self.choice = (self.choice as isize + by).rem_euclid(self.sounds.len() as isize) as usize;
    }
}

pub(super) fn rows(song: &ProjectState, group: &EditGroup, path: &Path, plan: &Plan, measure: bool) -> Result<Vec<Drum>, String> {
    let spec = PresetSpec::from_file(path).map_err(|e| e.to_string())?;
    let root = path.parent().ok_or("Missing preset folder")?;
    let mut choices = vec![(path.to_owned(), spec)];
    let mut others: Vec<_> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|p| p != path && p.extension().is_some_and(|s| s == "signalpreset"))
        .collect();
    others.sort();
    for other in others {
        if let Ok(p) = PresetSpec::from_file(&other) {
            choices.push((other, p));
        }
    }
    let edited = song
        .apply_all(&plan.actions.iter().filter_map(|a| a.project()).collect::<Vec<_>>())
        .map_err(|e| format!("{e:?}"))?;
    let after = edited.editing.group(group.id).ok_or("Missing drums")?;
    let block = edited.effects.block(song.next_block()).ok_or("Missing sampler")?.2;
    let source = editing::Song {
        items: song.items.clone(),
        ..Default::default()
    };
    let playing = Playing::of(&source, group);
    let mut rows = vec![];
    for (class, note) in group.written_notes() {
        let mut hits = 0;
        let mut moved = vec![];
        for event in group.events.iter().filter(|e| {
            e.class == class && e.peak_db.is_finite() && ![Flag::Unsure, Flag::Bleed, Flag::FalseDouble].iter().any(|&f| e.has(f))
        }) {
            hits += playing.heard(event).len();
            if let Some(new) = after.event(&event.id)
                && new.at < event.at
            {
                moved.push((event.at - new.at) * 1000.);
            }
        }
        if hits == 0 {
            continue;
        }
        let mut sounds = vec![];
        for (file, p) in &choices {
            if let Some(route) = p.note_routing.iter().find(|r| r.note == note && !r.targets.is_empty()) {
                let name = format!("{} · {}", p.name, route.targets.join(" + "));
                sounds.push(Sound { name, path: file.clone() });
            }
        }
        if sounds.is_empty() {
            return Err(format!("Choose a kit with a {} sound", class.0));
        }
        let mut attention = match moved.as_slice() {
            [] => String::new(),
            [ms] => format!("1 hit sat {ms:.1} ms late, corrected."),
            many => format!("{} late hits corrected.", many.len()),
        };
        if measure && !block.params.contains_key(&format!("align_ms_{note}")) {
            attention.push_str(" Check this drum by ear. No clear match.");
        }
        rows.push(Drum {
            name: class.0,
            hits,
            matched: block.params.contains_key(&format!("align_ms_{note}")),
            attention,
            sounds,
            choice: 0,
            db: 0.,
            on: true,
            note,
        });
    }
    rows.sort_by_key(|d| d.note);
    Ok(rows)
}

/// Split a shared engine only where necessary. Its own ports still feed
/// the same close, overhead and room returns.
pub(super) fn customized(path: &Path, drums: &[Drum]) -> Result<String, String> {
    let mut preset = PresetSpec::from_file(path).map_err(|e| e.to_string())?;
    let root = path.parent().ok_or("Missing preset folder")?;
    for engine in &mut preset.engines {
        engine.engine = root.join(&engine.engine).display().to_string();
    }
    for module in &mut preset.modules {
        module.module = root.join(&module.module).display().to_string();
    }
    let original = preset.clone();
    if preset.routing.is_empty() {
        preset.routing.extend(preset.engines.iter().map(|e| RoutingRule {
            from: e.id.clone(),
            to: "master".into(),
            gain_db: 0.,
            invert: None,
        }));
    }
    for drum in drums {
        if drum.on && drum.db == 0. && drum.choice == 0 {
            continue;
        }
        preset.note_routing.retain(|r| r.note != drum.note);
        if !drum.on {
            continue;
        }
        let source = &drum.sounds[drum.choice].path;
        let other = PresetSpec::from_file(source).map_err(|e| e.to_string())?;
        let mut route = other
            .note_routing
            .iter()
            .find(|r| r.note == drum.note)
            .ok_or("Sound changed. Preview again.")?
            .clone();
        let base = original.note_routing.iter().find(|r| r.note == drum.note).ok_or("Missing drum")?;
        for (i, target) in route.targets.iter_mut().enumerate() {
            let mut engine = other.engines.iter().find(|e| e.id == *target).ok_or("Missing sound")?.clone();
            engine.engine = source.parent().unwrap_or(root).join(&engine.engine).display().to_string();
            engine.id = format!("pad_{}_{}", drum.note, i);
            let old = base.targets.get(i).or_else(|| base.targets.first()).ok_or("Missing drum output")?;
            let mut outputs = 0;
            for edge in &original.routing {
                let (id, port) = edge
                    .from
                    .split_once('.')
                    .map_or((edge.from.as_str(), String::new()), |(id, p)| (id, format!(".{p}")));
                if id == old {
                    preset.routing.push(RoutingRule {
                        from: format!("{}{port}", engine.id),
                        to: edge.to.clone(),
                        gain_db: edge.gain_db + drum.db,
                        invert: edge.invert,
                    });
                    outputs += 1;
                }
            }
            if outputs == 0 {
                preset.routing.push(RoutingRule {
                    from: engine.id.clone(),
                    to: "master".into(),
                    gain_db: drum.db,
                    invert: None,
                });
            }
            *target = engine.id.clone();
            preset.engines.push(engine);
        }
        preset.note_routing.push(route);
    }
    let text = facet_styx::to_string(&preset).map_err(|e| e.to_string())?;
    PresetSpec::parse(&text).map_err(|e| e.to_string())?;
    Ok(text)
}

pub(super) fn apply_sound(plan: &mut Plan, path: &Path, drums: &[Drum], folder: &Path) -> Result<(), String> {
    if drums.iter().all(|d| d.on && d.db == 0. && d.choice == 0) {
        return Ok(());
    }
    let text = customized(path, drums)?;
    let mut preset = tempfile::Builder::new()
        .prefix("Kit-")
        .suffix(".signalpreset")
        .tempfile_in(folder)
        .map_err(|e| e.to_string())?;
    preset.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    let new = preset.path().display().to_string();
    for action in &mut plan.actions {
        if let Some(ProjectAction::Effects(mut fx)) = action.project()
            && let ChainAction::AddBlock { block, .. } = &mut fx.action
        {
            block.state = Some(new);
            *action = fx.into();
            preset.keep().map_err(|e| e.to_string())?;
            return Ok(());
        }
    }
    Err("Missing kit".into())
}

/// Two identical stretches of the dry drum tracks. Only the second one
/// has the proposed edits. No song files or plug-ins from the mix are opened.
pub(super) fn listen(song: &ProjectState, group: &EditGroup, folder: &Path, plan: &Plan, rate: u32) -> Result<Vec<[f32; 2]>, String> {
    use project::Project as _;
    use transport::{Transport as _, TransportAction};
    let inputs: BTreeSet<_> = group.tracks.iter().filter(|t| !t.key).map(|t| t.track).collect();
    let items = song
        .items
        .all()
        .iter()
        .filter(|item| inputs.contains(&item.track) && item.kind == "audio")
        .cloned();
    let mut copy = ProjectState::from_parts(song.tracks.all().iter().map(|t| Track::new(t.id, t.name.clone())), items);
    copy.compings = song.compings.clone();
    copy.tempo = song.tempo.clone();
    copy.editing = editing::Editing::from_groups([group.clone()]);
    let source = editing::Song {
        items: copy.items.clone(),
        ..Default::default()
    };
    let playing = Playing::of(&source, group);
    let first = group
        .events
        .iter()
        .flat_map(|e| playing.heard(e))
        .reduce(f64::min)
        .ok_or("No hits to play")?;
    let from = (first - 0.1).max(0.);
    let seconds = (480. / song.tempo.tempo_at(time::Seconds(first))).clamp(2., 10.);
    let frames = (seconds * rate as f64).round() as u64;
    let mut pair = vec![];
    for with in [false, true] {
        let engine = crate::start_engine(studio_engine::Config {
            output: studio_engine::Output::Offline,
            rate: time::SampleRate::constant(rate),
            ..Default::default()
        })
        .map_err(|e| e.to_string())?;
        engine.use_media_of(folder);
        let mut actions = copy.building_actions();
        if with {
            actions.extend(plan.actions.iter().filter_map(|a| a.project()));
        }
        engine.project.execute_all(actions).map_err(|e| format!("{e:?}"))?;
        for command in [
            TransportAction::SetMetronome { on: false },
            TransportAction::Seek { seconds: from },
            TransportAction::Play,
        ] {
            engine.transport.execute(command).map_err(|e| format!("{e:?}"))?;
        }
        let bytes = engine.render_wav(frames).map_err(|e| e.to_string())?;
        let mut reader = hound::WavReader::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
        let data = reader.samples::<f32>().collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
        for (i, frame) in data.chunks_exact(2).enumerate() {
            let fade = (i.min(frames as usize - 1 - i) as f32 / 128.).min(1.);
            pair.push([frame[0] * fade, frame[1] * fade]);
        }
    }
    let peak = pair.iter().flatten().map(|s| s.abs()).fold(0.9, f32::max);
    for s in pair.iter_mut().flatten() {
        *s *= 0.9 / peak;
    }
    Ok(pair)
}

pub(super) fn find(song: &ProjectState) -> Result<Vec<actions::Action>, String> {
    use edit_classes_dsp as classes;
    let mut steps = Vec::new();
    let id = match song.editing.groups() {
        [g] => g.id,
        [] => {
            let preset = classes::presets::drums();
            let id = editing::EditGroupId(1);
            let audio = |t| song.items.on(t).any(|i| i.kind == "audio");
            let mut group = if let Some(folder) = classes::kit::kit_folder(&preset, &song.tracks) {
                classes::kit::group_of_folder(id, preset, &song.tracks, folder, &audio)
            } else {
                let mut g = EditGroup::new(id, "Drums", preset);
                for t in song.tracks.all() {
                    if audio(t.id)
                        && let Some(c) = classes::class_of_any_token(&g.preset, &t.name)
                            .or_else(|| classes::class_of_name(&g.preset, &t.name))
                            .filter(|c| c.detects)
                    {
                        g.tracks.push(editing::GroupTrack::new(t.id, [c.label.clone()]));
                    }
                }
                g
            };
            group.tracks.retain(|t| audio(t.track));
            if !group.tracks.iter().any(|t| !t.classes.is_empty()) {
                return Err("Assign the close mics to a drum group first.".into());
            }
            steps.push(editing::EditingAction::AddEditGroup { group }.into());
            id
        }
        _ => return Err("Choose the drum group in the audio editor first.".into()),
    };
    steps.push(actions::Action::Edit(editing::EditRequest::Detect {
        group: id,
        span: None,
        classes: vec![],
        all_takes: false,
        settings: Default::default(),
    }));
    Ok(steps)
}

#[test]
fn kit_on_hits_offers_detection_before_there_are_any_markers() {
    let track = TrackId(1);
    let song = ProjectState::from_parts(
        [Track::new(track, "Kick In")],
        [audio_item::AudioItem::new("kick.wav").item(item::ItemId(1), track, 0., 2.)],
    );
    let steps = find(&song).unwrap();
    assert!(matches!(
        steps.as_slice(),
        [
            actions::Action::Editing(editing::EditingAction::AddEditGroup { .. }),
            actions::Action::Edit(editing::EditRequest::Detect { .. })
        ]
    ));
}
