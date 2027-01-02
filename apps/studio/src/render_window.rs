//! The Render window over the window (⌘⌥R, File › Render…): the
//! `render-view` window, its presses run as the listening actions an agent
//! would send (`listen.start_render`, `listen.read_render`,
//! `listen.cancel_render`, `listen.export_render_page`), its report read
//! while it renders, and the files it made opened by the system.

use std::path::{Path, PathBuf};

use device_settings::{ExportDefaults, ExportPreset};
use dioxus::prelude::*;
use render::{BounceReport, BounceSongs, ListenAction, RenderId, RenderMix, RenderReport};
use render_view::{Ask, Page, Refused, RenderWindow};

use crate::screen::Screen;

mod album;

/// How often the report is read while it renders: the window's frames.
const READ_MS: u64 = 33;

/// How often a bounce's report is read: a line and a table, not a waveform.
const READ_BOUNCE_MS: u64 = 250;

/// What the window's Render sheet shows: whether it's open, its page, the
/// render it follows and the file picked, and what to do when a render
/// finishes (kept from one opening to the next).
#[derive(Debug, Clone, PartialEq)]
pub struct RenderSheet {
    /// The last of the album page's keys pressed with the focus on the
    /// window, and how many there were.
    pub album_key: (u64, AlbumKey),
    pub open: bool,
    pub page: Page,
    pub id: Option<RenderId>,
    pub selected: usize,
    /// The mixer selection when the strip menu opened, including folder buses.
    pub stems: Option<Vec<track::TrackId>>,
    /// Open on the selected cue alone, tapped after its fader.
    pub cue: bool,
    pub close_when_done: bool,
    pub back_when_done: bool,
    /// Where the last render went, as the form had it: the next one's folder.
    /// None: as Settings says.
    pub folder: Option<String>,
}

/// What a key does on the album page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AlbumKey {
    #[default]
    Play,
    Undo,
    Redo,
}

impl AlbumKey {
    pub(crate) fn of(e: &KeyboardEvent) -> Option<AlbumKey> {
        let held = e.modifiers();
        match e.key() {
            Key::Character(c) if (held.ctrl() || held.meta()) && c.eq_ignore_ascii_case("z") => {
                Some(if held.shift() { AlbumKey::Redo } else { AlbumKey::Undo })
            }
            key => (e.code() == Code::Space || matches!(key.to_string().as_str(), " " | "Space")).then_some(AlbumKey::Play),
        }
    }
}

impl Default for RenderSheet {
    fn default() -> RenderSheet {
        RenderSheet {
            album_key: Default::default(),
            open: false,
            page: Page::Setup,
            id: None,
            selected: 0,
            stems: None,
            cue: false,
            close_when_done: false,
            back_when_done: false,
            folder: None,
        }
    }
}

impl RenderSheet {
    /// Opened on its setup (⌘⌥R): the checkboxes as they were.
    #[must_use]
    pub fn opened(&self) -> RenderSheet {
        RenderSheet {
            open: true,
            stems: None,
            cue: false,
            page: Page::Setup,
            ..self.clone()
        }
    }

    /// After `ask`, given the render it then follows (`started`): open or
    /// closed, the page, the file picked, the checkboxes.
    #[must_use]
    pub fn after(&self, ask: &Ask, started: Option<RenderId>) -> RenderSheet {
        let mut next = self.clone();
        match ask {
            Ask::Album => next.page = Page::Album,
            Ask::Render(request) => {
                if let Some(id) = started {
                    (next.page, next.id, next.selected) = (Page::Status, Some(id), 0);
                    next.folder = Some(request.naming.folder.clone());
                }
            }
            Ask::Bounce(asked) => {
                if started.is_some() {
                    next.page = Page::Bounce;
                    next.folder = Some(asked.folder.clone().unwrap_or_else(|| "Renders".into()));
                }
            }
            Ask::Select(file) => next.selected = *file,
            Ask::Back => next.page = Page::Setup,
            Ask::Close => next.open = false,
            Ask::CloseWhenDone(on) => next.close_when_done = *on,
            Ask::BackWhenDone(on) => next.back_when_done = *on,
            Ask::Open(_) => {
                if started.is_some() || self.page == Page::Setup {
                    (next.page, next.id, next.selected) = (Page::Status, started, 0);
                }
            }
            Ask::Cancel
            | Ask::SavePreset(..)
            | Ask::DeletePreset(_)
            | Ask::ChooseFolder { .. }
            | Ask::ClearSolo
            | Ask::Launch
            | Ask::OpenFolder
            | Ask::MediaExplorer
            | Ask::ExportPage => {}
        }
        next
    }

