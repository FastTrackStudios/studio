//! Ignition's tabs on the web: its pages (`ignition-pages`) with the 3D
//! stage as their picture.
//!
//! The stage is a page of its own (`apps/studio-web/stage-page`, served at
//! `stage/`), held in a frame and fetched only when an Ignition tab first
//! opens. It can't be a wasm-split chunk of this page: Bevy and Frame's
//! GPU renderer don't build into one binary (docs/web.md, "Ignition's
//! stage"). This page tells it where the song is, and it lights itself:
//! the desk its pages show and press is that engine's ([`crate::stage_link`]).
//!
//! **The split.** Ignition's code that lives in this page (the stage's
//! frame now; its desk, busk and effects as they come) is reached only
//! through [`IgnitionStage`], a lazy component: with dx's wasm-split a
//! chunk of its own, fetched when an Ignition tab first opens.

use std::rc::Rc;

use dioxus::prelude::*;
use launcher_model::busk::Drive;
use launcher_model::desk::DeskPress;
use launcher_model::live_fx::LightAsk;
use launcher_model::navigation::Tab;
use song_arrangement::Ask;

use crate::library::Library;
use crate::stage_link::{StageHeard, StageLink, post, use_clock, use_stage_link};

/// Where the stage's page is served, beside this app's files (`<base>/stage/`):
/// an absolute path, because the page itself may be at `/setlists/<id>`.
pub fn stage() -> String {
    format!("{}/stage/index.html", crate::browser::app())
}

