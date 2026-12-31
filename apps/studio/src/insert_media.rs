//! File preparation happens off the window thread. Allocate IDs from the current
//! document only when every file is ready, then submit one project edit.
use jobs::Jobs as _;
use media::MediaStore;
pub(crate) mod preview;
use crate::screen::Screen;
use dioxus::prelude::*;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};
use track::TrackId;

#[derive(Clone, Copy)]
struct Target {
    track: Option<TrackId>,
    lane: Option<comping::LaneId>,
    seconds: f64,
    separate: bool,
    recorded: bool,
}
enum Content {
    Audio {
        seconds: f64,
        recorded: Option<f64>,
        /// What it says of its own tempo and key.
        info: loop_info::LoopInfo,
    },
    Midi(midi_item::MidiItem),
    Image(image_item::ImageInfo),
}
struct Prepared {
    file: String,
    content: Content,
}

fn edits(project: &project::ProjectState, files: Vec<Prepared>, mut target: Target) -> Result<Vec<project::ProjectAction>, String> {
    let mut track_id = project.tracks.all().iter().map(|t| t.id.0).max().unwrap_or_default();
    let mut item_id = project.items.all().iter().map(|i| i.id.0).max().unwrap_or_default();
    let mut actions = Vec::new();
    for file in files {
        let track = if let Some(id) = target.track {
            id
        } else {
            track_id = track_id.checked_add(1).ok_or("No free track ID")?;
            let id = TrackId(track_id);
            let name = Path::new(&file.file).file_stem().and_then(|s| s.to_str()).unwrap_or("Media");
            actions.push(
                track::TrackAction::AddTrack {
                    track: track::Track::new(id, name),
                }
                .into(),
            );
            id
        };
        item_id = item_id.checked_add(1).ok_or("No free item ID")?;
        let id = item::ItemId(item_id);
        let start = target.seconds;
        let mut clip = match file.content {
            Content::Audio { seconds, recorded, info } => {
                let start = if target.recorded {
                    recorded.ok_or("No BWF time reference")?
                } else {
                    start
                };
                let mut clip = audio_item::AudioItem::new(&file.file).item(id, track, start, seconds);
                if !target.recorded {
                    fitted(&mut clip, &info, project);
                }
                clip
            }
            Content::Midi(content) => {
                if target.recorded {
                    return Err("MIDI has no BWF time reference".into());
                }
                let beat = project.tempo.beats_at(time::Seconds(start)).0;
                let end = project
                    .tempo
                    .seconds_at(time::Beats(
                        beat + content.end().max(1) as f64 / midi_item::TICKS_PER_QUARTER as f64,
                    ))
                    .0;
                content.item(id, track, start, end - start)
            }
            Content::Image(info) => {
                if target.recorded {
                    return Err("An image has no BWF time reference".into());
                }
                let image = image_item::ImageItem {
                    info: Some(info),
                    ..image_item::ImageItem::new(&file.file)
                };
                image.item(id, track, start, info.length())
            }
        };
        clip.lane = target.lane;
        if target.separate {
            target.track = None;
            target.lane = None;
        } else {
            target.track = Some(track);
            target.seconds = clip.position + clip.length;
        }
        actions.push(item::ItemAction::AddItem { item: clip }.into());
    }
    Ok(actions)
}

/// `clip`, a loop that says its tempo or its key, at the song's own where it
/// starts, as it's heard in the browser; its beats stay on the song's when
/// the tempo is changed.
fn fitted(clip: &mut item::Item, info: &loop_info::LoopInfo, project: &project::ProjectState) {
    let at = clip.position;
    let fit = info.fit(project.tempo.tempo_at(time::Seconds(at)), project.key.key_at(at));
    clip.rate = fit.rate;
    clip.length /= fit.rate;
    clip.pitch = f64::from(fit.semitones);
    if info.bpm.is_some() && !info.one_shot {
        clip.timebase = Some(timebase::Timebase::Beats);
    }
}

