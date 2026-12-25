//! `keyflow` on a computer: the chart app in a window.
//!
//! ```text
//! keyflow [<chart.kf | folder>…]
//! ```
//!
//! Each argument is a chart, or a folder whose `.kf` charts Home lists; the
//! first chart named opens. Edits are written back to the chart's file as
//! they're made. With none named, `KEYFLOW_CHARTS` (paths, `:` between, as
//! `just keyflow-dev` gives them under dx). Still none (the app's icon
//! pressed): the charts in `<Documents>/Keyflow`, made when it isn't there,
//! where New chart and Import keep theirs. `KEYFLOW_CONTROL` names the window's control socket
//! (`shot <path.png>`) and its command socket, else `keyflow-<pid>`.
//!
//! ```text
//! keyflow do <command…>
//! ```
//!
//! An agent's command to the running window (`do <action>`, `key <name>`,
//! `actions`, `state`, `text`: `keyflow_pages::remote`).

use crate::remote;
use crate::saver::Saver;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use dioxus::prelude::*;
use keyflow_pages::chart::OpenChart;
use keyflow_pages::handout::HandsOut;
use keyflow_pages::playback::Player;
use keyflow_pages::state::Entry;
use keyflow_pages::supply::{Saving, Supply};
use keyflow_pages::window::KeyflowWindow;

/// The desktop's `main`.
pub fn main() -> ExitCode {
    #[cfg(feature = "phone")]
    crate::phone::prepare();
    // First, so everything after it is traced.
    let _telemetry = match telemetry::setup::init(env!("CARGO_PKG_NAME")) {
        Ok(telemetry) => telemetry,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::FAILURE;
        }
    };
    #[cfg(feature = "phone")]
    crate::phone::started(_telemetry.exporting(), || _telemetry.flush());
    let words: Vec<String> = std::env::args().skip(1).collect();
    if words.first().is_some_and(|first| first == "do") {
        return remote::send(&words[1..]);
    }
    let mut asked: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if asked.is_empty()
        && let Some(charts) = std::env::var_os("KEYFLOW_CHARTS")
    {
        asked = std::env::split_paths(&charts).collect();
    }
    let home = asked.is_empty().then(home_folder).flatten();
    asked.extend(home.clone());
    let (library, open) = library(&asked);
    // iOS looks the scene delegate up by Info.plist's name.
    #[cfg(target_os = "ios")]
    crate::phone::ios::register();
    let control = std::env::var("KEYFLOW_CONTROL").unwrap_or_else(|_| format!("keyflow-{}", std::process::id()));
    *LAUNCH.lock().expect("main sets it before the window opens") = Some((library, open, control.clone(), home));
    tracing::info!(keyflow.control = %app_shell_native::shot::socket_path(&control).display(), "keyflow: window");
    let config = app_shell_native::Config {
        title: "Keyflow".into(),
        size: (1440.0, 900.0),
        app_id: Some("app.fasttrackstudio.keyflow".into()),
        control: Some(control),
        top_bar: app_frame_strip(),
        lights_left: 7.0,
        // A phone's window has no buttons of its own to draw.
        system_decorations: cfg!(target_os = "ios"),
        ..app_shell_native::Config::default()
    };
    app_shell_native::launch(window, popout, config);
    // The last edits are still being written.
    if !SAVER.finish(std::time::Duration::from_secs(20)) {
        tracing::warn!("keyflow: closed with a chart still being written");
    }
    ExitCode::SUCCESS
}

/// The title strip's height: the family's (a Mac's own title bar).
fn app_frame_strip() -> f64 {
    28.0
}

/// What the window opens with: the library, the chart to open, its control
/// name, and the app's own folder when nothing was named.
type Launch = (Vec<Entry>, Option<Entry>, String, Option<PathBuf>);

/// What `main` hands the window app-shell builds (its root takes no
/// arguments). A plain static, not a thread-local: dx's hot-patches link
/// this binary's code as a shared object, where a thread-local can't be
/// reached (`R_X86_64_TPOFF32`).
// layout:allow(static) the files saved, for every chart open: written one at a time, never an older over a newer
pub static SAVER: Saver = Saver::new();
// layout:allow(static) the library and the chart to open, handed from `main` to the window, taken once
static LAUNCH: std::sync::Mutex<Option<Launch>> = std::sync::Mutex::new(None);