    /// When the render it follows has just finished: closed, back to the
    /// setup, or as it is, as its checkboxes say.
    #[must_use]
    pub fn finished(&self) -> RenderSheet {
        let mut next = self.clone();
        if self.close_when_done {
            next.open = false;
        } else if self.back_when_done {
            next.page = Page::Setup;
        }
        next
    }
}

/// The stems a stem render makes: the selected tracks, else every track
/// that isn't a folder.
fn stem_tracks(screen: &Screen) -> Vec<track::TrackId> {
    let project = screen.project.peek();
    let selected = screen.studio().borrow().timeline().presence.tracks.clone();
    if !selected.is_empty() {
        return selected;
    }
    let tracks = project.tracks.all();
    tracks
        .iter()
        .filter(|track| !tracks.iter().any(|other| other.parent == Some(track.id)))
        .map(|track| track.id)
        .collect()
}

/// A listening action run as the window runs any: its answer, or why not
/// (said on the window's bottom line).
fn listen(screen: &Screen, action: ListenAction) -> Option<serde_json::Value> {
    match screen.run_request(actions::Action::Listen(action)) {
        Ok(answer) => answer,
        Err(why) => {
            let mut refused = screen.refused;
            refused.set(Some(why.to_string()));
            None
        }
    }
}

/// A render or a bounce asked for from the setup: its report, or why there
/// is none, in the words the setup says beside its button.
fn begin<T: serde::de::DeserializeOwned>(screen: &Screen, action: ListenAction) -> Result<T, String> {
    let mut report = None;
    screen.answered(|screen| report = listen(screen, action).and_then(|answer| serde_json::from_value(answer).ok()))?;
    report.ok_or_else(|| "the render didn't start".into())
}

/// Render `id`'s report, with file `file`'s series.
fn read(screen: &Screen, id: RenderId, file: usize) -> Option<RenderReport> {
    let answer = screen
        .run_request(actions::Action::Listen(ListenAction::ReadRender {
            id: Some(id),
            series: true,
            file: Some(file),
        }))
        .ok()??;
    serde_json::from_value(answer).ok()
}

/// Whether the system plays `path` rather than starting it: a report kept
/// in a song's folder may be someone else's, and name any file.
pub(crate) fn is_played(path: &Path) -> bool {
    let extension = path.extension().map(|extension| extension.to_string_lossy().to_lowercase());
    let is_render = |extension: &str| {
        [
            "wav", "w64", "rf64", "flac", "ogg", "opus", "mp3", "m4a", "aac", "aif", "aiff", "caf", "mp4", "mov", "mkv", "webm",
        ]
        .contains(&extension)
    };
    extension.is_some_and(|extension| is_render(&extension))
}

/// Whether opening the folder `path` starts it (a Mac's app is a folder).
pub(crate) fn is_program(path: &Path) -> bool {
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("app"))
}

/// The latest bounce's report.
fn read_bounce(screen: &Screen) -> Option<BounceReport> {
    let answer = screen
        .run_request(actions::Action::Listen(ListenAction::ReadBounce { id: None, within: None }))
        .ok()??;
    serde_json::from_value(answer).ok()
}

/// `folder` as a person types it: `~` is their `home`.
fn from_home(folder: &str, home: Option<PathBuf>) -> PathBuf {
    let rest = folder.strip_prefix('~').filter(|rest| rest.is_empty() || rest.starts_with('/'));
    match (rest, home) {
        (Some(rest), Some(home)) => home.join(rest.trim_start_matches('/')),
        _ => folder.into(),
    }
}

/// The folder a bounce takes, a whole path: one the form counts from the
/// song's is in there, or beside the songs' folders for a whole set.
fn bounced_to(folder: PathBuf, song: Option<&Path>, songs: &BounceSongs) -> PathBuf {
    let base = match songs {
        BounceSongs::Open => song,
        _ => song.and_then(Path::parent),
    };
    base.map_or_else(|| folder.clone(), |base| base.join(&folder))
}

