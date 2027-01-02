//! The master's loudness beside its strip, and the mix against the song's
//! reference: the reference measured once, off the window's thread, then
//! brought to the mix's loudness over the parts of the song the mix was
//! heard in, each time it's switched to.

use dioxus::prelude::*;
use mixer_view_model::loudness::History;
use reference_compare::ReferenceAction;

use crate::screen::Screen;
use window_parts::{Button, Choices, Dialog, Item, Tone, look};

/// How often a measurement still going is looked at.
const LOOK: std::time::Duration = std::time::Duration::from_millis(100);

/// The master's loudness column of the mixer, the song `length` seconds:
/// folded to its edge or not, where it folds (`on_fold`).
#[component]
pub(crate) fn LoudnessHere(
    length: ReadSignal<f64>,
    #[props(default)] folded: bool,
    #[props(default)] on_fold: Option<EventHandler<bool>>,
    /// Where the mastering section's own edits go.
    execute: Callback<mixer_view_model::Edit, Result<(), mixer_view_model::Refusal>>,
) -> Element {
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
    // The mastering section: its effects, and the song with them or without.
    let mut section = use_signal(|| false);
    let mastering = screen.clone();
    let has_mastering = use_memo(move || mastering_section::is_used(&project.read().effects));
    let heard = (screen.mastering)();
    rsx! {
        if overview(){crate::mix_overview::Overview{open:overview}}
        if section() {
            Dialog { title: "Mastering", width: 300, onclose: move |()| section.set(false),
                div { "data-mastering-section": "", style: "width:236px; height:280px; margin:0 auto;",
                    mixer_view::components::rack::MasteringRack { project: project(), execute }
                }
                div { class: "fts-w-note", "After the mix's master, for the finished file: exported when you choose “With mastering”." }
            }
        }
        if browsing(){
            WavePicker{open:browsing,title:"Mix reference",picked:import}
        }
        mixer_view::MasterLoudness {
            painted:true,
            folded,
            on_fold,
            on_history:move|()|master_history.set(true),
            on_overview:move|()|overview.set(true),
            on_snapshots:move|()|snapshots.set(true),
            on_browse:move|()|browsing.set(true),
            mastering: has_mastering().then_some((heard.on, heard.louder_db)),
            on_mastering: move |mastering_on: bool| mastering.run_action(mastering_section::MasteringAction::HearMastering { mastering: mastering_on }.into()),
            on_section: move |()| section.set(true),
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

/// A row that's a file, not somewhere to go.
fn is_file(kind: browser::Kind) -> bool {
    matches!(kind, browser::Kind::Audio | browser::Kind::File)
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
            .filter(move |i| media || !is_file(i.kind) || i.detail == "WAV")
            .collect::<Vec<_>>()
    });
    let up = at().parent().map(std::path::Path::to_path_buf);
    let here = said(&at());
    let title = if media { title } else { format!("{title} · stereo WAV") };
    let insert = use_callback(move |()| {
        if !selected.peek().is_empty() {
            open.set(false);
            crate::insert_media::at_cursor(&screen, selected(), separate(), recorded());
        }
    });
    let mut press = move |path: std::path::PathBuf, folder: bool| {
        error.set(String::new());
        if folder {
            at.set(path);
            return;
        }
        let Some(file) = path.to_str() else {
            error.set("Unsupported file name".into());
            return;
        };
        if media {
            let mut files = selected.write();
            if let Some(i) = files.iter().position(|p| *p == path) {
                files.remove(i);
            } else {
                files.push(path.clone());
            }
            return;
        }
        match stereo_length(file) {
            Ok(_) => {
                open.set(false);
                if let Some(picked) = picked {
                    picked.call(file.to_owned());
                }
            }
            Err(why) => error.set(why),
        }
    };
    let chosen = selected.read().len();
    rsx! {
        crate::dialogs::Escape { close: move |_| open.set(false) }
        Dialog { title, width: 580, over: 12000, onclose: move |()| open.set(false),
            onkey: move |e: KeyboardEvent| if e.key().to_string() == "Enter" { insert.call(()) },
            div { style: "flex:none; display:flex; gap:8px; align-items:center;",
                Button { bar: true, disabled: up.is_none(), title: "The folder this one is in",
                    onpress: move |()| if let Some(parent) = up.clone() { error.set(String::new()); at.set(parent); },
                    "Up"
                }
                div { class: "fts-w-note", title: "{at().display()}", style: "flex:1 1 0; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;", "{here}" }
            }
            // Another folder's list begins at its top.
            for folder in [at()] {
                div { key: "{folder.display()}", class: "fts-w-list well", style: "height:46vh;",
                    if listed.read().is_empty() { div { class: "fts-w-note", style: "padding:8px;", if media { "No sound or image files here" } else { "No sound files here" } } }
                    for entry in listed.read().iter() {
                        {
                            let path = at().join(&entry.name);
                            let folder = !is_file(entry.kind);
                            rsx! {
                                Item { key: "{entry.name}", lit: selected.read().contains(&path), "data-pick": "{entry.name}",
                                    onpress: move |()| press(path.clone(), folder),
                                    span { style: "flex:none; width:14px; height:14px; display:flex; color:{look::SECOND};",
                                        if folder {
                                            svg { width: "14", height: "14", view_box: "0 0 14 14", style: "width:14px;height:14px;",
                                                path { d: "M1.5 3.5a1 1 0 0 1 1-1h2.6l1.4 1.5h5a1 1 0 0 1 1 1v5.5a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1z", fill: "currentColor" }
                                            }
                                        }
                                    }
                                    span { class: "fts-w-item-name", "{entry.name}" }
                                    if !folder { span { class: "fts-w-note", style: "flex:none; font-size:12px;", "{entry.detail}" } }
                                }
                            }
                        }
                    }
                }
            }
            if !error.read().is_empty() { div { class: "fts-w-warn", "{error}" } }
            if media {
                div { class: "fts-w-foot",
                    Choices { mark: "insert-order", names: vec!["In sequence".to_owned(), "One track each".to_owned()], lit: vec![usize::from(separate())], onpick: move |n| separate.set(n == 1) }
                    Choices { mark: "insert-at", names: vec!["At cursor".to_owned(), "At recorded time".to_owned()], lit: vec![usize::from(recorded())], onpick: move |n| recorded.set(n == 1) }
                    div { style: "flex:1 1 0;" }
                    Button { tone: Tone::Main, disabled: chosen == 0, "data-insert-picked": "",
                        onpress: move |()| insert.call(()),
                        if chosen > 1 { "Insert {chosen}" } else { "Insert" }
                    }
                }
            }
        }
    }
}

/// A folder as a person says it: from their home (`~`), and only its end
/// when it's deep.
fn said(folder: &std::path::Path) -> String {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let inside = home.as_deref().and_then(|home| folder.strip_prefix(home).ok());
    let parts: Vec<_> = inside
        .unwrap_or(folder)
        .components()
        .filter(|part| !matches!(part, std::path::Component::RootDir))
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    let start = if inside.is_some() { "~ › " } else { "" };
    match parts.len() {
        0 if inside.is_some() => "~".to_owned(),
        0 => "/".to_owned(),
        n if n > 4 => format!("… › {}", parts[n - 4..].join(" › ")),
        _ => format!("{start}{}", parts.join(" › ")),
    }
}

#[test]
fn a_folder_is_said_by_its_last_names() {
    assert_eq!(said(std::path::Path::new("/")), "/");
    assert_eq!(said(std::path::Path::new("/mnt/songs")), "mnt › songs");
    assert_eq!(said(std::path::Path::new("/a/b/c/d/e/f")), "… › c › d › e › f");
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
