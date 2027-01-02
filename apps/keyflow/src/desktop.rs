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
use keyflow_desktop_assembly::live::{Between, Person};
use keyflow_pages::chart::OpenChart;
use keyflow_pages::handout::HandsOut;
use keyflow_pages::live::{Live, Start};
use keyflow_pages::playback::Player;
use keyflow_pages::state::Entry;
use keyflow_pages::supply::{Saving, Supply};
use keyflow_pages::window::KeyflowWindow;
use project::Project as _;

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
    // Whole: a chart's place says it is this device's, and not the account's.
    let asked: Vec<PathBuf> = asked
        .iter()
        .map(|path| std::path::absolute(path).unwrap_or_else(|_| path.clone()))
        .collect();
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
    keyflow_web_assembly::signing::leaving();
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
pub type Launch = (Vec<Entry>, Option<Entry>, String, Option<PathBuf>);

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
pub fn home_folder() -> Option<PathBuf> {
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

/// The charts `asked` names: each file, and each folder's charts, the last
/// changed first. The first file named is the one to open.
pub fn library(asked: &[PathBuf]) -> (Vec<Entry>, Option<Entry>) {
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
            charts.sort_by_cached_key(|chart| (std::cmp::Reverse(changed(chart)), chart.clone()));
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

/// When the file at `path` was last written; none, which is before any: it can't be told.
fn changed(path: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).and_then(|file| file.modified()).ok()
}

pub fn entry(path: &Path) -> Option<Entry> {
    let stem = || path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    match std::fs::read_to_string(path) {
        // A session: its song, and the chart it has. With none it's played all
        // the same; with one that doesn't read, it's no chart to write over.
        Ok(text) if path.extension().is_some_and(|ext| ext == "session") => match song(path, &text) {
            Ok(song) => {
                let document = session_chart::open(&song);
                let written = song.chart.text.as_ref().is_some_and(|text| !text.trim().is_empty())
                    || chart_editing::chart_item(&song).is_some()
                    || chart_editing::chart_text(&song, chart_editing::UNTITLED).is_some();
                if document.is_none() && written {
                    tracing::warn!(keyflow.path = %path.display(), "keyflow: a session whose chart doesn't read");
                    return None;
                }
                let title = document.as_ref().map(|document| document.header.title.trim().to_owned());
                let title = title.filter(|title| !title.is_empty()).unwrap_or_else(stem);
                Some(Entry {
                    title,
                    from: path.display().to_string(),
                    text: document
                        .map(|document| session_chart::text_of(&song, &document))
                        .unwrap_or_default(),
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

/// The person's account, as the window reaches it.
pub trait Account {
    /// The window is there: the account opened in it, if someone is signed in.
    fn open(&self, keyflow: keyflow_pages::state::Keyflow, sets: keyflow_web_assembly::account::AccountSets);
    /// One of its songs opened, shared with whoever else has it open.
    fn live(&self, entry: &Entry) -> Option<Live>;
    /// One of its songs changed.
    fn changed(&self, chart: OpenChart);
}

/// What the window has of the computer it's on: [`Here::this_computer`], or
/// what a test makes up, so that it is the window itself that is tested.
pub struct Here {
    pub launch: Launch,
    pub engine: std::rc::Rc<crate::player::EnginePlayer>,
    pub person: Person,
    pub between: Between,
    pub account: std::rc::Rc<dyn Account>,
    /// Where the setlists and their songs are; none: there are none.
    pub folders: Option<crate::sets::Folders>,
    pub memory: keyflow_pages::supply::Memory,
    pub hand_out: Option<HandsOut>,
    pub keyboard: Option<keyflow_pages::keyboard_in::MidiKeys>,
}

impl Here {
    fn this_computer() -> Here {
        let launch = LAUNCH.lock().expect("no one holds it while the window opens").take();
        let theirs = crate::signing::recordings().map(|folder| crate::player::Theirs {
            folder,
            bring: Box::new(keyflow_web_assembly::signing::bring),
        });
        #[cfg(feature = "phone")]
        let folders = crate::sets::Folders::within(&crate::phone::charts());
        #[cfg(not(feature = "phone"))]
        let folders = crate::sets::folders(
            &|name| std::env::var(name).ok(),
            dirs::data_dir(),
            dirs::config_dir(),
            dirs::home_dir(),
        );
        #[cfg(not(target_os = "ios"))]
        let hand_out = HandsOut(std::rc::Rc::new(keyflow_desktop_assembly::paper::Files));
        // iOS's share sheet: print it, save it to Files, send it.
        #[cfg(target_os = "ios")]
        let hand_out = HandsOut(std::rc::Rc::new(keyflow_desktop_assembly::paper::Shared(crate::phone::ios::share)));
        Here {
            launch: launch.unwrap_or_default(),
            // On the sound card.
            engine: std::rc::Rc::new(crate::player::EnginePlayer::open(keyflow_desktop_assembly::piano_pack(), theirs)),
            person: Person::here(),
            between: Between::here(),
            account: std::rc::Rc::new(crate::signing::OnDrive),
            folders,
            memory: keyflow_pages::supply::Memory(std::rc::Rc::new(keyflow_desktop_assembly::memory::Folder::here())),
            hand_out: Some(hand_out),
            keyboard: Some(keyflow_desktop_assembly::keyboards()),
        }
    }
}

/// The main window, and over it the first-run telemetry notice and Settings.
fn window() -> Element {
    let here = use_hook(|| std::rc::Rc::new(Here::this_computer()));
    let telemetry = telemetry_view::use_telemetry();
    let page = keyflow(&here);
    rsx! {
        {page}
        telemetry_view::SettingsSheet { telemetry }
        // Clear of the status line.
        telemetry_view::TelemetryNotice { telemetry, foot: 38.0 }
    }
}

/// Keyflow's window on the computer that is `here`, saving each edit to the
/// chart's file. (Hooks: always the same `here`.)
pub fn keyflow(here: &std::rc::Rc<Here>) -> Element {
    let (library, open, control, folder) = here.launch.clone();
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
    let account = here.account.clone();
    let saved = use_callback(move |chart: OpenChart| {
        // A session's chart saves the song, its typed chart in it; a chart
        // alone, its text. Written off the window's thread: a whole
        // session is a big file.
        tracing::info!(keyflow.path = %chart.from, keyflow.revision = chart.revision, keyflow.song = chart.song.is_some(), "keyflow: saving");
        if chart.from.is_empty() {
            return;
        }
        if keyflow_web_assembly::account::is_theirs(&chart.from) {
            return account.changed(chart);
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
    let engine = here.engine.clone();
    let player = use_hook(|| Player(engine.clone()));
    // Each chart's shared document, as it's opened: hosted here, or joined
    // when Session or another Keyflow has it open.
    let opener = use_hook(|| {
        let (person, between, account) = (here.person.clone(), here.between, here.account.clone());
        keyflow_pages::state::Opener(std::rc::Rc::new(move |entry: &Entry, start| {
            // An account's song is shared with the account's devices: it's no file
            // here for another program to.
            if keyflow_web_assembly::account::is_theirs(&entry.from) {
                let shared = account.live(entry);
                return shared.map_or_else(|| live(entry, start, &person, Between::NoOne), Ok);
            }
            live(entry, start, &person, between)
        }))
    });
    // The setlists every Studio app reads, on Studio's own pages.
    let refused = use_callback(move |why: String| {
        let said = state.peek().as_ref().map(|keyflow| keyflow.said);
        if let Some(mut said) = said {
            said.set(Some(why));
        }
    });
    let sets = crate::sets::use_setlists(here.folders.clone(), refused);
    // The account's, beside them once someone is signed in.
    let looked = use_memo(move || state().is_some_and(|keyflow| keyflow.space() == keyflow_pages::actions::SpaceId::Setlists));
    let account_sets = keyflow_web_assembly::account::use_account_sets(looked.into(), refused);
    #[cfg(feature = "phone")]
    let phone_sets = sets.clone();
    // The person's own marks, in a file beside each chart: read and written off the window's thread.
    let supply = use_hook(|| {
        let who = here.person.name.clone();
        let marks = keyflow_pages::supply::MarksKept(std::rc::Rc::new(move |from: &str, mine| {
            let (chart, who) = (PathBuf::from(from), who.clone());
            let (tell, told) = futures_channel::oneshot::channel();
            std::thread::spawn(move || tell.send(crate::marks::keep(&chart, &who, &mine)));
            Box::pin(async move { told.await.unwrap_or_else(|_| Err("the writing stopped".to_owned())) })
        }));
        Supply {
            marks: Some(marks),
            memory: Some(here.memory.clone()),
            folder,
            hand_out: here.hand_out.clone(),
            keyboard: here.keyboard.clone(),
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
    let account = here.account.clone();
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
        KeyflowWindow { title: "Keyflow", library, open, saved, player, opener, supply, ready: move |keyflow| {
            state.set(Some(keyflow));
            account.open(keyflow, account_sets.clone());
        } }
        }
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
                // Behind the others, it may be killed without a word.
                if !front {
                    keyflow_web_assembly::signing::behind();
                }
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

/// `entry`'s document, shared as `between` says: a song's its song's, a
/// chart alone's its own, made from what was read from its file.
///
/// # Errors
///
/// It can't be had, in words: the page says so.
pub fn live(entry: &Entry, start: Start, person: &Person, between: Between) -> Result<Live, String> {
    let seed = || match &entry.song {
        Some(song) => session_text::import(&session_text::to_text(song), &project::ProjectState::default()).map_err(|why| why.to_string()),
        None if entry.text.trim().is_empty() => Ok(Vec::new()),
        None => Ok(vec![project::ProjectAction::SongChart(song_chart::SongChartAction::SetChart {
            text: entry.text.clone(),
        })]),
    };
    let live = keyflow_desktop_assembly::live::document(Path::new(&entry.from), entry.song.is_some(), start, &seed, person, between);
    // What's edited is what's saved: a document that doesn't hold the whole
    // song is no document of it (as on the web).
    let live = live.and_then(|live| match &entry.song {
        Some(song) if between == Between::NoOne && session_text::to_text(&live.project.latest().project) != session_text::to_text(song) => {
            Err("its document doesn't hold the whole song".to_owned())
        }
        _ => Ok(live),
    });
    if let Err(why) = &live {
        tracing::warn!(keyflow.path = %entry.from, %why, "keyflow: the chart has no document");
    }
    live
}

fn popout(_: app_shell::WindowId) -> Element {
    rsx! {}
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::path::Path;
    use std::rc::Rc;

    use dioxus::prelude::*;
    use keyflow_desktop_assembly::live::{Between, Person};
    use keyflow_pages::actions::Action;
    use keyflow_pages::chart::OpenChart;
    use keyflow_pages::state::{Entry, Keyflow, Opener};
    use keyflow_pages::supply::Supply;

    use super::{library, live, own_folder};

    /// `body` with the state of a window whose charts are `folder`'s, each
    /// change written to its file, its documents shared as `between` says.
    fn in_a_window(folder: &Path, between: Between, body: impl FnOnce(Keyflow) + 'static) {
        type Body = Rc<Cell<Option<Box<dyn FnOnce(Keyflow)>>>>;
        #[derive(Clone)]
        struct Given(std::path::PathBuf, Between, Body, Rc<Cell<bool>>);
        fn root(given: Given) -> Element {
            use_hook(|| {
                let person = Person { name: "Ann".into() };
                let between = given.1;
                let opener = Opener(Rc::new(move |entry: &Entry, start| live(entry, start, &person, between)));
                let saved = EventHandler::new(|chart: OpenChart| std::fs::write(&chart.from, &chart.text).expect("written"));
                let supply = Supply {
                    folder: Some(given.0.clone()),
                    ..Supply::default()
                };
                let (charts, _) = library(std::slice::from_ref(&given.0));
                let keyflow = Keyflow::new(charts, None, Some(saved), None, Some(opener), Some(supply));
                (given.2.take().expect("run once"))(keyflow);
                given.3.set(true);
            });
            rsx! {}
        }
        let done = Rc::new(Cell::new(false));
        let body: Body = Rc::new(Cell::new(Some(Box::new(body))));
        VirtualDom::new_with_props(root, Given(folder.to_owned(), between, body, done.clone())).rebuild_in_place();
        assert!(done.get(), "it ran to its end");
    }

    /// The first `was` in the chart's text typed over with `now`, one step.
    fn types(keyflow: Keyflow, was: &str, now: &str) {
        let mut editor = keyflow.editor;
        let text = keyflow.chart.peek().text.replacen(was, now, 1);
        // The editor the window has, on the new text.
        editor.with_mut(|editor| editor.doc = text.as_str().into());
        keyflow.flush_typed();
        keyflow.stop_typing();
    }

    fn text(keyflow: Keyflow) -> String {
        keyflow.chart.peek().text.clone()
    }

    /// Every step of a chart's life on one document, undone and done again.
    fn a_new_charts_life(between: Between) {
        let dir = tempfile::tempdir().expect("a folder");
        let folder = dir.path().to_owned();
        in_a_window(dir.path(), between, move |keyflow| {
            let run = |action: Action| {
                keyflow.run(action);
                keyflow.said.peek().clone()
            };
            // The Chart tab with no chart open is a new one, with its document.
            assert_eq!(run(Action::Space(keyflow_pages::actions::SpaceId::Chart)), None);
            let document = keyflow.live.peek().clone().expect("before anything is entered");
            assert_eq!(keyflow.document_note(), None);
            let first = folder.join("untitled.kf");
            assert!(!first.exists(), "and before there is a file");
            let began = text(keyflow);
            assert!(run(Action::Undo).is_some(), "nothing to undo yet");
            assert_eq!(text(keyflow), began);

            // Someone's file is there by the time it's entered in: it goes to the next name.
            std::fs::write(&first, "Theirs\n#C 4/4\n\nVS 1\nF\n").expect("written");
            types(keyflow, "r1", "G");
            let kept = folder.join("untitled-2.kf");
            assert_eq!(keyflow.chart.peek().from, kept.display().to_string());
            let entered = text(keyflow);
            assert_eq!(std::fs::read_to_string(&kept).expect("saved"), entered);
            assert_eq!(run(Action::Undo), None);
            assert_eq!(text(keyflow), began);
            assert_eq!(run(Action::Redo), None);
            assert_eq!(text(keyflow), entered);

            // Named, and undone past the name.
            types(keyflow, "#C", "Paper Boats\n#C");
            let named = text(keyflow);
            assert!(named.starts_with("Paper Boats"), "{named}");
            for was in [&entered, &began] {
                assert_eq!(run(Action::Undo), None);
                assert_eq!(&text(keyflow), was);
            }
            for now in [&entered, &named] {
                assert_eq!(run(Action::Redo), None);
                assert_eq!(&text(keyflow), now);
            }
            assert_eq!(std::fs::read_to_string(&kept).expect("saved"), named);
            assert!(keyflow.live.peek().as_ref() == Some(&document), "one document all along");

            // Their chart, where ours began: its own, not ours.
            let (charts, _) = library(std::slice::from_ref(&folder));
            let open = |path: &Path| {
                let entry = charts.iter().find(|entry| Path::new(&entry.from) == path).expect("listed");
                keyflow.open(entry);
            };
            open(&first);
            assert!(text(keyflow).starts_with("Theirs"));
            assert!(keyflow.live.peek().as_ref().is_some_and(|theirs| *theirs != document));

            // Ours closed and opened again from its file: edited, undone and done again.
            open(&kept);
            assert!(keyflow.live.peek().as_ref() == Some(&document), "shown again, with its history");
            assert_eq!(run(Action::CloseTab), None);
            drop(document);
            open(&kept);
            assert_eq!((text(keyflow), keyflow.document_note()), (named.clone(), None));
            types(keyflow, "r1", "Em");
            let again = text(keyflow);
            assert_eq!(run(Action::Undo), None);
            assert_eq!(text(keyflow), named);
            assert_eq!(run(Action::Redo), None);
            assert_eq!(text(keyflow), again);
            assert_eq!(std::fs::read_to_string(&kept).expect("saved"), again);
        });
    }

    #[test]
    fn a_session_with_no_chart_is_a_song_here_too_and_plays() {
        let charts = tempfile::tempdir().expect("a folder");
        let folder = charts.path().join("Tide");
        std::fs::create_dir_all(&folder).expect("made");
        let recording = audio_item::AudioItem::new("Media/drums.wav");
        let actions = [
            track::TrackAction::AddTrack {
                track: track::Track::new(track::TrackId(1), "Drums"),
            }
            .into(),
            item::ItemAction::AddItem {
                item: recording.item(item::ItemId(1), track::TrackId(1), 0.0, 4.0),
            }
            .into(),
        ];
        let song = project::ProjectState::default().apply_all(&actions).expect("a song");
        let text = session_text::to_text(&song);
        std::fs::write(folder.join("Tide.session"), &text).expect("written");
        let (entries, _) = library(&[charts.path().to_owned()]);
        let [entry] = entries.as_slice() else {
            panic!("{} songs", entries.len())
        };
        assert_eq!((entry.title.as_str(), entry.text.as_str()), ("Tide", ""));
        let opened = OpenChart {
            from: entry.from.clone(),
            ..OpenChart::of_song("Tide", entry.song.as_deref().expect("its song").clone())
        };
        let heard = keyflow_pages::playback::heard(&opened).expect("it plays");
        assert_eq!((heard.ends, heard.folder), (4.0, folder.clone()));
        let kept = std::fs::read_to_string(folder.join("Tide.session")).expect("read");
        assert_eq!(kept, text, "opening it changes nothing");

        // One whose chart doesn't read isn't shown empty: an edit would take its place.
        let mut data = song.items.all()[0].data.clone();
        data.insert("role".to_owned(), item::KindValue::Text("chart".to_owned()));
        let broken = item::ItemAction::SetItemData { id: item::ItemId(1), data };
        let unread = song.apply_all(&[broken.into()]).expect("marked a chart");
        assert!(chart_editing::chart_item(&unread).is_some());
        assert!(session_chart::open(&unread).is_none());
        std::fs::write(folder.join("Tide.session"), session_text::to_text(&unread)).expect("written");
        assert!(library(&[charts.path().to_owned()]).0.is_empty());
    }

    #[test]
    fn a_new_chart_is_one_document_all_its_life_on_a_computer() {
        a_new_charts_life(Between::Programs);
    }

    #[test]
    fn a_new_chart_is_one_document_all_its_life_on_an_iphone() {
        a_new_charts_life(Between::NoOne);
    }

    #[test]
    fn after_a_restart_the_chart_changed_last_is_first() {
        let folder = tempfile::tempdir().expect("a folder");
        let day = |n: u64| std::time::UNIX_EPOCH + std::time::Duration::from_secs(n * 86_400);
        for (name, title, changed) in [
            ("a.kf", "Oldest", 1),
            ("untitled-9.kf", "Just made", 3),
            ("c.kf", "Also then", 2),
            ("b.kf", "Then", 2),
        ] {
            let path = folder.path().join(name);
            std::fs::write(&path, format!("{title} - Nobody\n")).expect("written");
            let file = std::fs::File::options().write(true).open(&path).expect("there");
            file.set_modified(day(changed)).expect("dated");
        }
        let listed = || -> Vec<String> {
            let (charts, _) = library(&[folder.path().to_path_buf()]);
            charts.into_iter().map(|chart| chart.title).collect()
        };
        assert_eq!(
            listed(),
            ["Just made", "Then", "Also then", "Oldest"],
            "by name where they're as old"
        );
        std::fs::write(folder.path().join("a.kf"), "Oldest - Nobody\n").expect("written");
        assert_eq!(listed()[0], "Oldest", "changed again");
    }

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