#[component]
pub fn LightsTab(
    tab: Tab,
    library: Library,
    /// Where the song playing is, seconds (none: nothing plays here).
    #[props(default)]
    seconds: Option<f64>,
    /// Where the song shown is, seconds.
    at: ReadSignal<f64>,
    #[props(default)] playing: bool,
    /// The song's progress bar.
    #[props(default)]
    progress: Option<Element>,
    #[props(default)] folder: Option<String>,
    /// The song shown, as its session has it.
    project: ReadSignal<project::ProjectState>,
    /// Moves the song shown to where a cue is, seconds.
    on_seek: Callback<f64>,
    /// The song a laptop's arrangement shows and plays (none: a phone's
    /// page, which has no arrangement).
    #[props(default)]
    arranged: Option<Arranged>,
    /// A page of Ignition's opened (the busk page's look and colour).
    #[props(default)]
    on_open: Option<EventHandler<Tab>>,
) -> Element {
    let link = use_stage_link();
    // One handle for its life: a new one each render would re-render the pages.
    let desk = use_hook(|| ReadSignal::from(link.desk));
    // The song's sections: its cues, and what AUTO changes looks on.
    let cues = use_memo(move || launcher_home::cues(&project.read()));
    // Read by the clock, which outlives a render.
    let mut plays = use_hook(|| CopyValue::new(false));
    plays.set(playing);
    use_clock(link, move || {
        let at = plays().then(|| *at.peek())?;
        cues.peek().iter().rposition(|cue| cue.at <= at).map(|n| n as i64)
    });
    let on_light = EventHandler::new(move |ask: LightAsk| match ask {
        LightAsk::Open(tab) => {
            if let Some(open) = on_open {
                open.call(tab);
            }
        }
        ask => link.ask(ask),
    });
    let on_desk = EventHandler::new(move |press: DeskPress| link.ask(LightAsk::Drives(vec![Drive::Desk(vec![press])])));
    let on_ask = EventHandler::new(move |ask: launcher_model::ignition::Ask| match ask {
        launcher_model::ignition::Ask::Cue(to) => on_seek.call(to),
        launcher_model::ignition::Ask::Manual(on) => post(&format!(r#"{{"press":{{"action":"set_manual","on":{on}}}}}"#)),
        // The song names its one show; the web loads no other.
        launcher_model::ignition::Ask::Load(_) => {}
    });
    let org = matches!(library.drive, studio_web_assembly::AnyDrive::Web(_)).then(|| library.org.0.clone());
    // The show the song names, when its file is in the library: played on the stage at the song's seconds.
    let show = folder
        .as_deref()
        .and_then(|folder| crate::library::song_show(&library, std::path::Path::new(folder)));
    let shows = show.as_ref().map_or_else(Default::default, |show| launcher_model::ignition::Shows {
        names: vec![show.name.clone()],
        loaded: Some(show.name.clone()),
        cues: cues(),
        playback: true,
    });
    rsx! {
        ignition_pages::pages::Pages {
            tab,
            shows,
            at,
            desk: Some(desk),
            manual: (link.manual)(),
            // A browser sends no DMX.
            output: ignition_pages::shell::Output::Off,
            playing,
            progress,
            // The song stays loaded while it's stopped: the stage is told it stopped, or its clock stands still.
            feed: rsx! { IgnitionStage { org, seconds: seconds.filter(|_| playing), at, show, library: library.clone() } },
            feed_stays: true,
            on_light,
            on_desk,
            on_ask,
            arrangement: arranged.map(|arranged| rsx! { IgnitionArrangement { arranged } }),
        }
    }
}

/// Ignition's window on the web: the family's frame, the set's songs its
/// tabs, and the page in it.
#[cfg(not(feature = "split"))]
#[component]
pub fn IgnitionWindow(
    at: Signal<launcher_model::navigation::Where>,
    order: Signal<Option<launcher_model::RunningOrder>>,
    on_press: EventHandler<launcher_model::Press>,
    launcher: Element,
) -> Element {
    let (width, height) = (crate::browser::use_width(), crate::browser::use_height());
    let size = use_memo(move || Some((width(), height())));
    let songs = use_memo(move || {
        order
            .read()
            .as_ref()
            .map(|order| order.songs().iter().map(|row| row.title.clone()).collect::<Vec<_>>())
            .unwrap_or_default()
    });
    let open = use_memo(move || order.read().is_some().then(|| at.read().song));
    let on_song = move |n: usize| {
        let entry = order.peek().as_ref().and_then(|order| order.songs().get(n).map(|row| row.entry));
        if let Some(entry) = entry {
            on_press.call(launcher_model::Press::Song(entry));
        }
    };
    rsx! {
        ignition_pages::shell::IgnitionFrame { title: "Ignition", size,
            tabs: rsx! { ignition_pages::shell::SongTabs { songs, open, on_song } },
            {launcher}
        }
    }
}

/// What a laptop's arrangement shows and plays: the song shown, where it's
/// at, and the page's transport.
#[derive(Clone, PartialEq)]
pub struct Arranged {
    pub project: ReadSignal<project::ProjectState>,
    /// Where the song is, seconds.
    pub position: ReadSignal<f64>,
    pub playing: bool,
    pub on_seek: Callback<f64>,
    /// Play (true) or pause (false) the song shown.
    pub on_play: Callback<bool>,
}

/// Ignition's arrangement of the song (as the desktop's: its sections and
/// markers, the reference lane and the lighting lanes, `ignition-arrangement`),
/// played by the page's song. No waveform: the web has no peaks to draw.
#[component]
fn IgnitionArrangement(arranged: Arranged) -> Element {
    let Arranged {
        project,
        position,
        playing,
        on_seek,
        on_play,
    } = arranged;
    let made = use_memo(move || Rc::new(ignition_arrangement::arrangement_of(&project.read(), &|_| None)));
    // One handle for its life, and never read here: a signal read here and
    // handed down anew at each render re-rendered the two without end.
    let arrangement = use_hook(|| ReadSignal::from(made));
    // The page reads the song after this mounts: the arrangement is shown
    // once it's there, one for each song (it fits its zoom to the song it
    // opened on, as the desktop's opens on a song already loaded).
    let shown = use_memo(move || {
        let made = made.read();
        (made.song.end, made.song.regions.len())
    });
    let (end, regions) = shown();
    if end <= 0.0 {
        return rsx! { div { "data-arrangement-waiting": "" } };
    }
    let key = format!("{end}-{regions}");
    rsx! {
        song_arrangement::SongArrangement {
            key: "{key}",
            arrangement,
            position,
            playing,
            // The page has no keymap: the arrangement's own keys (Space plays).
            keys: true,
            on_ask: move |ask: Ask| match asked(ask, *position.peek()) {
                Asked::Seek(seconds) => on_seek.call(seconds),
                Asked::Play(play) => on_play.call(play),
                Asked::Nothing => {}
            },
        }
    }
}

/// What an arrangement's ask does to the page's song.
#[derive(Debug, Clone, PartialEq)]
enum Asked {
    Seek(f64),
    Play(bool),
    Nothing,
}

/// [`Asked`] for `ask` with the song `at` seconds: a nudge is a seek by as
/// much (the page follows no outside player), and the page's player has no
/// loop, so a loop starts its section and an unloop does nothing.
fn asked(ask: Ask, at: f64) -> Asked {
    match ask {
        Ask::Seek(seconds) => Asked::Seek(seconds.max(0.0)),
        Ask::Nudge { ms } => Asked::Seek((at + ms / 1_000.0).max(0.0)),
        Ask::Play => Asked::Play(true),
        Ask::Pause => Asked::Play(false),
        Ask::Loop { start, .. } => Asked::Seek(start.max(0.0)),
        Ask::Unloop => Asked::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stopped_song_is_told_as_stopped_and_where() {
        assert_eq!(song_word(Some(1.5), 1.5), r#"{"song":1.5,"at":1.5}"#);
        assert_eq!(song_word(None, 1.5), r#"{"song":null,"at":1.5}"#);
    }

    #[test]
    fn an_arrangements_asks_are_the_pages_seek_and_play() {
        assert_eq!(asked(Ask::Seek(-1.0), 3.0), Asked::Seek(0.0));
        assert_eq!(asked(Ask::Nudge { ms: 500.0 }, 3.0), Asked::Seek(3.5));
        assert_eq!(asked(Ask::Nudge { ms: -500.0 }, 0.2), Asked::Seek(0.0));
        assert_eq!(
            (asked(Ask::Play, 0.0), asked(Ask::Pause, 0.0)),
            (Asked::Play(true), Asked::Play(false))
        );
        assert_eq!(asked(Ask::Loop { start: 8.0, end: 24.0 }, 30.0), Asked::Seek(8.0));
        assert_eq!(asked(Ask::Unloop, 30.0), Asked::Nothing);
    }
}

/// The stage's frame: the page's one way into Ignition's code (see the
/// module's note on the split).
#[component(lazy)]
pub fn IgnitionStage(
    org: Option<String>,
    /// The song's seconds while it plays; stopped, none.
    seconds: Option<f64>,
    at: ReadSignal<f64>,
    show: Option<crate::library::SongShow>,
    library: Library,
) -> Element {
    let src = match &org {
        Some(org) => format!("{}?org={org}{}", stage(), lights_query()),
        None => format!("{}?fixture{}", stage(), lights_query()),
    };
    // Where the song is, told to the stage as it moves.
    use_effect(use_reactive!(|(seconds,)| {
        post(&song_word(seconds, at()));
    }));
    // The song's show, read from Drive, and posted to the stage once it listens (it says so).
    let texts = use_resource(use_reactive!(|(show, library)| async move {
        use drive_access::DriveAccess as _;
        let show = show?;
        let read = |doc: drive_access::DocPath| {
            let library = library.clone();
            async move {
                library
                    .drive
                    .read(&library.org, &doc)
                    .await
                    .ok()
                    .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            }
        };
        Some((read(show.session).await?, read(show.file).await?))
    }));
    let link: StageLink = use_stage_link();
    // Heard while the frame is on screen: Home and a stage turned off take it away.
    use_hook(|| Rc::new(StageHeard::new(link)));
    use_effect(move || {
        // A stage just opened hears it all again: the desk made, then the show under it.
        if (link.ready)() == 0 {
            return;
        }
        link.send(Vec::new());
        if let Some(texts) = texts.read().as_ref() {
            let show = texts.as_ref().map(|(song, show)| serde_json::json!({ "song": song, "show": show }));
            post(&serde_json::json!({ "show": show }).to_string());
        }
    });
    rsx! {
        iframe {
            id: "ignition-stage-frame",
            "data-stage-frame": "",
            src,
            title: "The stage",
            style: "position:absolute; inset:0; width:100%; height:100%; border:0; background:#000;",
        }
    }
}

/// Where the song is, as the stage's page reads it: `song` its seconds
/// while it plays, else null, and `at` where it is either way.
fn song_word(playing: Option<f64>, at: f64) -> String {
    let song = playing.map_or_else(|| "null".to_owned(), |seconds| seconds.to_string());
    format!(r#"{{"song":{song},"at":{at}}}"#)
}

/// `&lights=…` passed on, when this page was opened with one.
fn lights_query() -> String {
    #[cfg(target_arch = "wasm32")]
    {
        let location = web_sys::window().map(|window| window.location());
        // The public demo takes no lights link from its address (no output, no other machine's lights).
        if location
            .as_ref()
            .and_then(|location| location.pathname().ok())
            .is_some_and(|path| crate::opening::is_demo_path(&path))
        {
            return String::new();
        }
        let search = location.and_then(|location| location.search().ok()).unwrap_or_default();
        search
            .trim_start_matches('?')
            .split('&')
            .find(|pair| pair.starts_with("lights="))
            .map(|pair| format!("&{pair}"))
            .unwrap_or_default()
    }
    #[cfg(not(target_arch = "wasm32"))]
    String::new()
}