/// Where charts are kept when none are named: a phone's app has its own
/// Documents, a computer's [`own_folder`].
fn home_folder() -> Option<PathBuf> {
    #[cfg(feature = "phone")]
    return Some(crate::phone::charts());
    #[cfg(not(feature = "phone"))]
    own_folder(dirs::document_dir(), dirs::home_dir())
}

/// The folder of charts Keyflow keeps when it's opened with nothing named:
/// `Keyflow` in the Documents folder (`Documents` in the home folder where
/// the desktop names none), made when it isn't there. None: it can't be had,
/// said in the log.
#[cfg_attr(feature = "phone", allow(dead_code))]
fn own_folder(documents: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    let folder = documents.or_else(|| home.map(|home| home.join("Documents")))?.join("Keyflow");
    match std::fs::create_dir_all(&folder) {
        Ok(()) => Some(folder),
        Err(why) => {
            tracing::warn!(keyflow.path = %folder.display(), %why, "keyflow: no folder for charts");
            None
        }
    }
}

/// The charts `asked` names: each file, and each folder's `.kf` files in
/// name order. The first file named is the one to open.
fn library(asked: &[PathBuf]) -> (Vec<Entry>, Option<Entry>) {
    let mut library = Vec::new();
    let mut open = None;
    for path in asked {
        if path.is_dir() {
            let mut charts: Vec<PathBuf> = std::fs::read_dir(path)
                .into_iter()
                .flatten()
                .filter_map(|entry| entry.ok().map(|entry| entry.path()))
                .flat_map(|path| {
                    // A song's folder: its session, `<song>/<song>.session`.
                    let session = path.file_name().map(|name| path.join(name).with_extension("session"));
                    match session {
                        Some(session) if path.is_dir() && session.is_file() => vec![session],
                        _ => vec![path],
                    }
                })
                .filter(|path| path.extension().is_some_and(|ext| ext == "kf" || ext == "session"))
                .collect();
            charts.sort();
            library.extend(charts.iter().filter_map(|chart| entry(chart)));
        } else if let Some(chart) = entry(path) {
            open.get_or_insert_with(|| chart.clone());
            library.push(chart);
        }
    }
    // A chart named and in a folder named: once.
    let mut seen = std::collections::HashSet::new();
    library.retain(|entry: &Entry| seen.insert(std::fs::canonicalize(&entry.from).unwrap_or_else(|_| PathBuf::from(&entry.from))));
    (library, open)
}

/// The song in `path`'s session, `text`, with the light show it names.
pub fn song(path: &Path, text: &str) -> Result<project::ProjectState, String> {
    let (show, whole) = session_text::light_show::whole(path, text).map_err(|why| why.to_string())?;
    let folder = path.parent().unwrap_or(Path::new("."));
    // Shared or saved without it, the song would lose its lighting.
    if let Some(show) = show.filter(|show| !session_text::light_show::file(folder, show).exists()) {
        return Err(format!("its light show {show} isn't there"));
    }
    session_text::from_text(&whole).map_err(|why| why.to_string())
}

/// The text `entry` was read from.
fn read_text(entry: &Entry) -> String {
    match &entry.song {
        Some(song) => session_text::to_text(song),
        None => entry.text.clone(),
    }
}

fn entry(path: &Path) -> Option<Entry> {
    let stem = || path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    match std::fs::read_to_string(path) {
        // A session: its song, and the chart it has (none: not a chart).
        Ok(text) if path.extension().is_some_and(|ext| ext == "session") => match song(path, &text) {
            Ok(song) => {
                let document = session_chart::open(&song)?;
                let title = Some(document.header.title.trim().to_owned())
                    .filter(|title| !title.is_empty())
                    .unwrap_or_else(stem);
                Some(Entry {
                    title,
                    from: path.display().to_string(),
                    text: session_chart::text_of(&song, &document),
                    song: Some(Box::new(song)),
                    snippet: false,
                    unread: false,
                })
            }
            Err(why) => {
                tracing::warn!(keyflow.path = %path.display(), %why, "keyflow: a session that doesn't read");
                None
            }
        },
        Ok(text) => Some(Entry {
            title: title_of(&text).unwrap_or_else(|| called(&stem())),
            from: path.display().to_string(),
            text,
            song: None,
            // `<name>.snippet.kf`: a few bars kept to drop into charts.
            snippet: path.file_name().is_some_and(|name| name.to_string_lossy().ends_with(".snippet.kf")),
            unread: false,
        }),
        Err(why) => {
            tracing::warn!(keyflow.path = %path.display(), %why, "keyflow: a chart that doesn't read");
            None
        }
    }
}

