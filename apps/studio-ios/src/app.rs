//! The window: the Launcher (`launcher_view::LauncherPage`) at the phone's
//! size, read from the app's folders as each page is opened, the way
//! desktop Studio's Launcher reads them (`studio::launcher`); a song's
//! chart or lyrics, or the set's 3D stage, under it.
//!
//! What plays and edits runs in this process (`engine`): Listen, Play the
//! set, the guide and a section's skip on the engine, the Session tabs
//! over it, the Signal tabs over its rig (`phone_pages`). Load on demand:
//! nothing starts until it's used.
//!
//! Ignition runs on the phone by itself too (`here`, `busk`): the Console
//! busks the song's desk on the engine, its programmed show plays on the
//! song's position, the stage draws it. Linking to a lights machine is
//! optional (`link`: a tap on the Console's chip).

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

use dioxus::prelude::*;
use launcher_model::navigation::{Opened, Place, Tab, Where};
use launcher_model::{Does, RunningOrder, SessionFacts, SongSheet};

use crate::library::{self, Folders, SongRead};
use crate::lights::{self, Stage, StageFiles};
use crate::opening::Opening;
use crate::song_loader::{Arrived, SongLoader};

/// What `main` hands the window.
#[derive(Debug, Clone)]
pub struct Given {
    pub folders: Folders,
    pub stage: StageFiles,
    pub opening: Opening,
}

thread_local! {
    // layout:allow(static) what `main` hands the window's root (a fn pointer takes no arguments)
    static GIVEN: RefCell<Option<Given>> = const { RefCell::new(None) };
}

/// A phone's page laid out to the screen's bottom edge, the home
/// indicator's band included (Blitz's `BLITZ_SAFE_AREA_BOTTOM=0`): the foot
/// sits low in the band (`FOOT_LOW`), as iOS's own bars do, and the band's
/// height goes to the page. The top inset (the clock, the island) stays.
/// Call first thing in `main`, before any thread starts; a launch that sets
/// it keeps its own.
pub fn to_the_bottom_edge() {
    if cfg!(target_os = "ios") && std::env::var_os("BLITZ_SAFE_AREA_BOTTOM").is_none() {
        // SAFETY: first thing in `main`, before any thread is started.
        unsafe { std::env::set_var("BLITZ_SAFE_AREA_BOTTOM", "0") };
    }
}

/// Open the window on `given`, and run until it's closed.
pub fn launch(given: Given) {
    GIVEN.with(|slot| *slot.borrow_mut() = Some(given));
    let attributes = dioxus_native::WindowAttributes::default().with_title("Studio").with_surface_size(dioxus_native::LogicalSize::new(402.0, 874.0));
    dioxus_native::launch_cfg(root, Vec::new(), vec![Box::new(dioxus_native::Config::new().with_window_attributes(attributes))]);
}

/// Today, in days since 1970 (UTC, as desktop Home says it).
pub fn today_days() -> i64 {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(i64::MAX));
    ms.div_euclid(86_400_000)
}

/// The sACN port the phone listens on: the standard one.
const SACN_PORT: u16 = stage_3d::dmx::SACN_PORT;

/// The stage, started the first time Lights is shown and kept.
#[derive(Clone, Default)]
pub struct StageSlot(Rc<RefCell<Option<Rc<Result<Stage, String>>>>>);

impl StageSlot {
    /// The stage, started on `files` for a tab `shown` pixels if it isn't yet.
    pub fn get_or_start(&self, files: &StageFiles, shown: (u32, u32)) -> Rc<Result<Stage, String>> {
        self.0.borrow_mut().get_or_insert_with(|| Rc::new(lights::start(files, SACN_PORT, shown))).clone()
    }
}

/// The window's size, logical pixels, its scale, and the safe area's
/// bottom inset (logical: the home indicator's band, under the page).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Frame {
    width: f64,
    height: f64,
    scale: f64,
    bottom: f64,
}

/// An iPhone's page, when there's no window to measure (a headless test).
const PHONE: Frame = Frame { width: 402.0, height: 874.0, scale: 1.0, bottom: 0.0 };