fn reference(file: &mut File) -> std::io::Result<Option<u64>> {
    let mut header = [0; 12];
    file.read_exact(&mut header)?;
    if &header[8..] != b"WAVE" {
        return Ok(None);
    }
    let mut chunk = [0; 8];
    while file.read_exact(&mut chunk).is_ok() {
        let size = u32::from_le_bytes(chunk[4..].try_into().unwrap());
        if &chunk[..4] == b"bext" && size >= 346 {
            file.seek(SeekFrom::Current(338))?;
            let mut bytes = [0; 8];
            file.read_exact(&mut bytes)?;
            return Ok(Some(u64::from_le_bytes(bytes)));
        }
        file.seek(SeekFrom::Current(i64::from(size) + i64::from(size % 2)))?;
    }
    Ok(None)
}

/// How long the wave file at the start of `file` plays, from its header
/// alone; none for another kind, or one that doesn't say.
#[cfg(any(feature = "window", test))]
fn wave_seconds(file: &mut (impl Read + Seek)) -> Option<f64> {
    let mut header = [0; 12];
    file.read_exact(&mut header).ok()?;
    if &header[8..] != b"WAVE" {
        return None;
    }
    let (mut chunk, mut rate) = ([0; 8], None);
    loop {
        file.read_exact(&mut chunk).ok()?;
        let size = u32::from_le_bytes(chunk[4..].try_into().ok()?);
        let mut skip = i64::from(size) + i64::from(size % 2);
        match &chunk[..4] {
            b"fmt " if size >= 12 => {
                let mut format = [0; 12];
                file.read_exact(&mut format).ok()?;
                skip -= 12;
                // Bytes a second.
                rate = Some(u32::from_le_bytes(format[8..].try_into().ok()?)).filter(|rate| *rate > 0);
            }
            // RF64 says its size elsewhere.
            b"data" => return Some(f64::from(size) / f64::from(rate?)).filter(|_| size != u32::MAX),
            _ => {}
        }
        file.seek(SeekFrom::Current(skip)).ok()?;
    }
}

/// `files` as the arrangement draws them on their way in.
#[cfg(any(feature = "window", test))]
fn offered(files: &[PathBuf]) -> Vec<timeline_view_model::dropping::Offered> {
    files
        .iter()
        .map(|path| timeline_view_model::dropping::Offered {
            name: path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned(),
            seconds: File::open(path)
                .ok()
                .and_then(|file| wave_seconds(&mut std::io::BufReader::new(file))),
            plays: crate::browse::plays(path),
        })
        .collect()
}

fn prepare_all(engine: &studio_engine::Engine, root: &Path, files: &[PathBuf]) -> Result<Vec<Prepared>, String> {
    files
        .iter()
        .map(|path| prepare(engine, root, path).map_err(|why| format!("{} — {why}", path.display())))
        .collect()
}