/// What a chart nobody has named is called, by its file's name: `untitled-2`
/// is `Untitled 2`, as the window that made it says.
fn called(stem: &str) -> String {
    let spaced = stem.replacen("untitled", keyflow_pages::naming::UNNAMED, 1).replace('-', " ");
    if keyflow_pages::naming::is_unnamed(&spaced) {
        spaced
    } else {
        stem.to_owned()
    }
}

/// A chart's title: its first line, before the artist (` - `) and a subtitle (` (`);
/// none where nobody has named it.
fn title_of(text: &str) -> Option<String> {
    keyflow_pages::naming::title_in(text)?;
    let first = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with(';') && !line.starts_with("---"))?;
    let title = first.split(" - ").next()?.split(" (").next()?.trim();
    (!title.is_empty()).then(|| title.to_owned())
}

/// The main window: Keyflow's, saving each edit to the chart's file.
fn window() -> Element {
    let (library, open, control, folder) = use_hook(|| {
        LAUNCH
            .lock()
            .expect("no one holds it while the window opens")
            .take()
            .unwrap_or_default()
    });
    // An agent's commands, run on the window's state once it's there.
    let mut state = use_signal(|| None::<keyflow_pages::state::Keyflow>);
    let commands = use_coroutine(move |mut asked: UnboundedReceiver<remote::Asked>| async move {
        use futures_util::StreamExt;
        while let Some(remote::Asked { line, reply }) = asked.next().await {
            let answer = match *state.peek() {
                Some(keyflow) => keyflow.command(&line),
                None => Err("the window isn't ready".to_owned()),
            };
            // A caller gone before its answer: nothing to tell.
            let _ = reply.send(answer);
        }
    });
    use_hook(move || remote::serve(&control, commands.tx()));
    // Made once: the window keeps the handler it's given, so one made at
    // every render would be gone by the next edit.
    let opened_from = use_hook(|| std::rc::Rc::new(library.clone()));
    let saved = use_callback(move |chart: OpenChart| {
        // A session's chart saves the song, its typed chart in it; a chart
        // alone, its text. Written off the window's thread: a whole
        // session is a big file.
        tracing::info!(keyflow.path = %chart.from, keyflow.revision = chart.revision, keyflow.song = chart.song.is_some(), "keyflow: saving");
        if chart.from.is_empty() {
            return;
        }
        // A chart alone left with no text is never written over its file.
        if chart.song.is_none() && chart.text.trim().is_empty() {
            tracing::warn!(keyflow.path = %chart.from, "keyflow: an empty chart isn't saved");
            return;
        }
        let (ticket, begun) = (SAVER.ticket(), SAVER.begin());
        let (tell, told) = futures_channel::oneshot::channel();
        let read = opened_from.iter().find(|entry| entry.from == chart.from).cloned();
        std::thread::spawn(move || {
            let _begun = begun;
            let text = || match &chart.song {
                Some(song) => session_text::to_text(song),
                None => chart.text.clone(),
            };
            let read = || read.map(|entry| read_text(&entry));
            let wrote = SAVER.write(ticket, Path::new(&chart.from), read, text);
            match &wrote {
                Ok(true) => tracing::info!(keyflow.path = %chart.from, keyflow.revision = chart.revision, "keyflow: saved"),
                Ok(false) => {}
                Err(why) => tracing::warn!(keyflow.path = %chart.from, %why, "keyflow: the chart wasn't saved"),
            }
            // A window gone since: nothing to tell.
            let _ = tell.send(wrote.map_err(|why| why.to_string()));
        });
        // Said on the page until a save gets through: the change is only here.
        dioxus::core::spawn_forever(async move {
            let Some(mut saving) = state.peek().as_ref().map(|keyflow| keyflow.saving) else {
                return;
            };
            match told.await {
                Ok(Err(why)) => saving.set(Saving::Failed(why)),
                Ok(Ok(true)) if matches!(*saving.peek(), Saving::Failed(_)) => saving.set(Saving::Saved),
                _ => {}
            }
        });
    });
    // The engine on the sound card: opened once, with the window.
    let engine = use_hook(|| std::rc::Rc::new(crate::player::EnginePlayer::open(keyflow_desktop_assembly::piano_pack())));
    let player = use_hook(|| Player(engine.clone()));
    // Each chart's shared document, as it's opened: hosted here, or joined
    // when Session or another Keyflow has it open.
    let opener = use_hook(|| {
        let person = keyflow_desktop_assembly::live::Person::here();
        keyflow_pages::state::Opener(std::rc::Rc::new(move |entry: &Entry| live(entry, &person)))
    });
    // The setlists every Studio app reads, on Studio's own pages.
    let refused = use_callback(move |why: String| {
        let said = state.peek().as_ref().map(|keyflow| keyflow.said);
        if let Some(mut said) = said {
            said.set(Some(why));
        }
    });
    let folders = use_hook(|| {
        #[cfg(feature = "phone")]
        return crate::sets::Folders::within(&crate::phone::charts());
        #[cfg(not(feature = "phone"))]
        crate::sets::folders(
            &|name| std::env::var(name).ok(),
            dirs::data_dir(),
            dirs::config_dir(),
            dirs::home_dir(),
        )
    });
    let sets = crate::sets::use_setlists(folders, refused);
    #[cfg(feature = "phone")]
    let phone_sets = sets.clone();
    // The person's own marks, in a file beside each chart: read and written off the window's thread.
    let supply = use_hook(move || {
        let who = keyflow_desktop_assembly::live::Person::here().name;
        let marks = keyflow_pages::supply::MarksKept(std::rc::Rc::new(move |from: &str, mine| {
            let (chart, who) = (PathBuf::from(from), who.clone());
            let (tell, told) = futures_channel::oneshot::channel();
            std::thread::spawn(move || tell.send(crate::marks::keep(&chart, &who, &mine)));
            Box::pin(async move { told.await.unwrap_or_else(|_| Err("the writing stopped".to_owned())) })
        }));
        #[cfg(not(target_os = "ios"))]
        let hand_out = HandsOut(std::rc::Rc::new(keyflow_desktop_assembly::paper::Files));
        // iOS's share sheet: print it, save it to Files, send it.
        #[cfg(target_os = "ios")]
        let hand_out = HandsOut(std::rc::Rc::new(keyflow_desktop_assembly::paper::Shared(crate::phone::ios::share)));
        Supply {
            marks: Some(marks),
            memory: Some(keyflow_pages::supply::Memory(std::rc::Rc::new(
                keyflow_desktop_assembly::memory::Folder::here(),
            ))),
            folder,
            hand_out: Some(hand_out),
            keyboard: Some(keyflow_desktop_assembly::keyboards()),
            sets,
            // iOS's own picker: Blitz has no file input there.
            #[cfg(target_os = "ios")]
            pick: Some(keyflow_pages::supply::Picker(std::rc::Rc::new(crate::phone::ios::pick))),
            alone: cfg!(target_os = "ios"),
            #[cfg(target_os = "ios")]
            paste_button: Some(keyflow_pages::supply::PasteButton(std::rc::Rc::new(
                crate::phone::ios::paste_button,
            ))),
            ..Default::default()
        }
    });
    // The first-run telemetry notice and Settings, over the window.
    let telemetry = telemetry_view::use_telemetry();
    #[cfg(feature = "phone")]
    let covered = use_phone(state, engine, phone_sets);
    #[cfg(not(feature = "phone"))]
    let covered = 0.0;
    rsx! {
        // The page's own ground, which runs under a phone's status bar and home indicator.
        if cfg!(feature = "phone") {
            style { "html, body {{ background: #0D0E10; }}" }
        }
        // What the visitor sees of the page: all of it, less a phone's keyboard.
        div { style: "position:absolute; top:0; left:0; right:0; bottom:{covered}px; overflow:hidden;",
        KeyflowWindow { title: "Keyflow", library, open, saved, player, opener, supply, ready: move |keyflow| state.set(Some(keyflow)) }
        }
        telemetry_view::SettingsSheet { telemetry }
        // Clear of the status line.
        telemetry_view::TelemetryNotice { telemetry, foot: 38.0 }
    }
}