fn frame_of(window: &dyn dioxus_native::winit::window::Window) -> Frame {
    let scale = window.scale_factor().max(1.0);
    let size = window.surface_size();
    Frame {
        width: f64::from(size.width) / scale,
        height: f64::from(size.height) / scale,
        scale,
        bottom: f64::from(window.safe_area().bottom) / scale,
    }
}

fn root() -> Element {
    let given = use_hook(|| GIVEN.with(|slot| slot.borrow().clone()));
    let Some(given) = given else { return rsx! { "Nothing to show." } };
    rsx! { Phone { given } }
}

impl PartialEq for Given {
    fn eq(&self, other: &Given) -> bool {
        self.folders == other.folders && self.stage == other.stage && self.opening == other.opening
    }
}

#[component]
fn Phone(given: Given) -> Element {
    // The window, from dioxus-native: none in a headless test (the page
    // laid out at an iPhone's size). Whether there is one never changes,
    // so the hooks below run in the same order every render.
    let window = use_hook(try_consume_context::<std::sync::Arc<dyn dioxus_native::winit::window::Window>>);
    // iOS: winit's window, handed to the app's scene (`ios_scene`).
    // Its view, for the layout log (0 off a phone).
    #[allow(unused_mut)]
    let mut ui_view = 0_usize;
    #[cfg(target_os = "ios")]
    {
        let handle = dioxus_native::use_raw_window_handle();
        ui_view = use_hook(move || {
            if let dioxus_native::winit::raw_window_handle::RawWindowHandle::UiKit(view) = handle {
                crate::ios_scene::window_created(view.ui_view);
                return view.ui_view.as_ptr() as usize;
            }
            0
        });
    }
    let mut frame = use_signal({
        let window = window.clone();
        move || window.as_deref().map_or(PHONE, frame_of)
    });
    if let Some(window) = window.clone() {
        dioxus_native::use_window_event(move |event, _| {
            use dioxus_native::winit::event::WindowEvent;
            if matches!(event, WindowEvent::SurfaceResized(_) | WindowEvent::ScaleFactorChanged { .. }) {
                let now = frame_of(&*window);
                if *frame.peek() != now {
                    crate::layout_log::say(&format!("resized: {}; {}", crate::layout_log::window_facts(&*window), crate::layout_log::view_facts(ui_view)));
                    frame.set(now);
                }
            }
        });
    }
    use_context_provider(StageSlot::default);
    // The link to a lights machine's Ignition, closed until asked for:
    // kept with the window, so once up it stays up from tab to tab.
    let root = given.folders.songs.parent().map_or_else(|| given.folders.songs.clone(), Path::to_path_buf);
    let link = crate::link::use_lights_link(root);
    crate::bench::use_energy_sweep(link.busk);
    // The engine and the rig, in this process: started when first used.
    let (phone, now) = crate::phone_pages::use_engine(&given.folders);
    let folders = Rc::new(given.folders.clone());
    // Ignition on the phone, over that engine: its busk, kept with the
    // window across tabs and songs.
    let here = crate::here::use_here(phone.clone());
    let mut at = use_signal(Where::default);
    let on_ignition = use_memo(move || at.read().tab().is_some_and(Tab::is_lights));
    // The page with the stage opened: what the window measures, to the
    // layout log, and the window's corners marked for a few seconds (the
    // page reaching them or not).
    let mut corners = use_signal(|| false);
    use_effect({
        let window = window.clone();
        move || {
            if !on_ignition() {
                return;
            }
            crate::layout_log::say(&format!(
                "{:?} opened: {}; {}; page {:.1}x{:.1} pt, bottom inset {:.1} pt",
                at.peek().tab(),
                window.as_deref().map(crate::layout_log::window_facts).unwrap_or_default(),
                crate::layout_log::view_facts(ui_view),
                frame.peek().width,
                frame.peek().height,
                frame.peek().bottom
            ));
            corners.set(true);
            spawn(async move {
                futures_timer::Delay::new(std::time::Duration::from_secs(15)).await;
                corners.set(false);
            });
        }
    });
    crate::busk::use_ignition(here.clone(), on_ignition);
    let read = {
        let folders = folders.clone();
        move || library::home(&folders, launcher_model::date_of(today_days()))
    };
    let start = use_hook({
        let (folders, opening) = (folders.clone(), given.opening.clone());
        move || {
            let setlist = opening.setlist.as_deref().and_then(|name| library::setlist_named(&folders, name));
            opening.at(setlist)
        }
    });
    let mut listed = use_signal(read.clone());
    let mut order = use_signal(|| None::<RunningOrder>);
    let mut session = use_signal(|| None::<SessionFacts>);
    let mut song = use_signal(|| None::<SongSheet>);
    let mut chart = use_signal(|| None::<SongRead>);
    let mut said = use_signal(|| None::<String>);
    let width = use_memo(move || frame().width);
    // The setlist's songs, read off this thread: the one shown first
    // (`song_loader`); what's read so far, by song, for the setlist open.
    let loader = use_hook(|| Rc::new(SongLoader::start()));
    let mut reads = use_signal(HashMap::<usize, SongRead>::new);
    let go = {
        let (folders, loader) = (folders.clone(), loader.clone());
        move |next: Where| {
            let was = at.peek().clone();
            match library::setlist_of(&next.stack) {
                Some(id) if order.peek().as_ref().map(|order| &order.id) != Some(&id) => {
                    // The Overview from the setlist's own information, now;
                    // the songs' sessions after, the one shown first.
                    let opened = library::running_order(&folders, &id);
                    match &opened {
                        Some(opened) => loader.open(opened, next.song),
                        None => loader.close(),
                    }
                    reads.set(HashMap::new());
                    order.set(opened);
                }
                Some(_) if was.song != next.song && !reads.peek().contains_key(&next.song) => loader.show(next.song),
                Some(_) => {}
                None => {
                    loader.close();
                    reads.set(HashMap::new());
                    order.set(None);
                }
            }
            if let Some(Opened::Session(path)) = next.top()
                && was.top() != next.top()
            {
                session.set(Some(library::session_facts(Path::new(path))));
            }
            if matches!(next.tab(), Some(Tab::Chart | Tab::Lyrics))
                && (song.peek().is_none() || was.song != next.song || was.top() != next.top())
            {
                let kept = reads.peek().get(&next.song).cloned();
                if kept.is_none() {
                    loader.show(next.song);
                }
                let read = order.peek().as_ref().and_then(|order| kept.or_else(|| library::coming(order, next.song)));
                song.set(read.as_ref().map(|read| read.sheet.clone()));
                chart.set(read);
            }
            if next.top().is_none() {
                listed.set(read());
            }
            said.set(None);
            at.set(next);
        }
    };
    // The songs as they're read: kept, their rows filled in, and the one
    // Chart or Lyrics waits on shown; and what a press done off this
    // thread was refused, said.
    use_future({
        let (loader, phone) = (loader.clone(), phone.clone());
        move || {
            let (loader, phone) = (loader.clone(), phone.clone());
            async move {
                loop {
                    let arrived = loader.arrived();
                    if !arrived.is_empty() {
                        let playing = order.peek().as_ref().and_then(|order| phone.now().song_in(order));
                        for arrived in arrived {
                            take_song(arrived, order, reads, chart, song, &at.peek(), playing);
                        }
                    }
                    if let Some(why) = phone.refusals().pop() {
                        said.set(Some(why));
                    }
                    let every = if loader.busy() || phone.busy() { READ_EVERY } else { IDLE_READ_EVERY };
                    futures_timer::Delay::new(every).await;
                }
            }
        }
    });
    crate::bench::use_tab_swaps(at, go.clone());
    #[cfg(test)]
    tests::hand_over(at, go.clone(), phone.clone());
    // A page's tile that names a library (the Look tile, the colour tile)
    // opens its tab, as the tab bar would.
    let open = use_callback({
        let mut go = go.clone();
        move |tab: Tab| {
            let next = at.peek().show_tab(tab);
            go(next);
        }
    });
    use_context_provider(|| crate::busk::OpenTab(open));
    // Where the launch asked to open, once.
    use_hook({
        let mut go = go.clone();
        move || go(start.clone())
    });
    // Chart and Lyrics follow the song playing.
    use_effect({
        let (mut go, loader) = (go.clone(), loader.clone());
        move || {
            let now = now.read();
            let playing = order.peek().as_ref().and_then(|order| now.song_in(order));
            // The song the engine has: its chart read next, ahead of the rest.
            if let Some(playing) = playing
                && !reads.peek().contains_key(&playing)
            {
                loader.show(playing);
            }
            // Where to go, read and its borrow of `at` let go of before
            // `go` writes it: in an `if let`'s condition the borrow lived
            // through the body, and `go` panicked (AlreadyBorrowed: the
            // app's abort as soon as the set played on to another song).
            let next = if now.playing { crate::phone_pages::follow(&at.peek(), playing) } else { None };
            drop(now);
            if let Some(next) = next {
                go(next);
            }
        }
    });
    // `--listen`: the set heard from the song shown, once opened.
    use_hook({
        let (phone, listen) = (phone.clone(), given.opening.listen);
        move || {
            if listen {
                crate::phone_pages::listen_from(&phone, order.peek().as_ref(), at.peek().song);
            }
        }
    });
    // The now-playing bar: the song the engine has, read again only when
    // it loads another.
    let loaded_key = use_memo(move || {
        let now = now.read();
        now.setlist.clone().zip(now.entry)
    });
    let loaded = use_memo({
        let folders = folders.clone();
        move || {
            let (setlist, entry) = loaded_key()?;
            // The set shown: from memory (its rows, and its chart once read);
            // another: its rows, from its files (no session read).
            let shown = order.read().clone().filter(|order| order.id == setlist);
            let other = || library::running_order(&folders, &setlist);
            let order = shown.or_else(other)?;
            let song = order.songs().iter().position(|row| row.entry == entry);
            let reads = reads.read();
            let read = song.and_then(|song| reads.get(&song)).filter(|read| read.entry == Some(entry));
            library::Loaded::of(&order, entry, read).map(|loaded| (setlist, loaded))
        }
    });
    let now_playing = loaded.read().as_ref().map(|(_, loaded)| {
        let now = now.read();
        launcher_view::NowPlaying { title: loaded.title.clone(), line: loaded.line(now.seconds), playing: now.playing, seconds: now.seconds, length: loaded.length }
    });
    let on_now = EventHandler::new({
        let (phone, mut go) = (phone.clone(), go.clone());
        move |press: launcher_view::NowPress| {
            let done = match press {
                launcher_view::NowPress::Toggle => phone.toggle_soon(),
                launcher_view::NowPress::Previous => phone.step_song_soon(-1),
                launcher_view::NowPress::Next => phone.step_song_soon(1),
                launcher_view::NowPress::Open => {
                    let loaded = loaded.peek().clone();
                    if let Some((setlist, loaded)) = loaded {
                        go(Where { tab: Some(Tab::Chart), song: loaded.song, ..Where::at(Place::Setlists).push(Opened::Setlist(setlist)) });
                    }
                    Ok(())
                }
            };
            if let Err(why) = done {
                tracing::warn!(error = %why, ?press, "studio-ios: a now-playing press was refused");
                said.set(Some(why));
            }
        }
    });
    let on_does = {
        let phone = phone.clone();
        move |does: Does| match does {
            Does::Go(next) => go.clone()(next),
            Does::PlaySetlist { .. } | Does::Listen { .. } | Does::Guide | Does::Section(_) => {
                if let Some(Some(why)) = crate::phone_pages::act(&phone, &does) {
                    said.set(Some(why));
                }
            }
            Does::NewProject | Does::Open(_) | Does::Project => said.set(Some("A session on its own isn't on the phone yet: open its setlist, and its Session tabs.".to_owned())),
            Does::LightingSettings | Does::AddPeople => said.set(Some("Not yet on the phone.".to_owned())),
            Does::Nothing => {}
        }
    };
    // `STUDIO_IOS_PROBE=play`: Chart's Play pressed by the app itself.
    crate::phone_pages::use_play_probe(&phone, Callback::new({
        let mut on_does = on_does.clone();
        move |()| {
            let does = launcher_model::press(&listed.peek(), &at.peek(), order.peek().as_ref(), launcher_model::Press::PlaySong);
            on_does(does);
        }
    }));
    // The song Ignition shows: the phone's engine on it (unless playing).
    let showing = library::setlist_of(&at.read().stack).map(|id| {
        let entry = order.read().as_ref().filter(|order| order.id == id).and_then(|order| order.songs().get(at.read().song).map(|row| row.entry));
        (id, entry)
    });
    let shown = frame();
    let tab = at.read().tab();
    let page = match tab {
        // Ignition's tabs (Realtime's are all Ignition's). The feed: the
        // window's width at 16:9, in the device's pixels.
        Some(tab) if tab.is_lights() => rsx! {
            LightsTab {
                files: given.stage.clone(),
                shown: ((shown.width * shown.scale) as u32, (launcher_view::feed_height(shown.width) * shown.scale) as u32),
                tab,
                realtime: matches!(at.read().top(), Some(Opened::Realtime)),
                showing: showing.clone(),
            }
        },
        _ => {
            // Chart and Lyrics follow the engine when it has the song shown; a pressed bar seeks there.
            let playhead = crate::phone_pages::here(chart.read().as_ref(), order.read().as_ref(), &now.read()).unwrap_or(-1.0);
            let onseek = EventHandler::new({
                let phone = phone.clone();
                move |seconds: f64| crate::phone_pages::seek(&phone, chart.peek().as_ref(), order.peek().as_ref(), seconds)
            });
            crate::phone_pages::page(tab, &at.read(), order.read().as_ref(), chart.read().as_ref(), launcher_view::page_width(width()), &phone, playhead, onseek)
        }
    };
    // The song bar on Chart and Lyrics: the arrangement's, following the engine.
    let progress = Some(rsx! { crate::phone_pages::SongProgress { chart, order, now } });
    let (playing, guide) = (now.read().playing, now.read().guide);
    rsx! {
        div {
            // Laid out inside the safe area at the top, to the screen's edge at the bottom
            // (`to_the_bottom_edge`): the foot sits low in the home indicator's band and its
            // dots under it (`--ln-foot-low`, `--ln-dots-room`, launcher.css).
            style: "position:absolute; inset:0; background:#000; display:flex; flex-direction:column; {foot_vars(frame().bottom)}",
            div { style: "position:relative; flex:1 1 0px; min-height:0; display:flex;",
                launcher_view::LauncherPage { home: listed, at, order, session, song, width, page, on_does, playing, guide, progress, now: now_playing, on_now }
            }
            if let Some(words) = said() {
                div { "data-said": "", style: "position:absolute; left:16px; right:16px; bottom:84px; padding:10px 14px; border-radius:12px; background:#24262c; color:#dfe2e8; font:13px system-ui, sans-serif; text-align:center;", onclick: move |_| said.set(None), "{words}" }
            }
            if corners() {
                for (key , place) in CORNERS {
                    div { key: "{key}", "data-corner": key, style: "position:absolute; {place} width:24px; height:24px; border:0 solid #ff00ff; pointer-events:none; z-index:50;" }
                }
            }
        }
    }
}

