//! The master's loudness beside its strip, and the mix against the song's
//! reference: the reference measured once, off the window's thread, then
//! brought to the mix's loudness over the parts of the song the mix was
//! heard in, each time it's switched to.

use dioxus::prelude::*;
use mixer_view_model::loudness::History;
use reference_compare::ReferenceAction;

use crate::screen::Screen;

/// How often a measurement still going is looked at.
const LOOK: std::time::Duration = std::time::Duration::from_millis(100);

/// The master's loudness column of the mixer, the song `length` seconds.
#[component]
pub(crate) fn LoudnessHere(length: ReadSignal<f64>) -> Element {
    let screen: Screen = use_context();
    let (project, transport, compared) = (screen.project, screen.transport, screen.compared);
    let playing = use_memo(move || transport.read().playing);
    let mut history = use_signal(History::default);
    // Measured afresh, asked here or anywhere, another song's too.
    let afresh = screen.measured_afresh;
    use_effect(move || {
        let _asked = afresh();
        if !history.peek().is_empty() {
            history.write().clear();
        }
    });
    let track = use_memo(move || compared.read().track);
    // The reference's items and tracks: measured again when they change.
    let reference = use_memo(move || {
        let project = project.read();
        let tracks = reference_compare::tracks(&project, track());
        let items: Vec<item::Item> = project
            .items
            .all()
            .iter()
            .filter(|item| tracks.contains(&item.track))
            .cloned()
            .collect();
        let gains: Vec<(f64, f64)> = tracks
            .iter()
            .map(|id| (reference_compare::faders(&project, *id), project.mixer.strip(*id).trim))
            .collect();
        (!items.is_empty()).then_some((items, gains))
    });
    // Measured once some of the mix has been heard: there's something to match.
    let wanted = use_memo(move || !history.read().is_empty());
    let hub = screen.platform.hub.clone();
    let known = use_resource(move || {
        let (asked, engine) = (
            reference.read().is_some() && wanted(),
            hub.as_ref().map(|hub| hub.borrow().engine().clone()),
        );
        let track = track();
        async move {
            let engine = engine.filter(|_| asked)?;
            let (tell, told) = std::sync::mpsc::channel();
            std::thread::Builder::new()
                .name("reference-loudness".into())
                .spawn(move || drop(tell.send(engine.reference_loudness(track))))
                .ok()?;
            loop {
                match told.try_recv() {
                    Ok(Ok(lufs)) => return Some(History::known(1.0, &lufs)),
                    Ok(Err(why)) => {
                        tracing::warn!(%why, "the reference wasn't measured: it's heard at its own level");
                        return None;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => futures_timer::Delay::new(LOOK).await,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => return None,
                }
            }
        }
    });
    let matching = screen.clone();
    let to_match = use_callback(move |()| {
        let db = known
            .peek()
            .as_ref()
            .and_then(Option::as_ref)
            .and_then(|known| history.peek().to_match(known));
        if let Some(db) = db {
            matching.run_action(ReferenceAction::SetLevel { db }.into());
        }
    });
    // Measured while it's already heard: matched as it's known.
    use_effect(move || {
        if known.read().as_ref().is_some_and(Option::is_some) && compared.peek().on {
            to_match.call(());
        }
    });
    let (resetting, hearing) = (screen.clone(), screen.clone());
    let set = compared();
    let importing = screen.clone();
    let import = move |path: String| {
        let actions = stereo_length(&path)
            .and_then(|len| reference_edits(&project.peek(), &path, len))
            .and_then(|edits| {
                edits
                    .into_iter()
                    .map(crate::studio::named)
                    .collect::<Option<Vec<_>>>()
                    .ok_or_else(|| "Unsupported reference edit".to_owned())
            });
        match actions {
            Ok(actions) => importing.run_actions(actions),
            Err(why) => {
                let mut refused = importing.refused;
                refused.set(Some(why));
            }
        }
    };
    let mut master_history = screen.master_history;
    let mut snapshots = screen.versions;
    let mut overview = use_signal(|| false);
    let mut browsing = use_signal(|| false);
    rsx! {
        if overview(){crate::mix_overview::Overview{open:overview}}
        if browsing(){
            WavePicker{open:browsing,title:"Mix reference",picked:import}
        }
        mixer_view::MasterLoudness {
            painted:true,
            on_history:move|()|master_history.set(true),
            on_overview:move|()|overview.set(true),
            on_snapshots:move|()|snapshots.set(true),
            on_browse:move|()|browsing.set(true),
            levels: screen.levels,
            playhead: screen.playhead,
            playing,
            length,
            history,
            on_reset: move |()| resetting.run_action(mixer::MixerViewAction::ResetLoudness.into()),
            matching_status: if !wanted() {Some("Play mix first".to_string())}
                else if known.pending() {Some("Measuring…".to_string())}
                else if known.read().as_ref().and_then(Option::as_ref).and_then(|k| history.read().to_match(k)).is_none() {Some("Unmatched".to_string())}
                else {None},
            reference: reference.read().is_some().then_some((set.on, set.db)),
            on_reference: move |on: bool| {
                if on && !compared.peek().on {
                    to_match.call(());
                }
                hearing.run_action(ReferenceAction::HearReference { reference: on }.into());
            },
        }
    }
}

/// Both a supplied print and a comparison start at zero.
pub(crate) fn stereo_length(file: &str) -> Result<f64, String> {
    let path = std::path::Path::new(file);
    if !path.is_absolute() || !path.is_file() {
        return Err("Choose an existing WAV".into());
    }
    let reader = audio_files::wave::Reader::open(path).map_err(|e| e.to_string())?;
    let spec = reader.spec();
    if spec.channels != 2 || spec.sample_rate == 0 || reader.duration() == 0 {
        return Err("Use a non-empty stereo WAV".into());
    }
    Ok(reader.duration() as f64 / f64::from(spec.sample_rate))
}

fn reference_edits(song: &project::ProjectState, file: &str, length: f64) -> Result<Vec<project::ProjectAction>, String> {
    let id = track::TrackId(
        song.tracks
            .all()
            .iter()
            .map(|t| t.id.0)
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or("No free track ID")?,
    );
    let item = item::ItemId(
        song.items
            .all()
            .iter()
            .map(|i| i.id.0)
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or("No free item ID")?,
    );
    let name = std::path::Path::new(file)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Reference");
    // Keep it silent even if a different reference is chosen later.
    Ok(vec![
        track::TrackAction::AddTrack {
            track: track::Track::new(id, name),
        }
        .into(),
        mixer::MixerAction::SetMute {
            id: mixer::StripId::Track(id),
            muted: true,
        }
        .into(),
        item::ItemAction::AddItem {
            item: audio_item::AudioItem::new(file).item(item, id, 0., length),
        }
        .into(),
        mixer::MixerAction::SetReference { track: Some(id) }.into(),
    ])
}

#[component]
pub(crate) fn WavePicker(
    mut open: Signal<bool>,
    title: String,
    picked: Option<EventHandler<String>>,
    #[props(default)] media: bool,
) -> Element {
    let screen: Screen = use_context();
    let mut at = use_signal(|| {
        screen
            .platform
            .hub
            .as_ref()
            .and_then(|hub| {
                let hub = hub.borrow();
                hub.session_folder()
                    .or_else(|| hub.engine().imported_from()?.parent().map(std::path::Path::to_path_buf))
            })
            .unwrap_or_else(|| screen.folder_to_start_in())
    });
    let mut selected = use_signal(Vec::<std::path::PathBuf>::new);
    let mut separate = use_signal(|| false);
    let mut recorded = use_signal(|| false);
    let keys = try_use_context::<components::WindowKeys>();
    use_drop(move || {
        if let Some(keys) = keys {
            keys.0.call(())
        }
    });
    let mut error = use_signal(String::new);
    let listed = use_memo(move || {
        crate::browse::folder_items(&at())
            .into_iter()
            .filter(move |i| media || i.kind != browser::Kind::Audio || i.detail == "WAV")
            .collect::<Vec<_>>()
    });
    let up = at().parent().map(std::path::Path::to_path_buf);
    let button = "padding:8px 12px;background:#252933;color:#eee;text-align:left;border-radius:4px;";
    rsx! {
        div{style:"position:fixed;inset:0;z-index:12000;background:#0009;display:grid;place-items:center;color:#eee;font-size:14px;",
            tabindex:"0",onmounted:move|e:MountedEvent|async move{let _=e.set_focus(true).await;},
            onkeydown:move|e|{e.stop_propagation();if e.key()==Key::Named(NamedKey::Escape){open.set(false);}},
            div{style:"display:flex;flex-direction:column;gap:8px;width:560px;max-width:92vw;padding:16px;background:#181a20;border-radius:8px;",
                strong{"{title}" if !media {" · stereo WAV"}}
                div{style:"display:flex;gap:8px;align-items:center;overflow-wrap:anywhere;",
                    if let Some(parent)=up {button{style:"{button} flex:none;",onclick:move |_|{error.set(String::new());at.set(parent.clone());},"Up"}}
                    "{at().display()}"
                }
                div{style:"height:45vh;overflow:auto;display:flex;flex-direction:column;gap:2px;",
                    key:"{at().display()}",
                    if listed.read().is_empty(){"No matching files"}
                    for entry in listed.read().iter(){
                        {
                            let path=at().join(&entry.name);
                            let folder=entry.kind!=browser::Kind::Audio;
                            let mark=if selected.read().contains(&path){"✓ "}else{""};
                            rsx!{button{key:"{entry.name}",style:button,onclick:move |_|{
                                error.set(String::new());
                                if folder {at.set(path.clone());return;}
                                let Some(file)=path.to_str() else {error.set("Unsupported file name".into());return;};
                                if media {
                                    let mut files=selected.write();
                                    if let Some(i)=files.iter().position(|p|p==&path){files.remove(i);}else{files.push(path.clone());}
                                    return;
                                }
                                match stereo_length(file){
                                    Ok(_)=>{open.set(false);if let Some(picked)=picked{picked.call(file.to_owned());}}
                                    Err(why)=>error.set(why)
                                }
                            },if folder{"▸ "}"{mark}{entry.name}"}}
                        }
                    }
                }
                if media {
                    div{style:"display:flex;gap:6px;",
                        button{style:button,onclick:move |_|separate.toggle(),if separate(){"One track each"}else{"In sequence"}}
                        button{style:button,onclick:move |_|recorded.toggle(),if recorded(){"At recorded time"}else{"At edit cursor"}}
                        button{style:"{button} background:#255bbb;",disabled:selected.read().is_empty(),onclick:move |_|{
                            open.set(false);
                            crate::insert_media::at_cursor(&screen,selected(),separate(),recorded());
                        },"Insert ({selected.read().len()})"}
                    }
                }
                span{style:"color:#ffbf88;","{error}"}
                button{style:button,onclick:move |_|open.set(false),"Cancel"}
            }
        }
    }
}

#[test]
fn imported_reference_is_silent_in_the_mix_even_after_deselecting() {
    let song = project::ProjectState::default();
    let edits = reference_edits(&song, "/mix/check.wav", 12.).unwrap();
    let next = song.apply_all(&edits).unwrap();
    let id = next.mixer.reference.unwrap();
    assert_eq!(next.items.all()[0].track, id);
    let next = next.apply(&mixer::MixerAction::SetReference { track: None }.into()).unwrap();
    assert!(next.mixer.strip(id).muted);
}
