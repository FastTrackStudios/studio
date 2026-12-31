//! The Show page over this window's set: its check and its show, the whole
//! show recorded, and how the last one went. A dock panel on a computer; on
//! a phone or a tablet, opened from the performer's page.

use std::time::Duration;

use dioxus::prelude::*;
use project_file::ProjectFileAction;
use show_log::report::ShowReport;
use show_mode::ShowModeNow;
use show_mode_view::model::{Given, shown};
use show_mode_view::{Ask, ShowPage};
use show_recording::ShowRecordingNow;
use standby::{Standby, StandbyAction};

use crate::screen::Screen;

/// How often the engine is asked how the show and its recording are, ms.
const SLOW_MS: f64 = 1_000.0;
/// How often the show's log, which is a file, is summed up again.
const REPORT: Duration = Duration::from_secs(10);
/// How often a job on a thread of its own is looked at.
const LOOK: Duration = Duration::from_millis(30);

/// What `work` comes to, done on a thread of its own: a check takes a
/// moment for each song, and a log is read from the disk.
async fn apart<T: Send + 'static>(
    screen: &Screen,
    work: impl FnOnce(&studio_engine::Engine) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let engine = screen.platform.hub.as_ref().map(|hub| hub.borrow().engine().clone());
    let engine = engine.ok_or("There's no engine here")?;
    let (send, receive) = std::sync::mpsc::channel();
    // Nobody waits any more once the page is closed.
    let work = move || drop(send.send(work(&engine)));
    std::thread::Builder::new()
        .name("show page".into())
        .spawn(work)
        .map_err(|why| why.to_string())?;
    loop {
        match receive.try_recv() {
            Ok(done) => return done,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => return Err("It couldn't be done".into()),
            Err(std::sync::mpsc::TryRecvError::Empty) => futures_timer::Delay::new(LOOK).await,
        }
    }
}

/// The song made of the show recorded in `from`, inside that show's folder.
fn song_of(from: &str) -> String {
    let from = std::path::Path::new(from);
    from.join(from.file_name().unwrap_or_default()).display().to_string()
}

/// The show recorded in `from` opened as a song: the one made of it before,
/// or a new one.
fn import(screen: &Screen, from: String) -> Result<(), String> {
    let to = song_of(&from);
    if std::path::Path::new(&to).is_dir() {
        crate::launcher::press_open(screen, &to);
        return Ok(());
    }
    let done = screen.run_request(ProjectFileAction::ImportShow { from, to }.into());
    done.map_err(|why| why.to_string())?;
    if let (Some(places), Some(hub)) = (&screen.platform.home, &screen.platform.hub) {
        places.holds_the_open_song(&hub.borrow());
    }
    Ok(())
}

/// The other computer's `pass` kept, if one was typed.
fn keep_pass(pass: &str) -> Result<(), String> {
    if pass.trim().is_empty() {
        return Ok(());
    }
    crate::standby::keep_pass(pass)
}

/// `width` px wide till it's drawn; `on_back` where another page opened it.
#[component]
pub(crate) fn ShowHere(width: f64, on_back: Option<EventHandler<()>>) -> Element {
    let screen: Screen = use_context();
    let mut refused = use_signal(|| None::<String>);
    let mut report = use_signal(|| None::<ShowReport>);
    let reading = screen.clone();
    use_future(move || {
        let screen = reading.clone();
        async move {
            loop {
                // No show yet, no log: nothing to say of it.
                let read = apart(&screen, |engine| Ok(engine.show_report().ok())).await.ok().flatten();
                if *report.peek() != read {
                    report.set(read);
                }
                futures_timer::Delay::new(REPORT).await;
            }
        }
    });
    let watched = screen.clone();
    let mut slow = (
        None::<f64>,
        ShowModeNow::default(),
        ShowRecordingNow::default(),
        0,
        (Standby::default(), false),
    );
    let page = use_memo(move || {
        // The engine is asked again as often as its levels are.
        let _ = watched.live_beat.read();
        if let Some(hub) = watched.platform.hub.as_ref() {
            let hub = hub.borrow();
            let now = (watched.platform.now_ms)();
            // What's opening holds the song till it's in: what was said stays.
            if !hub.opening_in_window() && slow.0.is_none_or(|at| !(0.0..SLOW_MS).contains(&(now - at))) {
                let engine = hub.engine();
                let since_1970 = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
                let since_1970 = since_1970.map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(i64::MAX));
                slow = (
                    Some(now),
                    engine.show_mode(),
                    engine.show_recording(),
                    since_1970,
                    (engine.standby(), engine.heard_now().playing),
                );
            }
        }
        shown(Given {
            set: watched.set.read().current.is_some(),
            mode: slow.1.clone(),
            recording: slow.2.clone(),
            standby: slow.4.0.clone(),
            playing: slow.4.1,
            report: report(),
            refused: refused(),
            now: slow.3,
        })
    });
    let on_ask = move |ask| {
        let action: actions::Action = match ask {
            Ask::Mode(action) => action.into(),
            Ask::Recording(action) => action.into(),
            Ask::Standby(action) => action.into(),
            Ask::StandBy { main, pass } => {
                if let Err(why) = keep_pass(&pass) {
                    return refused.set(Some(why));
                }
                StandbyAction::StandBy { main: Some(main) }.into()
            }
            Ask::Import(from) => return refused.set(import(&screen, from).err()),
            Ask::Back => return on_back.iter().for_each(|back| back.call(())),
        };
        refused.set(None);
        let screen = screen.clone();
        spawn(async move {
            let by = session::Author::LOCAL;
            let work = move |engine: &studio_engine::Engine| engine.run(actions::Request { by, action }).map_err(|why| why.to_string());
            if let Err(why) = apart(&screen, work).await {
                refused.set(Some(why));
            }
        });
    };
    rsx! {
        ShowPage { shown: page, width, back: on_back.is_some(), on_ask }
    }
}