/// How often the songs being read are looked for, and when none are.
const READ_EVERY: std::time::Duration = std::time::Duration::from_millis(30);
const IDLE_READ_EVERY: std::time::Duration = std::time::Duration::from_millis(250);

/// How many songs' reads are kept (each its whole session): the shown
/// song's neighbours stay, the farthest go (read again when shown).
const KEEP_READ: usize = 8;

/// A song read (`song_loader`) taken in: its row given the key, tempo and
/// length its `.song` didn't say, kept (the farthest from the song shown
/// let go past [`KEEP_READ`], never it nor the song `playing`), and shown
/// when Chart or Lyrics waits on it.
fn take_song(arrived: Arrived, mut order: Signal<Option<RunningOrder>>, mut reads: Signal<HashMap<usize, SongRead>>, mut chart: Signal<Option<SongRead>>, mut song: Signal<Option<SongSheet>>, at: &Where, playing: Option<usize>) {
    if order.peek().as_ref().is_none_or(|order| order.id != arrived.setlist) {
        return;
    }
    let Arrived { song: n, read, .. } = arrived;
    let wanting = order.peek().as_ref().and_then(|order| {
        let row = order.rows.iter().position(|row| Some(row.entry) == read.entry)?;
        library::wants_chart(&order.rows[row]).then(|| (order.clone(), row))
    });
    if let Some((mut filled, row)) = wanting
        && library::fill_from(&mut filled.rows[row], &read)
    {
        order.set(Some(filled));
    }
    let waiting = chart.peek().as_ref().is_some_and(|shown| shown.loading && shown.entry == read.entry);
    if waiting && at.song == n {
        song.set(Some(read.sheet.clone()));
        chart.set(Some(read.clone()));
    }
    let mut kept = reads.write();
    kept.insert(n, read);
    while kept.len() > KEEP_READ {
        let spare = kept.keys().copied().filter(|kept| *kept != at.song && Some(*kept) != playing);
        let Some(farthest) = spare.max_by_key(|kept| kept.abs_diff(at.song)) else { break };
        kept.remove(&farthest);
    }
}