fn prepare(engine: &studio_engine::Engine, root: &Path, path: &Path) -> Result<Prepared, String> {
    engine.check_media_folder(root)?;
    if !path.is_file() {
        return Err("Expected a readable file".into());
    }
    let name = path.file_name().and_then(|s| s.to_str()).ok_or("Unsupported file name")?;
    let dir = root.join("Media");
    if !dir.exists() {
        std::fs::create_dir(&dir).map_err(|e| e.to_string())?;
    }
    let mut tmp = tempfile::Builder::new()
        .suffix(&format!(".{}", path.extension().unwrap_or_default().to_string_lossy()))
        .tempfile_in(&dir)
        .map_err(|e| e.to_string())?;
    let mut source = File::open(path).map_err(|e| e.to_string())?;
    let size = source.metadata().map_err(|e| e.to_string())?.len();
    let job = engine.jobs.start(format!("Copying {name}"), size, true);
    let mut copy = || -> Result<u64, String> {
        let mut copied = 0;
        while copied < size {
            if engine.jobs.is_cancelled(job) {
                return Err("Copy cancelled".into());
            }
            let bytes =
                std::io::copy(&mut source.by_ref().take((size - copied).min(4 * 1024 * 1024)), &mut tmp).map_err(|why| why.to_string())?;
            if bytes == 0 {
                break;
            }
            copied += bytes;
            engine.jobs.progress(job, copied, size).map_err(|e| e.to_string())?;
        }
        Ok(copied)
    };
    let result = copy();
    engine.jobs.finish(job);
    let copied = result?;
    if size != copied {
        return Err("File changed during copy".into());
    }
    tmp.as_file().sync_all().map_err(|e| e.to_string())?;
    let content = if midi_file::is_midi(path) {
        Content::Midi(midi_file::read(&std::fs::read(tmp.path()).map_err(|e| e.to_string())?)?)
    } else if image_item::is_image(name) {
        Content::Image(studio_assembly::image_info(tmp.path())?)
    } else {
        let frames = engine
            .media
            .read(media::MediaId(tmp.path().to_str().ok_or("Unsupported file name")?.into()))
            .map_err(|why| why.to_string())?;
        if frames.rate() == 0 || frames.frames() == 0 {
            return Err("Empty audio file".into());
        }
        let rate = f64::from(frames.rate());
        let recorded = reference(&mut File::open(tmp.path()).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?
            .map(|n| n as f64 / rate);
        Content::Audio {
            seconds: frames.frames() as f64 / rate,
            recorded,
            // By the name it was given: the copy's is a passing one.
            info: studio_engine::loop_info_of(path, frames.frames() as f64 / rate),
        }
    };
    engine.check_media_folder(root)?;
    let mut dest = dir.join(name);
    let mut n = 1;
    while dest.try_exists().map_err(|e| e.to_string())? {
        n += 1;
        dest = dir.join(format!("{n}-{name}"));
    }
    tmp.persist_noclobber(&dest).map_err(|e| e.error.to_string())?;
    Ok(Prepared {
        file: format!("Media/{}", dest.file_name().unwrap().to_string_lossy()),
        content,
    })
}

pub(crate) fn at_cursor(screen: &Screen, files: Vec<PathBuf>, separate: bool, recorded: bool) {
    let target = {
        let view = screen.timeline.peek();
        Target {
            track: view.presence.tracks.first().copied(),
            seconds: view.presence.edit_cursor,
            lane: None,
            separate,
            recorded,
        }
    };
    insert(screen, files, target);
}

fn insert(screen: &Screen, files: Vec<PathBuf>, target: Target) {
    let mut refused = screen.refused;
    let Some(hub) = &screen.platform.hub else { return };
    let engine = hub.borrow().engine().clone();
    engine.audition.stop();
    let document = engine.document();
    let (send, recv) = std::sync::mpsc::channel();
    let worker = engine.clone();
    if let Err(e) = std::thread::Builder::new().name("insert-media".into()).spawn(move || {
        let prepared = worker.home_for_media(document).and_then(|root| {
            let files = prepare_all(&worker, &root, &files)?;
            Ok((root, files))
        });
        drop(send.send(prepared));
    }) {
        refused.set(Some(e.to_string()));
        return;
    }
    let screen = screen.clone();
    // The picker unmounts immediately. Finish the edit in the window scope.
    dioxus::core::spawn_forever(async move {
        let result = loop {
            match recv.try_recv() {
                Ok(result) => break result,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break Err("Media copy interrupted".into()),
                Err(std::sync::mpsc::TryRecvError::Empty) => futures_timer::Delay::new(std::time::Duration::from_millis(40)).await,
            }
        };
        let actions = result.and_then(|(root, files)| {
            if engine.document() != document || engine.session_folder().as_ref() != Some(&root) {
                return Err("Song changed during import".into());
            }
            engine.check_media_folder(&root)?;
            edits(&screen.project.peek(), files, target)?
                .into_iter()
                .map(crate::studio::named)
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| "Unsupported media edit".to_owned())
        });
        match actions {
            Ok(actions) => screen.run_actions(actions),
            Err(why) => refused.set(Some(why)),
        }
    });
}