/// A phone's window: joined to iOS's scene, the files handed to the app
/// opened in it; what its on-screen keyboard covers of its foot, logical px.
#[cfg(feature = "phone")]
fn use_phone(
    state: Signal<Option<keyflow_pages::state::Keyflow>>,
    engine: std::rc::Rc<crate::player::EnginePlayer>,
    sets: Option<keyflow_pages::setlists::Setlists>,
) -> f64 {
    use futures_util::StreamExt;
    #[cfg(target_os = "ios")]
    {
        let handle = dioxus_native::use_raw_window_handle();
        use_hook(move || {
            if let dioxus_native::winit::raw_window_handle::RawWindowHandle::UiKit(view) = handle {
                crate::phone::ios::window_created(view.ui_view);
            }
        });
    }
    use_future(move || async move {
        let Some(mut arrivals) = crate::phone::arrivals() else { return };
        while let Some(files) = arrivals.next().await {
            // The window hands its state over as it's first drawn.
            let keyflow = loop {
                if let Some(keyflow) = *state.peek() {
                    break keyflow;
                }
                futures_timer::Delay::new(std::time::Duration::from_millis(20)).await;
            };
            let library = keyflow.library.peek().clone();
            let listed: Vec<String> = library.iter().map(|entry| entry.from.clone()).collect();
            let (here, from_outside): (Vec<_>, Vec<_>) = files
                .into_iter()
                .map(|file| (crate::phone::already_here(&file.path, &listed), file))
                .partition(|(here, _)| here.is_some());
            if let Some(entry) = here
                .into_iter()
                .find_map(|(from, _)| library.iter().find(|entry| Some(&entry.from) == from.as_ref()).cloned())
            {
                keyflow.open(&entry);
            }
            keyflow.import_read(from_outside.into_iter().map(|(_, file)| (file.name, file.read)).collect());
        }
    });
    use_future(move || async move {
        let Some(mut pastes) = crate::phone::pastes() else { return };
        while let Some(text) = pastes.next().await {
            let keyflow = *state.peek();
            if let Some(keyflow) = keyflow {
                keyflow.brought(&text);
            }
        }
    });
    use_future(move || {
        let (engine, sets) = (engine.clone(), sets.clone());
        async move {
            let Some(mut fronts) = crate::phone::fronts() else { return };
            while let Some(front) = fronts.next().await {
                engine.front(front);
                // The Files app may have put setlists and projects in meanwhile.
                if let Some(sets) = sets.as_ref().filter(|_| front) {
                    crate::sets::again(sets);
                }
            }
        }
    });
    let mut covered = use_signal(|| 0.0);
    use_future(move || async move {
        let Some(mut keyboards) = crate::phone::keyboards() else { return };
        while let Some(covers) = keyboards.next().await {
            covered.set(covers);
        }
    });
    covered()
}