/// The window's corners, marked when the stage's page opens: each an L in
/// magenta, its two sides on the page's edges.
const CORNERS: [(&str, &str); 4] = [
    ("top-left", "top:0; left:0; border-top-width:3px; border-left-width:3px;"),
    ("top-right", "top:0; right:0; border-top-width:3px; border-right-width:3px;"),
    ("bottom-left", "bottom:0; left:0; border-bottom-width:3px; border-left-width:3px;"),
    ("bottom-right", "bottom:0; right:0; border-bottom-width:3px; border-right-width:3px;"),
];

/// How far over the screen's bottom edge the foot's pill sits on a phone
/// with a home indicator, logical pixels: low in the indicator's band, as
/// iOS's own bars (T3 Code's composer) do. Its dots go under it, in this.
pub const FOOT_LOW: f64 = 8.0;

/// The foot's place, as the launcher's CSS variables: with a home
/// indicator's band (`bottom_inset`, the page laid out over it),
/// [`FOOT_LOW`] over the edge, the dots under the pill; without one (a
/// desktop, the web), the launcher's own (14 over the edge, the dots 12
/// under the pill).
pub fn foot_vars(bottom_inset: f64) -> String {
    if bottom_inset <= 0.0 { "--ln-dots-room: 12px;".to_owned() } else { format!("--ln-foot-low: {FOOT_LOW}px; --ln-dots-room: {FOOT_LOW}px;") }
}

