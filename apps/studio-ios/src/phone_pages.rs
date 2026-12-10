//! The phone's pages besides Ignition's, routed by the table desktop Home
//! routes by (`launcher_model::phone_page::PhonePage`): Chart and Lyrics,
//! the Session set over the engine in this process (`session_views`), the
//! Signal set over the rig in this process (`rig`). And what plays: the
//! presses that play the set (Listen, Play, the guide, a section's skip)
//! on the engine, where it is now, the song bar that follows it.

use std::time::Duration;

use dioxus::prelude::*;
use launcher_model::navigation::{Tab, Where};
use launcher_model::phone_page::PhonePage;
use launcher_model::{Does, RunningOrder};
use studio_engine::Output;

use crate::engine::{Now, PhoneEngine};
use crate::library::{Folders, SongRead};

/// How often where the set is gets read while it plays, and while not.
const PLAYING_EVERY: Duration = Duration::from_millis(33);
const IDLE_EVERY: Duration = Duration::from_millis(250);

/// The engine (not started) and the rig (not loaded) as contexts, and
/// where the set is now, read as it plays.
pub fn use_engine(folders: &Folders) -> (PhoneEngine, Signal<Now>) {
    let phone = use_context_provider({
        let folders = folders.clone();
        // Tests play on no sound card, keeping time as one would.
        move || PhoneEngine::new(folders, if cfg!(test) { Output::Null } else { Output::SoundCard })
    });
    use_context_provider(crate::rig::PhoneRig::default);
    let mut now = use_signal(Now::default);
    use_future({
        let phone = phone.clone();
        move || {
            let phone = phone.clone();
            async move {
                loop {
                    let read = phone.now();
                    let every = if read.playing { PLAYING_EVERY } else { IDLE_EVERY };
                    if *now.peek() != read {
                        now.set(read);
                    }
                    futures_timer::Delay::new(every).await;
                }
            }
        }
    });
    (phone, now)
}

/// A press that plays: done on the engine, a song's loading off the
/// window's thread (`PhoneEngine::listen_soon`; what it's refused comes
/// back by `PhoneEngine::refusals`). What to say back now (a refusal), or
/// none; `None` from the outer option: not a press that plays.
pub fn act(phone: &PhoneEngine, does: &Does) -> Option<Option<String>> {
    let done = match does {
        Does::Listen { setlist, from, .. } => phone.listen_soon(setlist, *from),
        Does::PlaySetlist { setlist, from, full, .. } => phone.play_set_soon(setlist, *from, *full),
        Does::Guide => phone.toggle_guide(),
        Does::Section(by) => phone.step_section(*by),
        _ => return None,
    };
    Some(done.err().inspect(|why| tracing::warn!(error = %why, "studio-ios: a press that plays was refused")))
}

/// Listen from song `song` of `order` (the launch's `--listen`).
pub fn listen_from(phone: &PhoneEngine, order: Option<&RunningOrder>, song: usize) {
    let Some(order) = order else { return };
    let from = order.songs().get(song).map(|row| row.entry);
    if let Err(why) = phone.listen_soon(&order.id, from) {
        tracing::warn!(error = %why, "studio-ios: --listen was refused");
    }
}

/// `STUDIO_IOS_PROBE=play` (where no finger can press: a build machine's
/// simulator, a desktop run): `press` (Chart's Play, as the transport
/// presses it) two seconds after the window opens, then where the engine
/// is said every half second for twenty: the song, its position, whether
/// it plays, the device it plays on and the frames it has played, and the
/// master's peak (what's heard). Off unless set.
pub fn use_play_probe(phone: &PhoneEngine, press: Callback<()>) {
    let phone = phone.clone();
    use_future(move || {
        let phone = phone.clone();
        async move {
            if std::env::var("STUDIO_IOS_PROBE").ok().as_deref() != Some("play") {
                return;
            }
            futures_timer::Delay::new(Duration::from_secs(2)).await;
            tracing::info!("studio-ios probe: Chart's Play pressed");
            press.call(());
            for _ in 0..40 {
                futures_timer::Delay::new(Duration::from_millis(500)).await;
                let now = phone.now();
                let Some(engine) = phone.started() else {
                    tracing::info!("studio-ios probe: no engine");
                    continue;
                };
                let (status, master) = (engine.device_status(), engine.levels().master());
                tracing::info!(
                    seconds = now.seconds,
                    playing = now.playing,
                    entry = ?now.entry,
                    device = %engine.device_name(),
                    frames = status.frames,
                    xruns = status.xruns,
                    peak = master.peak_left.max(master.peak_right),
                    "studio-ios probe: where the engine is"
                );
            }
        }
    });
}