#[component]
pub(crate) fn Picker() -> Element {
    let screen: Screen = use_context();
    let open = screen.insert_media;
    if !open() {
        return rsx! {};
    }
    rsx! {crate::reference::WavePicker{open,title:"Audio, MIDI or image file",media:true}}
}

#[cfg(feature = "window")]
pub(crate) fn use_drops(current: std::rc::Rc<std::cell::RefCell<Option<Screen>>>) {
    use dioxus_native::winit::{
        data_transfer::TypeHint,
        event::{ElementState, WindowEvent as E},
        event_loop::DndAction,
    };
    let window = dioxus_native::use_window();
    let mut request = None;
    let mut files = None;
    let mut position = None;
    let mut dropped = false;
    let mut separate = false;
    // What's on its way in, read once as it sets out.
    let mut coming: Option<Vec<timeline_view_model::dropping::Offered>> = None;
    dioxus_native::use_window_event(move |event, events| {
        let Some(screen) = current.borrow().clone() else { return };
        let show = |coming: &Option<Vec<_>>, point: Option<dioxus_native::winit::dpi::PhysicalPosition<f64>>, apart| {
            use timeline_view_model::dropping::{Dropping, Held};
            let next = coming.clone().zip(point).map(|(files, point)| {
                let at = point.to_logical::<f64>(window.scale_factor());
                Dropping {
                    held: Held::Files { files, apart },
                    at: (at.x, at.y),
                }
            });
            let mut dropping = screen.dropping;
            if *dropping.peek() != next {
                dropping.set(next);
            }
        };
        let show_effect = |name: Option<String>, point: dioxus_native::winit::dpi::PhysicalPosition<f64>| {
            use timeline_view_model::dropping::{Dropping, Held};
            let at = point.to_logical::<f64>(window.scale_factor());
            let mut dropping = screen.dropping;
            dropping.set(name.map(|name| Dropping {
                held: Held::Effect { name },
                at: (at.x, at.y),
            }));
        };
        let release = |files: Vec<PathBuf>, point: dioxus_native::winit::dpi::PhysicalPosition<f64>, separate| {
            let p = point.to_logical::<f64>(window.scale_factor());
            if !files.is_empty()
                && let Some((at, lane)) = screen.driver.media_at(p.x, p.y)
            {
                insert(
                    &screen,
                    files,
                    Target {
                        track: at.track,
                        lane,
                        seconds: at.seconds,
                        separate,
                        recorded: false,
                    },
                );
            }
        };
        match event {
            E::KeyboardInput { event, .. }
                if event.logical_key == dioxus_native::winit::keyboard::Key::Named(dioxus_native::winit::keyboard::NamedKey::Escape) =>
            {
                if let Some(hub) = &screen.platform.hub {
                    hub.borrow().engine().audition.stop();
                }
                screen.held_files.borrow_mut().clear();
                screen.held_effect.take();
                coming = None;
                show(&coming, None, separate);
                screen.held_row.take();
            }
            E::ModifiersChanged(mods) => separate = mods.state().shift_key(),
            E::PointerMoved { position: at, .. } if !screen.held_files.borrow().is_empty() => {
                let files = coming.get_or_insert_with(|| offered(&screen.held_files.borrow())).clone();
                show(&Some(files), Some(*at), separate);
            }
            E::PointerMoved { position: at, .. } if screen.held_effect.borrow().is_some() => {
                let name = screen.held_effect.borrow().clone();
                show_effect(name, *at);
            }
            E::PointerButton {
                position,
                state: ElementState::Released,
                ..
            } => {
                coming = None;
                show(&coming, None, separate);
                if let Some(name) = screen.held_effect.take() {
                    let p = position.to_logical::<f64>(window.scale_factor());
                    drop_effect(&screen, &name, (p.x, p.y));
                }
                release(screen.held_files.take(), *position, separate);
                // A row let go over nothing that takes it: the lanes and the
                // strips hear of it after this.
                let held = screen.held_row.clone();
                dioxus::core::spawn_forever(async move {
                    futures_timer::Delay::new(std::time::Duration::from_millis(50)).await;
                    held.take();
                });
            }
            E::Focused(false) => {
                screen.held_row.take();
                screen.held_files.borrow_mut().clear();
                screen.held_effect.take();
                coming = None;
                show(&coming, None, separate);
            }
            E::DragEntered { id, position: at, .. } => {
                request = None;
                files = None;
                coming = None;
                position = *at;
                dropped = false;
                if events.data_transfer(*id).is_ok_and(|data| data.has_type(&TypeHint::UriList))
                    && events.set_valid_dnd_actions(*id, &[DndAction::Copy]).is_ok()
                {
                    request = events.fetch_data_transfer(*id, &TypeHint::UriList).ok().map(|serial| (*id, serial));
                }
            }
            E::DragPosition { id, position: at, .. } if request.is_some_and(|r| r.0 == *id) => {
                position = Some(*at);
                show(&coming, position, separate);
            }
            E::DragLeft { id } if !dropped && request.is_some_and(|r| r.0 == *id) => {
                request = None;
                coming = None;
                show(&coming, None, separate);
            }
            E::DragDropped { id, .. } if request.is_some_and(|r| r.0 == *id) => dropped = true,
            E::DataTransferReceived { id, serial, value } if request == Some((*id, *serial)) => {
                files = value.try_as_uris().ok().map(|uris| {
                    uris.into_iter()
                        .filter_map(|uri| url::Url::parse(&uri).ok()?.to_file_path().ok())
                        .collect::<Vec<_>>()
                });
                coming = files.as_deref().map(offered);
                show(&coming, position, separate);
            }
            _ => return,
        }
        if dropped
            && files.is_some()
            && let Some(point) = position
        {
            request = None;
            dropped = false;
            coming = None;
            show(&coming, None, separate);
            release(files.take().unwrap(), point, separate);
        }
    });
}