/// An Ignition tab: the stage, started on first show, and the pages over
/// it driving the phone's own Ignition (on `showing`, the setlist and song
/// shown) or, once someone connects, the lights machine's. The connect
/// sheet opens only from the Console's chip.
#[component]
fn LightsTab(files: StageFiles, shown: (u32, u32), tab: Tab, realtime: bool, showing: Option<(setlist::SetlistId, Option<setlist::EntryId>)>) -> Element {
    let slot: StageSlot = use_context();
    let stage = use_hook(|| {
        crate::layout_log::say(&format!("stage tab {tab:?}: the stage's box {}x{} px", shown.0, shown.1));
        slot.get_or_start(&files, shown)
    });
    use_context_provider(|| stage.clone());
    let link: crate::link::LightsLink = use_context();
    let here: crate::here::Screen = use_context();
    let busk = use_context::<launcher_view::BuskShared>().0;
    let linked = (link.linked)();
    {
        let (here, stage) = (here.clone(), stage.clone());
        let venue = files.venue.to_string_lossy().into_owned();
        use_effect(use_reactive((&showing, &linked, &realtime), move |(showing, linked, realtime)| {
            if let Ok(stage) = stage.as_ref() {
                here.attach(&stage.live);
            }
            // Linked: the stage plays the lights machine's sACN, not ours.
            here.draw(!linked);
            if linked {
                return;
            }
            match &showing {
                Some((setlist, entry)) => here.show_song(setlist, *entry),
                // Realtime: ready to busk at once, on the stage's venue.
                None if realtime => {
                    if here.start() {
                        crate::busk::realtime_ready(&here, busk, &venue);
                    }
                }
                None => {
                    here.start();
                }
            }
        }));
    }
    rsx! {
        if linked {
            RemoteLights { tab, realtime }
        } else {
            LocalLights { tab, realtime }
        }
        if (link.sheet)() {
            crate::link::ConnectSheet {}
        }
    }
}