/// The song the Chart or Lyrics tab shows, moved to the song playing when
/// the set shown is the one loaded and it moved on (desktop Home follows
/// the song playing the same way): `playing`, the song playing's place
/// among the set shown's songs (none: another set, or nothing). The place
/// to go, if it moved.
pub fn follow(at: &Where, playing: Option<usize>) -> Option<Where> {
    if !matches!(at.tab(), Some(Tab::Chart | Tab::Lyrics)) {
        return None;
    }
    let song = playing?;
    (song != at.song).then(|| Where { song, ..at.clone() })
}

/// Where the song `read` shows is, seconds: the engine's place when it
/// has that song of that setlist, else none.
pub fn here(read: Option<&SongRead>, order: Option<&RunningOrder>, now: &Now) -> Option<f64> {
    let entry = read.and_then(|read| read.entry);
    let setlist = order.map(|order| &order.id);
    (entry.is_some() && entry == now.entry && setlist.is_some() && setlist == now.setlist.as_ref()).then_some(now.seconds)
}

/// The song `read` shows to `seconds` (loading it first when another
/// plays, off the window's thread).
pub fn seek(phone: &PhoneEngine, read: Option<&SongRead>, order: Option<&RunningOrder>, seconds: f64) {
    let (Some(entry), Some(setlist)) = (read.and_then(|read| read.entry), order.map(|order| order.id.clone())) else { return };
    let done = phone.seek_soon(&setlist, entry, seconds.max(0.0));
    if let Err(why) = done {
        tracing::warn!(error = %why, "studio-ios: a seek was refused");
    }
}

/// The song bar on Chart and Lyrics: the arrangement's (`progress_view`,
/// the desktop's and the web's), following the engine when it has this
/// song, else at its start; a press on it seeks there (loading the song).
#[component]
pub fn SongProgress(chart: Signal<Option<SongRead>>, order: Signal<Option<RunningOrder>>, now: Signal<Now>) -> Element {
    let phone: PhoneEngine = use_context();
    let project = use_memo(move || chart.read().as_ref().map(|read| read.project.clone()).unwrap_or_default());
    let here = use_memo(move || here(chart.read().as_ref(), order.read().as_ref(), &now.read()));
    let playhead = use_memo(move || here().unwrap_or(0.0) as f32);
    let on_seek = Callback::new(move |seconds: f64| seek(&phone, chart.peek().as_ref(), order.peek().as_ref(), seconds));
    rsx! {
        progress_view::ProgressBar { project, playhead, on_seek, height: "2.25rem".to_owned(), compact: true }
    }
}

/// The page under the Launcher for `tab`, but Ignition's (the app's own):
/// none for the Launcher's own pages.
pub fn page(tab: Option<Tab>, at: &Where, order: Option<&RunningOrder>, read: Option<&SongRead>, width: f64, phone: &PhoneEngine, playhead: f64, onseek: EventHandler<f64>) -> Element {
    match PhonePage::of(tab) {
        PhonePage::Chart | PhonePage::Lyrics => crate::app::sheet_page(tab, read, width, playhead, onseek),
        PhonePage::Session(page) => {
            let song = order.and_then(|order| order.songs().get(at.song).map(|row| (order.id.clone(), row.entry)));
            match song {
                Some((setlist, entry)) => rsx! { crate::session_views::SessionPageView { page, setlist, entry, phone: phone.clone() } },
                None => rsx! {
                    div { "data-home-session": "none", style: "flex:1; display:flex; align-items:center; justify-content:center; padding:24px 24px 120px; color:#9aa0aa; font:14px system-ui, sans-serif;",
                        "No song to open."
                    }
                },
            }
        }
        PhonePage::Rig(page) => rsx! { crate::rig::RigPageView { page } },
        PhonePage::Launcher | PhonePage::Lights(_) | PhonePage::None => rsx! {},
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use launcher_model::navigation::{Opened, Place};
    use setlist::SetlistId;

    #[test]
    fn chart_follows_the_song_playing_in_the_set_shown_and_nothing_else() {
        let at = Where { tab: Some(Tab::Chart), ..Where::at(Place::Setlists).push(Opened::Setlist(SetlistId("set".into()))) };
        assert_eq!(follow(&at, Some(1)).map(|next| next.song), Some(1));
        assert_eq!(follow(&at, Some(0)), None, "on it already");
        assert_eq!(follow(&at, None), None, "another set, or nothing playing: stays");
        let overview = Where { tab: Some(Tab::Overview), ..at };
        assert_eq!(follow(&overview, Some(1)), None, "only Chart and Lyrics follow");
    }
}