/// `entry`'s shared document: a song's its song's, a chart alone's its
/// own, made from what was read from its file. None: it couldn't be had
/// (edited here alone, said in the log).
fn live(entry: &Entry, person: &keyflow_desktop_assembly::live::Person) -> Option<keyflow_pages::live::Live> {
    // Between a computer's own programs, over its sockets: an iOS app has no other to share with.
    if entry.from.is_empty() || cfg!(target_os = "ios") {
        return None;
    }
    let path = Path::new(&entry.from);
    let folder = keyflow_desktop_assembly::live::host_folder(path, entry.song.is_some());
    let seed = || match &entry.song {
        Some(song) => session_text::import(&session_text::to_text(song), &project::ProjectState::default()).unwrap_or_default(),
        None if entry.text.trim().is_empty() => Vec::new(),
        None => vec![project::ProjectAction::SongChart(song_chart::SongChartAction::SetChart {
            text: entry.text.clone(),
        })],
    };
    match keyflow_desktop_assembly::live::live_here(path, &folder, seed, person) {
        Ok(live) => Some(live),
        Err(why) => {
            tracing::warn!(keyflow.path = %entry.from, %why, "keyflow: the chart has no shared document");
            None
        }
    }
}

fn popout(_: app_shell::WindowId) -> Element {
    rsx! {}
}

#[cfg(test)]
mod tests {
    use super::{library, own_folder};

    #[test]
    fn opened_with_nothing_named_it_keeps_a_folder_in_documents() {
        let home = tempfile::tempdir().expect("a folder");
        let folder = own_folder(None, Some(home.path().to_path_buf())).expect("made");
        assert_eq!(folder, home.path().join("Documents/Keyflow"));
        assert!(library(std::slice::from_ref(&folder)).0.is_empty(), "nothing in it yet");
        std::fs::write(folder.join("a.kf"), "A Song - Nobody\n").expect("written");
        let (charts, _) = library(std::slice::from_ref(&folder));
        assert_eq!(charts.len(), 1, "what was made there is listed the next time");
        let documents = home.path().join("Papers");
        assert_eq!(own_folder(Some(documents.clone()), None), Some(documents.join("Keyflow")));
        assert_eq!(own_folder(None, None), None);
    }
}