/// Why nothing was made in `folder`, and whether another is what's needed.
fn refused(why: &str, folder: Option<&Path>) -> Refused {
    Refused {
        why: why.to_owned(),
        elsewhere: folder.is_some_and(|folder| launcher_home::drive::away_for_files(folder).is_some()),
    }
}

/// The folder of the song that's open, once it has one.
fn song_folder(screen: &Screen) -> Option<PathBuf> {
    screen.platform.hub.as_ref().and_then(|hub| hub.borrow().session_folder())
}

/// Whether a set is being played here, whose songs can all be bounced.
fn in_a_set(screen: &Screen) -> bool {
    use setlist::SetPerformer as _;
    let Some(hub) = &screen.platform.hub else { return false };
    // Asked while the hub is at work: as when there's none.
    hub.try_borrow()
        .is_ok_and(|hub| hub.engine().performer().is_some_and(|performer| performer.performance().is_some()))
}

/// `path` opened by the system: its player for a file, its file browser
/// for a folder. Nothing where there's no desktop to open it on.
fn open_with_system(path: &Path) {
    #[cfg(target_os = "macos")]
    let opener = "open";
    #[cfg(target_os = "windows")]
    let opener = "explorer";
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let opener = "xdg-open";
    #[cfg(not(any(target_os = "ios", target_os = "android", target_arch = "wasm32")))]
    if let Err(why) = std::process::Command::new(opener).arg(path).spawn() {
        tracing::warn!(path = %path.display(), %why, "the system couldn't open it");
    }
}

fn past_reports(answer: Option<serde_json::Value>) -> Vec<RenderReport> {
    answer.and_then(|value| serde_json::from_value(value).ok()).unwrap_or_default()
}

fn read_reports(list: impl FnOnce() -> Option<serde_json::Value> + Send + 'static) -> Option<std::sync::mpsc::Receiver<Vec<RenderReport>>> {
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("past renders".into())
        .spawn(move || {
            let _ = tell.send(past_reports(list()));
        })
        .ok()?;
    Some(told)
}

#[test]
fn a_typed_folder_is_from_home_the_songs_or_whole() {
    let home = || Some(PathBuf::from("/home/me"));
    for (typed, path) in [
        ("~/Desktop", "/home/me/Desktop"),
        ("~", "/home/me"),
        ("~mixes", "~mixes"),
        ("Renders", "Renders"),
        ("/mixes", "/mixes"),
    ] {
        assert_eq!(from_home(typed, home()), Path::new(path), "{typed}");
    }
    assert_eq!(from_home("~/Desktop", None), Path::new("~/Desktop"), "no home known");
    let song = Path::new("/songs/One");
    let to = |folder: &str, songs| bounced_to(folder.into(), Some(song), &songs);
    assert_eq!(to("Stems", BounceSongs::Open), Path::new("/songs/One/Stems"));
    assert_eq!(to("Stems", BounceSongs::PlayingSet), Path::new("/songs/Stems"));
    assert_eq!(to("/mixes", BounceSongs::PlayingSet), Path::new("/mixes"));
}

#[test]
fn setup_does_not_wait_for_the_render_folder() {
    let (send, receive) = std::sync::mpsc::channel();
    let window = std::thread::current().id();
    let reports = read_reports(move || {
        assert_ne!(window, std::thread::current().id());
        receive.recv().unwrap()
    })
    .unwrap();
    assert!(matches!(reports.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)));
    send.send(Some(serde_json::json!([]))).unwrap();
    assert!(reports.recv().unwrap().is_empty());
}