/// Ignition's pages on the phone's own Ignition (`busk`, given at the
/// window), the chip saying so.
#[component]
fn LocalLights(tab: Tab, realtime: bool) -> Element {
    let link: crate::link::LightsLink = use_context();
    crate::link::use_link_chip(&link);
    rsx! { lights::LightsPage { tab, realtime, local: true } }
}

/// Ignition's pages driving the lights machine's busk over the link.
#[component]
fn RemoteLights(tab: Tab, realtime: bool) -> Element {
    let link: crate::link::LightsLink = use_context();
    crate::link::use_remote_console(&link);
    rsx! { lights::LightsPage { tab, realtime, local: false } }
}

/// The page under a song's head: its engraved chart, or its lyrics, from
/// its `.session`; or why there's none (Studio's `home::sheet_page`).
pub fn sheet_page(tab: Option<Tab>, read: Option<&SongRead>, width: f64, playhead: f64, onseek: EventHandler<f64>) -> Element {
    let Some(read) = read else { return rsx! {} };
    #[expect(clippy::cast_possible_truncation, reason = "a page's width in pixels")]
    let width = width as f32;
    let words = |why: &str| {
        rsx! {
            div { "data-home-sheet-none": "", style: "width:{width}px; height:420px; display:flex; align-items:center; justify-content:center; text-align:center; background:#0d0e11; border-radius:8px; color:#9aa0aa; font:14px system-ui, sans-serif; padding:24px; box-sizing:border-box;", "{why}" }
        }
    };
    match tab {
        Some(Tab::Chart) => match &read.none {
            Some(why) => words(why),
            None => rsx! {
                div { "data-home-chart": "", style: "width:{width}px; display:flex;",
                    notation_view::EngravedPage {
                        song: read.sheet.title.clone(),
                        text: read.text.clone(),
                        page: read.page.clone(),
                        execute: Callback::new(|_: chart::ChartAction| Err("the phone shows the chart; change it in Studio".to_owned())),
                        width: Some(width),
                        playhead,
                        onseek: Some(onseek),
                        reading: true,
                        bleed: true,
                    }
                }
            },
        },
        Some(Tab::Lyrics) => match &read.none {
            Some(why) if read.page.sections.is_empty() => words(why),
            _ => rsx! {
                div { "data-home-lyrics": "", style: "position:relative; width:{width}px; height:520px; border-radius:8px; overflow:hidden;",
                    lyrics_view::view::LyricsView {
                        words: library::lyrics_of(&read.page),
                        at: playhead,
                        start_size: Some((f64::from(width), 520.0)),
                        empty: format!("No lyrics in {}'s chart.", read.sheet.title),
                    }
                }
            },
        },
        Some(
            Tab::Overview
            | Tab::Notes
            | Tab::Teams
            | Tab::Session
            | Tab::Mixer
            | Tab::SessionFx
            | Tab::Editor
            | Tab::Signal
            | Tab::Switches
            | Tab::Macros
            | Tab::Browser
            | Tab::Ignition
            | Tab::LightMacros
            | Tab::LightColours
            | Tab::Looks
            | Tab::LightFx
            | Tab::Rig
            | Tab::Cues
            | Tab::More
            | Tab::Album
            | Tab::Review,
        )
        | None => rsx! {},
    }
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;