#[cfg(any(feature = "window", test))]
/// Lighting effect `name` let go at a window point: a layer of the lighting
/// item under it, or why not said. Nothing off the arrangement.
pub(crate) fn drop_effect(screen: &Screen, name: &str, (x, y): (f64, f64)) {
    let Some((at, _)) = screen.driver.media_at(x, y) else { return };
    let layer = timeline_view_model::dropping::effect_layer(&screen.project.peek(), name, at);
    match layer {
        Ok(edit) => screen.run(timeline_view_model::Edit::Together(vec![edit])),
        Err(why) => {
            let mut refused = screen.refused;
            refused.set(Some(why.to_string()));
        }
    }
}

#[cfg(test)]
mod tests;

pub(crate) fn requested(
    engine: &studio_engine::Engine,
    song: &project::ProjectState,
    args: &serde_json::Value,
) -> Result<Vec<actions::Action>, String> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Request {
        files: Vec<PathBuf>,
        #[serde(default)]
        seconds: f64,
        track: Option<TrackId>,
        lane: Option<comping::LaneId>,
        #[serde(default)]
        separate: bool,
        #[serde(default)]
        recorded: bool,
    }
    let request: Request = serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
    if request.files.is_empty() || request.files.iter().any(|p| !p.is_absolute()) || request.seconds < 0. {
        return Err("Provide absolute paths and a nonnegative start".into());
    }
    let document = engine.session_document();
    let root = engine.session_folder().ok_or("Save the song first")?;
    let files = prepare_all(engine, &root, &request.files)?;
    if engine.session_document() != document {
        return Err("Song changed during import".into());
    }
    engine.check_media_folder(&root)?;
    let target = Target {
        track: request.track,
        lane: request.lane,
        seconds: request.seconds,
        separate: request.separate,
        recorded: request.recorded,
    };
    edits(song, files, target)?
        .into_iter()
        .map(crate::studio::named)
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| "Unsupported media edit".into())
}