/// The Render sheet over the window, while it's open.
#[component]
pub fn RenderHere() -> Element {
    let screen: Screen = use_context();
    let mut sheet = screen.render_sheet;
    let mut report = use_signal(|| None::<RenderReport>);
    // Why the last press on Render made nothing, until the next.
    let mut refusal = use_signal(|| None::<Refused>);
    let listing = screen.clone();
    let mut presets = use_signal(move || presets_of(&listing));
    // While it follows a render, its report read a frame at a time; once
    // it has stopped and the file picked is read, nothing more to read.
    {
        let screen = screen.clone();
        use_future(move || {
            let screen = screen.clone();
            async move {
                loop {
                    futures_timer::Delay::new(std::time::Duration::from_millis(READ_MS)).await;
                    let now = sheet.peek().clone();
                    let (true, Some(id)) = (now.open, now.id) else { continue };
                    let before = report.peek().clone();
                    let settled = before.as_ref().is_some_and(|before| {
                        before.id == id
                            && !before.phase.running()
                            && before
                                .files
                                .get(now.selected)
                                .is_none_or(|file| !file.series.peaks.is_empty() || file.length_s <= 0.0)
                    });
                    if settled {
                        continue;
                    }
                    let Some(fresh) = read(&screen, id, now.selected) else { continue };
                    let stopped = before.as_ref().is_some_and(|before| before.id == id && before.phase.running()) && !fresh.phase.running();
                    report.set(Some(fresh));
                    if stopped {
                        sheet.set(now.finished());
                    }
                }
            }
        });
    }
    // The bounce it follows (the latest), read until it's over.
    let mut bounce = use_signal(|| None::<BounceReport>);
    {
        let screen = screen.clone();
        use_future(move || {
            let screen = screen.clone();
            async move {
                loop {
                    futures_timer::Delay::new(std::time::Duration::from_millis(READ_BOUNCE_MS)).await;
                    let now = sheet.peek().clone();
                    if !now.open || now.page != Page::Bounce || bounce.peek().as_ref().is_some_and(|seen| !seen.running()) {
                        continue;
                    }
                    if let Some(fresh) = read_bounce(&screen) {
                        bounce.set(Some(fresh));
                    }
                }
            }
        });
    }
    // Listing past renders reads the song and the reports beside it.
    // Only ask on entry to Setup, or when another song takes its place.
    let listing = screen.clone();
    let setup = use_memo(move || {
        let now = sheet.read();
        (now.open && now.page == Page::Setup).then(|| {
            let _project = listing.project.read();
            listing.platform.studio.borrow().song()
        })
    });
    let listing = screen.clone();
    let past = use_resource(move || {
        let listing = listing.clone();
        let song = setup();
        async move {
            let song = song?;
            let apart = listing.platform.studio.borrow().apart();
            let action = actions::Action::Listen(ListenAction::ListRenders);
            let reports = if let Some(apart) = apart {
                let told = read_reports(move || apart.run(action).answer.ok().flatten())?;
                loop {
                    match told.try_recv() {
                        Ok(reports) => break reports,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => return None,
                        Err(std::sync::mpsc::TryRecvError::Empty) => {
                            futures_timer::Delay::new(std::time::Duration::from_millis(READ_MS)).await
                        }
                    }
                }
            } else {
                past_reports(listing.run_request(action).ok().flatten())
            };
            Some((song, reports))
        }
    });
    let home = try_use_context::<components::WindowKeys>();
    let mut was_open = use_signal(|| false);
    use_effect(move || {
        let open = sheet.read().open;
        if open != *was_open.peek() {
            was_open.set(open);
            refusal.set(None);
            if !open && let Some(home) = home {
                home.0.call(());
            }
        }
    });
    let now = sheet();
    if !now.open {
        return rsx! {};
    }
    let past = past
        .read()
        .as_ref()
        .and_then(Option::as_ref)
        .filter(|(song, _)| Some(*song) == setup())
        .map(|(_, reports)| reports.clone())
        .unwrap_or_default();
    let tracks = now.stems.clone().unwrap_or_else(|| stem_tracks(&screen));
    // What a master render would have alone.
    let soloed: Vec<String> = {
        let project = screen.project.read();
        let its = project.tracks.all().iter().filter(|track| {
            !matches!(project.mixer.solo_mode, mixer::SoloMode::Pfl | mixer::SoloMode::Afl) && project.mixer.strip(track.id).soloed
        });
        its.map(|track| track.name.clone()).collect()
    };
    // What an export would go without, as things are.
    let without = if now.page == Page::Setup {
        studio_engine::left_out_of_exports(&screen.project.read(), &screen.effects_off.read(), &tracks)
    } else {
        render::LeftOut::default()
    };
    let shown = report();
    let mut start = {
        let screen = screen.clone();
        let shown = shown.clone();
        let now = now.clone();
        move |ask: Ask| {
            let folder_of = |report: &RenderReport, n: usize| report.files.get(n).map(|file| Path::new(&report.folder).join(&file.path));
            let started = match &ask {
                Ask::Render(request) => {
                    let mut request = request.clone();
                    request.naming.folder = from_home(&request.naming.folder, std::env::home_dir()).display().to_string();
                    let mix = RenderMix {
                        request,
                        change: Vec::new(),
                        bypass_signal: false,
                        exact: true,
                        full: false,
                    };
                    let folder = song_folder(&screen).unwrap_or_default().join(&mix.request.naming.folder);
                    let started = begin::<RenderReport>(&screen, ListenAction::StartRender(mix));
                    refusal.set(started.as_ref().err().map(|why| refused(why, Some(&folder))));
                    if let Ok(started) = &started {
                        report.set(Some(started.clone()));
                    }
                    started.ok().map(|report| report.id)
                }
                Ask::Bounce(asked) => {
                    let mut asked = asked.clone();
                    asked.folder = asked.folder.map(|folder| {
                        let folder = from_home(&folder, std::env::home_dir());
                        bounced_to(folder, song_folder(&screen).as_deref(), &asked.songs)
                            .display()
                            .to_string()
                    });
                    let folder = asked.folder.clone().map(PathBuf::from);
                    let started = begin::<BounceReport>(&screen, ListenAction::StartBounce(asked));
                    refusal.set(started.as_ref().err().map(|why| refused(why, folder.as_deref())));
                    if let Ok(started) = &started {
                        bounce.set(Some(started.clone()));
                    }
                    started.ok().map(|report| report.id)
                }
                Ask::Cancel if now.page == Page::Bounce => {
                    if let Some(id) = bounce.peek().as_ref().and_then(|report| report.job) {
                        // It may have just finished: nothing to stop then.
                        let _ = screen.run_request(actions::Action::Jobs(jobs::JobsAction::CancelJob { id: jobs::JobId(id) }));
                    }
                    None
                }
                Ask::OpenFolder if now.page == Page::Bounce => {
                    if let Some(report) = bounce.peek().as_ref() {
                        open_with_system(Path::new(&report.folder));
                    }
                    None
                }
                Ask::Cancel => {
                    if let Some(id) = now.id {
                        listen(&screen, ListenAction::CancelRender { id });
                    }
                    None
                }
                Ask::ChooseFolder { from, chosen } => {
                    let from = song_folder(&screen).unwrap_or_default().join(from_home(from, std::env::home_dir()));
                    refusal.set(None);
                    let mut picking = screen.picking;
                    picking.set(Some(crate::folder_pick::Pick {
                        what: crate::folder_pick::For::Masters(*chosen),
                        at: crate::delivery::browse_from(&from, std::env::home_dir()),
                    }));
                    return;
                }
                Ask::SavePreset(name, form) => {
                    keep_presets(&screen, |presets| {
                        let kept = kept(name, form);
                        match presets.iter_mut().find(|preset| preset.name == *name) {
                            Some(preset) => *preset = kept,
                            None => presets.push(kept),
                        }
                    });
                    presets.set(presets_of(&screen));
                    return;
                }
                Ask::DeletePreset(name) => {
                    keep_presets(&screen, |presets| presets.retain(|preset| preset.name != *name));
                    presets.set(presets_of(&screen));
                    return;
                }
                Ask::ClearSolo => {
                    screen.run_action(actions::Action::Mixer(mixer::MixerAction::ClearSolo));
                    return;
                }
                Ask::Launch => {
                    let path = shown.as_ref().and_then(|report| folder_of(report, now.selected));
                    if let Some(path) = path.filter(|path| is_played(path)) {
                        open_with_system(&path);
                    }
                    None
                }
                Ask::OpenFolder => {
                    if let Some(folder) = shown
                        .as_ref()
                        .and_then(|report| folder_of(report, now.selected))
                        .and_then(|path| path.parent().map(Path::to_path_buf))
                        .filter(|folder| !is_program(folder))
                    {
                        open_with_system(&folder);
                    }
                    None
                }
                Ask::MediaExplorer => {
                    screen.run_command(key_bindings::Command::ToggleBrowser);
                    None
                }
                Ask::ExportPage => {
                    let page = listen(&screen, ListenAction::ExportRenderPage { id: now.id, path: None });
                    if let (Some(serde_json::Value::String(page)), Some(report)) = (page, shown.as_ref()) {
                        open_with_system(&Path::new(&report.folder).join(page));
                    }
                    None
                }
                Ask::Open(path) => {
                    let opened = listen(&screen, ListenAction::OpenRender { path: path.clone() })
                        .and_then(|answer| serde_json::from_value::<RenderReport>(answer).ok());
                    match opened {
                        // Opened from before: shown as kept, nothing to read.
                        Some(opened) => {
                            report.set(Some(opened));
                            sheet.set(RenderSheet {
                                page: Page::Status,
                                id: None,
                                selected: 0,
                                ..now.clone()
                            });
                        }
                        None => sheet.set(now.clone()),
                    }
                    return;
                }
                Ask::Album | Ask::Select(_) | Ask::Back | Ask::Close | Ask::CloseWhenDone(_) | Ask::BackWhenDone(_) => None,
            };
            sheet.set(now.after(&ask, started));
        }
    };
    let waiting = screen.clone();
    let on = move |ask: Ask| {
        if matches!(ask, Ask::Render(_) | Ask::Bounce(_)) && waiting.history_wait(true) != Ok(false) {
            let waiting = waiting.clone();
            let mut start = start.clone();
            spawn(async move {
                if waiting.await_history(true).await && sheet.peek().open {
                    start(ask);
                }
            });
        } else {
            start(ask);
        }
    };
    #[cfg(not(any(target_arch = "wasm32", target_os = "ios")))]
    let review = rsx! {
                if let Some(finished) = shown.as_ref().filter(|r| Some(r.id)==now.id && r.phase==render::Phase::Finished && std::env::var_os("SESSION_REVIEW_TRIAL").is_some()) {
                    crate::review::publish::ReviewMix { key:"{finished.id}-{now.selected}", report:finished.clone(), selected:now.selected }
                }
    };
    #[cfg(any(target_arch = "wasm32", target_os = "ios"))]
    let review = rsx! {};
    rsx! {
        // Centred by the backdrop's flex, not a transform: what finds an
        // element to point at places it where it's drawn.
        div { style: "position:absolute; inset:0 0 22px; z-index:60; background:rgba(6,7,9,0.62); display:flex; align-items:center; justify-content:center;",
            if now.page!=Page::Album {crate::dialogs::Escape{close:move |_|sheet.write().open=false}}
            div {
                "data-render-sheet": "",
                style: if now.page==Page::Album {"width:100%;height:100%;overflow:hidden;"}else{"width:min(1240px, calc(100% - 32px)); height:min(810px, calc(100% - 32px)); border:1px solid {window_parts::look::LINE}; border-radius:10px; overflow:hidden; box-shadow:0 14px 44px rgba(0,0,0,0.55);"},
                if now.page == Page::Album {
                    album::AlbumPage { on,bounce:bounce() }
                } else {
                {review}
                RenderWindow { masters: rsx!{crate::delivery::Masters { bounce: bounce() }}, defaults: again(&screen, &now), browses: BROWSES, page: now.page, report: shown, bounce: bounce(), in_a_set: in_a_set(&screen), past, presets: presets(), selected: now.selected, tracks, soloed, without, refused: refusal(), close_when_done: now.close_when_done, back_when_done: now.back_when_done, on }
                }
            }
        }
    }
}

/// Whether folders are chosen here: not in a phone's sandbox, nor in a
/// browser, whose engine is on another computer.
const BROWSES: bool = !cfg!(any(target_os = "ios", target_os = "android", target_arch = "wasm32"));

/// The form as it starts: Settings' choices, in the last render's folder.
pub(crate) fn again(screen: &Screen, sheet: &RenderSheet) -> render_view::setup::Setup {
    let mut setup = defaults(screen);
    if let Some(stems) = &sheet.stems {
        let project = screen.project.read();
        setup.buses = stems
            .iter()
            .map(|id| {
                (
                    *id,
                    project.tracks.get(*id).map_or_else(|| format!("#{}", id.0), |t| t.name.clone()),
                )
            })
            .collect();
        // Keep the balance and avoid quantisation before the stems are added.
        setup.heard = if sheet.cue {
            render_view::setup::Heard::Alone
        } else {
            render_view::setup::Heard::MixAndBuses
        };
        setup.sample = render::Sample::Float32;
        setup.mono = false;
        setup.dither = false;
        setup.level = render_view::setup::Level::AsItIs;
    }
    let chosen = sheet
        .stems
        .clone()
        .unwrap_or_else(|| screen.studio().borrow().timeline().presence.tracks.clone());
    render_view::setup::Setup {
        versions: render::versions(&screen.project.read().tracks, &chosen),
        has_mastering: mastering_section::is_used(&screen.project.read().effects),
        folder: sheet.folder.clone().unwrap_or(setup.folder),
        ..setup
    }
}

pub(crate) fn defaults(screen: &Screen) -> render_view::setup::Setup {
    let Some(hub) = &screen.platform.hub else {
        return render_view::setup::Setup::default();
    };
    formed(hub.borrow().engine().device_settings().export_defaults)
}

/// The presets kept on this computer, as forms.
fn presets_of(screen: &Screen) -> Vec<(String, render_view::setup::Setup)> {
    use render_view::setup::{HEARD, OVER, Setup};
    let Some(hub) = &screen.platform.hub else { return Vec::new() };
    let kept = hub.borrow().engine().device_settings().export_presets;
    let form = |preset: ExportPreset| {
        let setup = Setup {
            heard: HEARD[preset.source.min(4) as usize].0,
            over: OVER[preset.over.min(3) as usize].0,
            start: preset.start,
            end: preset.end,
            tail: !preset.no_tail,
            bounce_rate: (preset.bounce_rate > 0).then_some(preset.bounce_rate),
            mastering: preset.mastering,
            ..formed(preset.format)
        };
        (preset.name, setup)
    };
    kept.into_iter().map(form).collect()
}

/// `form` as it's kept under `name`.
fn kept(name: &str, form: &render_view::setup::Setup) -> ExportPreset {
    use render_view::setup::{HEARD, LEVELS, OVER, SAMPLES};
    fn place<T: PartialEq>(list: &[(T, &str)], now: &T) -> u32 {
        list.iter().position(|(value, _)| value == now).unwrap_or(0) as u32
    }
    let or = |said: &str, else_: &str| {
        if said.trim().is_empty() {
            else_.to_owned()
        } else {
            said.trim().to_owned()
        }
    };
    ExportPreset {
        name: name.to_owned(),
        source: place(&HEARD, &form.heard),
        over: place(&OVER, &form.over),
        start: form.start.clone(),
        end: form.end.clone(),
        no_tail: !form.tail,
        bounce_rate: form.bounce_rate.unwrap_or(0),
        mastering: form.mastering,
        format: ExportDefaults {
            aiff: form.aiff,
            sample: place(&SAMPLES, &form.sample),
            rate: form.rate,
            mono: form.mono,
            dither: form.dither,
            level: place(&LEVELS, &form.level),
            folder: or(&form.folder, "Renders"),
            pattern: or(&form.pattern, "$project"),
        },
    }
}

/// The presets with `change` made, kept in this computer's settings.
fn keep_presets(screen: &Screen, change: impl FnOnce(&mut Vec<ExportPreset>)) {
    let Some(hub) = &screen.platform.hub else { return };
    let engine = hub.borrow().engine().clone();
    let mut settings = engine.device_settings();
    change(&mut settings.export_presets);
    let done = settings.validate_defaults().map_err(str::to_owned).and_then(|()| {
        let action = device_settings::DeviceAction::ExportPresets(settings.export_presets);
        engine.change_settings(action).map(|_| ()).map_err(|why| why.to_string())
    });
    if let Err(why) = done {
        let mut refused = screen.refused;
        refused.set(Some(why));
    }
}

/// The form `prefs` make.
fn formed(prefs: ExportDefaults) -> render_view::setup::Setup {
    use render_view::setup::{LEVELS, SAMPLES, Setup};
    Setup {
        sample: SAMPLES[prefs.sample.min(3) as usize].0,
        level: LEVELS[prefs.level.min(2) as usize].0,
        rate: prefs.rate,
        mono: prefs.mono,
        dither: prefs.dither,
        aiff: prefs.aiff,
        folder: prefs.folder,
        pattern: prefs.pattern,
        ..Default::default()
    }
}
