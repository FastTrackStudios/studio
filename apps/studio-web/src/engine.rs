//! The set heard: the web audio engine (`apps/studio-web/engine-assembly`, served
//! at `<base>/engine/` by `just web-engine`) as the page's [`ShowPlayer`],
//! for the modes that need sound (Synced, Follow, Full: the Session page's
//! switch, or `?mode=`; Control, the default, fetches none of it). It opens on the first press that plays
//! (the browser lets audio start from a press), its media through Drive's
//! signed URLs (`DriveMedia`; the made-up library's plain ranges), and
//! loads each song's session as the set reaches it. Its playhead is then
//! where the set is; a show link (`?follow=`) has it follow another device's
//! transport. Until it's open, and for the song and the guide it keeps,
//! a [`ClockPlayer`] does the bookkeeping. In an app that hears only each
//! song's reference (Ignition, FastTrackStudio) the clock leads throughout:
//! the lights and the chart go on whether or not the sound can, and the
//! sound is brought to where they are ([`leads`]).

#![cfg_attr(
    not(all(feature = "session-pages", feature = "signal-pages")),
    allow(
        dead_code,
        reason = "the engine's controls are the Session views' (edits, closing) and Signal's (its input's track): a page without either opens less of it"
    )
)]

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

use launcher_model::device_mode::Mode;
use project::ProjectAction;
use show_position::{ShowAction, ShowError, ShowPlayer, ShowPosition, SongOf};

use crate::library::Library;
use crate::show::{ClockPlayer, now_ms};

/// Where the engine's module and scripts are served.
pub fn engine_base() -> String {
    format!("{}/engine/", crate::browser::app())
}

/// A mode by the name the switch gives it, any case (`?mode=`).
pub fn mode_named(name: &str) -> Option<Mode> {
    Mode::ALL.into_iter().find(|mode| mode.name().eq_ignore_ascii_case(name))
}

/// The media id of an item's `source` in the song whose folder is `folder`
/// (its Drive tree path): the Drive tree path of the file (`source` names
/// it from the song's folder, as the desktop writes it), whose hash is
/// signed; on plain ranges, the file's name under the media URL.
pub fn media_id(folder: &str, source: &str, plain: bool) -> String {
    let source = source.trim_start_matches("./");
    if plain {
        return source.rsplit('/').next().unwrap_or(source).to_owned();
    }
    let mut parts: Vec<&str> = folder.split('/').filter(|part| !part.is_empty()).collect();
    for part in source.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}

/// Each audio item's `source` in `project` (as JSON) made `id(source)`.
pub fn rename_media(project: &mut serde_json::Value, id: &dyn Fn(&str) -> String) {
    match project {
        serde_json::Value::Array(values) => values.iter_mut().for_each(|value| rename_media(value, id)),
        serde_json::Value::Object(object) => {
            if object.get("kind").and_then(serde_json::Value::as_str) == Some("audio")
                && let Some(source) = object.get_mut("data").and_then(|data| data.get_mut("source"))
                && let Some(named) = source.as_str()
            {
                *source = serde_json::Value::String(id(named));
            }
            object.values_mut().for_each(|value| rename_media(value, id));
        }
        _ => {}
    }
}

/// How the engine reaches its media.
#[derive(Debug, Clone, PartialEq)]
pub enum Media {
    /// Drive's API at this base, the org's files signed.
    Drive { api: String, org: String },
    /// Plain range requests under a URL (the made-up library).
    Plain(String),
}

/// The engine as it opens: nothing yet, opening, open.
#[derive(Default)]
struct Engine {
    #[cfg(target_arch = "wasm32")]
    js: Option<wasm_bindgen::JsValue>,
    /// What it sounds through, made in the press that plays.
    #[cfg(target_arch = "wasm32")]
    context: Option<wasm_bindgen::JsValue>,
    /// When the sound was brought to the clock last, on the page's clock.
    #[cfg(target_arch = "wasm32")]
    brought: Option<f64>,
    opening: bool,
    /// The song whose session the engine holds.
    loaded: Option<SongOf>,
    /// What to do once open and loaded, latest last.
    queued: Vec<ShowAction>,
    /// Edits made on every session loaded: the page's inputs (Signal's track).
    inputs: Vec<ProjectAction>,
    /// Let go: nothing more is done.
    closed: bool,
    /// Why it didn't open.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code, reason = "only a browser opens it"))]
    failed: Option<String>,
}

/// Further from the clock than this (seconds), the sound is brought to it.
#[cfg(any(test, target_arch = "wasm32"))]
const APART: f64 = 0.2;
/// How long the sound has to get there before it's brought again, ms.
#[cfg(target_arch = "wasm32")]
const BRINGING: f64 = 3_000.0;

/// Who says where a song heard by its reference is.
#[cfg(any(test, target_arch = "wasm32"))]
#[derive(Debug, Clone, Copy, PartialEq)]
enum Leads {
    /// The sound: it plays where the clock has it.
    Sound(f64),
    /// The clock: the sound isn't there yet, or can't play.
    Clock,
    /// The clock, and the sound is to be brought to it.
    ClockAndBring,
}

/// The clock at `clock` seconds and playing or not; the sound at `sound`,
/// playing or not, `None` where the browser holds it.
#[cfg(any(test, target_arch = "wasm32"))]
fn leads(clock: (f64, bool), sound: Option<(f64, bool)>) -> Leads {
    match (clock, sound) {
        ((at, true), Some((heard, true))) if (at - heard).abs() <= APART => Leads::Sound(heard),
        ((_, true), Some(_)) => Leads::ClockAndBring,
        _ => Leads::Clock,
    }
}

/// The engine, as the set's player.
#[derive(Clone)]
pub struct EnginePlayer {
    clock: Rc<ClockPlayer>,
    engine: Rc<RefCell<Engine>>,
    library: Library,
    media: Media,
    follow: Option<String>,
    /// Only each song's reference is heard, never its stems.
    references: bool,
}

impl EnginePlayer {
    pub fn new(library: Library, media: Media, follow: Option<String>, references: bool) -> EnginePlayer {
        EnginePlayer {
            clock: Rc::default(),
            engine: Rc::default(),
            library,
            media,
            follow,
            references,
        }
    }

    /// Where project edits go on the engine's copy (the views' edits).
    pub fn forward(&self) -> Rc<dyn Fn(&ProjectAction)> {
        let engine = self.engine.clone();
        Rc::new(move |action: &ProjectAction| {
            #[cfg(target_arch = "wasm32")]
            if let Some(js) = engine.borrow().js.clone() {
                web::act(&js, action);
            }
            #[cfg(not(target_arch = "wasm32"))]
            let _ = (&engine, action);
        })
    }

    /// Each strip's meter as the engine last said it; none before it's open.
    #[cfg(feature = "session-pages")]
    pub fn levels(&self) -> Vec<(mixer::StripId, mixer::Levels)> {
        #[cfg(target_arch = "wasm32")]
        if let Some(js) = &self.engine.borrow().js {
            return web::levels(js);
        }
        Vec::new()
    }

    /// The session of `song`, as JSON for the engine, each item's media
    /// named by its id ([`media_id`]).
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code, reason = "only a browser's engine loads it"))]
    fn project_json(&self, song: &SongOf) -> Option<String> {
        let store = &self.library.store;
        let order = crate::library::running_order(store, &setlist::SetlistId(song.setlist.clone()))?;
        let read = crate::library::read_song(store, &order, song.song)?;
        let folder = match &order.songs().get(song.song)?.what {
            launcher_model::RowKind::Song { folder: Some(folder), .. } => crate::library::doc_path(std::path::Path::new(folder))
                .map(|path| path.0)
                .unwrap_or_default(),
            _ => String::new(),
        };
        let plain = matches!(self.media, Media::Plain(_));
        let song = if self.references {
            Cow::Owned(reference_playback::reference_playback(&read.project, |kind| matches!(kind, "audio" | "midi"), false))
        } else {
            Cow::Borrowed(&read.project)
        };
        let mut project = serde_json::to_value(&*song).ok()?;
        rename_media(&mut project, &|source| media_id(&folder, source, plain));
        serde_json::to_string(&project).ok()
    }

    /// The sound brought to where the clock is, unless it's on its way.
    #[cfg(target_arch = "wasm32")]
    fn bring(&self) {
        let now = now_ms();
        let mut engine = self.engine.borrow_mut();
        let waits = !engine.queued.is_empty() || engine.brought.is_some_and(|last| now - last < BRINGING);
        if !waits {
            engine.brought = Some(now);
            engine.queued.push(ShowAction::Play);
            drop(engine);
            web::drain(self.clone());
        }
    }

    /// The engine let go: stopped, its context closed.
    pub fn close(&self) {
        let mut engine = self.engine.borrow_mut();
        engine.closed = true;
        engine.queued.clear();
        #[cfg(target_arch = "wasm32")]
        if let Some(js) = engine.js.take() {
            web::close(&js);
        }
    }

    /// `actions` made on the session loaded now and on every one after
    /// (an input's track: Signal's rig heard through it).
    pub fn keep_inputs(&self, actions: Vec<ProjectAction>) {
        #[cfg(target_arch = "wasm32")]
        if let (Some(js), true) = (self.engine.borrow().js.clone(), self.engine.borrow().loaded.is_some()) {
            actions.iter().for_each(|action| web::act(&js, action));
        }
        self.engine.borrow_mut().inputs = actions;
    }

    /// The engine's page-side object once open, opened now if it isn't
    /// (a press made this happen: the browser lets audio start).
    ///
    /// # Errors
    ///
    /// It didn't open (why), or was let go.
    #[cfg(target_arch = "wasm32")]
    pub async fn opened(&self) -> Result<wasm_bindgen::JsValue, String> {
        let start = {
            let mut engine = self.engine.borrow_mut();
            let start = engine.js.is_none() && !engine.opening && !engine.closed;
            if start {
                engine.opening = true;
            }
            start
        };
        if start {
            web::open(self.clone());
        }
        loop {
            {
                let engine = self.engine.borrow();
                if let Some(js) = &engine.js {
                    return Ok(js.clone());
                }
                if engine.closed {
                    return Err("the engine was let go".into());
                }
                if !engine.opening {
                    return Err(engine.failed.clone().unwrap_or_else(|| "the engine didn't open".into()));
                }
            }
            crate::browser::next_frame().await;
        }
    }
}

impl ShowPlayer for EnginePlayer {
    fn act(&self, action: &ShowAction) -> Result<(), ShowError> {
        self.clock.act(action)?;
        let opened = {
            let mut engine = self.engine.borrow_mut();
            engine.queued.push(action.clone());
            #[cfg(target_arch = "wasm32")]
            let open = engine.js.is_some();
            #[cfg(not(target_arch = "wasm32"))]
            let open = false;
            let start = !open
                && !engine.opening
                && !engine.closed
                && matches!(action, ShowAction::PlayFrom { .. } | ShowAction::Play | ShowAction::Cue { .. });
            if start {
                engine.opening = true;
            }
            (open, start)
        };
        #[cfg(target_arch = "wasm32")]
        if matches!(action, ShowAction::PlayFrom { .. } | ShowAction::Play) {
            // In the press: a browser that held the sound lets it go on.
            web::resume(&self.engine.borrow().context);
        }
        #[cfg(target_arch = "wasm32")]
        match opened {
            (true, _) => web::drain(self.clone()),
            (false, true) => web::open(self.clone()),
            _ => {}
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = opened;
        Ok(())
    }

    fn position(&self) -> ShowPosition {
        let kept = self.clock.position();
        #[cfg(target_arch = "wasm32")]
        {
            let engine = self.engine.borrow();
            if let (Some(js), true) = (&engine.js, engine.loaded.is_some() && engine.loaded == kept.song)
                && let Some((seconds, playing)) = web::playhead(js)
            {
                let heard = |seconds, playing, kept| ShowPosition {
                    seconds,
                    playing,
                    stamp: now_ms(),
                    ..kept
                };
                if !self.references {
                    return heard(seconds, playing, kept);
                }
                let sound = web::runs(js).then_some((seconds, playing));
                drop(engine);
                return match leads((kept.at(now_ms()), kept.playing), sound) {
                    Leads::Sound(seconds) => heard(seconds, true, kept),
                    Leads::Clock => kept,
                    Leads::ClockAndBring => {
                        self.bring();
                        kept
                    }
                };
            }
        }
        kept
    }
}

#[cfg(target_arch = "wasm32")]
mod web {
    //! The page's side of `web/engine/js/studio-engine.js`.

    use js_sys::{Function, Object, Promise, Reflect};
    use project::ProjectAction;
    use show_position::{ShowAction, ShowPlayer as _};
    use wasm_bindgen::prelude::*;
    use wasm_bindgen_futures::JsFuture;

    use super::{EnginePlayer, Media, engine_base, now_ms};

    fn words(why: JsValue) -> String {
        why.as_string()
            .or_else(|| why.dyn_ref::<js_sys::Error>().map(|error| String::from(error.message())))
            .unwrap_or_else(|| format!("{why:?}"))
    }

    fn call(object: &JsValue, name: &str, args: &[JsValue]) -> Result<JsValue, String> {
        let method: Function = Reflect::get(object, &name.into())
            .map_err(words)?
            .dyn_into()
            .map_err(|_| format!("no {name}"))?;
        method.apply(object, &args.iter().collect::<js_sys::Array>()).map_err(words)
    }

    async fn ask(object: &JsValue, name: &str, args: &[JsValue]) -> Result<JsValue, String> {
        let answer = call(object, name, args)?;
        match answer.dyn_into::<Promise>() {
            Ok(promise) => JsFuture::from(promise).await.map_err(words),
            Err(plain) => Ok(plain),
        }
    }

    fn set(object: &Object, key: &str, value: &JsValue) {
        let _ = Reflect::set(object, &key.into(), value);
    }

    async fn import(url: &str) -> Result<JsValue, String> {
        let importer = Function::new_with_args("url", "return import(url)");
        let promise: Promise = importer
            .call1(&JsValue::NULL, &url.into())
            .map_err(words)?
            .dyn_into()
            .map_err(|_| "import gave no promise".to_owned())?;
        JsFuture::from(promise).await.map_err(words)
    }

    /// `new Class(args…)`.
    fn construct(module: &JsValue, class: &str, args: &[JsValue]) -> Result<JsValue, String> {
        let class: Function = Reflect::get(module, &class.into())
            .map_err(words)?
            .dyn_into()
            .map_err(|_| format!("no {class}"))?;
        Reflect::construct(&class, &args.iter().collect::<js_sys::Array>()).map_err(words)
    }

    /// The engine opened in its own context, then what was asked of it done.
    /// The context is made here, in the press: a browser lets audio start from one.
    pub fn open(player: EnginePlayer) {
        let made = context();
        if let Ok(context) = &made {
            let context = Some(context.clone());
            resume(&context);
            player.engine.borrow_mut().context = context;
        }
        wasm_bindgen_futures::spawn_local(async move {
            let engine = match made {
                Ok(context) => opened(&player, &context).await,
                Err(why) => Err(why),
            };
            match engine {
                Ok(js) => {
                    let mut engine = player.engine.borrow_mut();
                    engine.opening = false;
                    // Let go while it opened: closed again at once.
                    if engine.closed {
                        close(&js);
                        return;
                    }
                    said("open");
                    engine.js = Some(js);
                }
                Err(why) => {
                    said(&format!("failed: {why}"));
                    let mut engine = player.engine.borrow_mut();
                    engine.opening = false;
                    engine.failed = Some(why);
                    engine.queued.clear();
                    return;
                }
            }
            drain(player);
        });
    }

    /// The engine's state on the page's root (`data-engine`), for whoever looks.
    fn said(state: &str) {
        if let Some(root) = web_sys::window()
            .and_then(|window| window.document())
            .and_then(|document| document.document_element())
        {
            let _ = root.set_attribute("data-engine", state);
        }
    }

    /// A context to sound through.
    fn context() -> Result<JsValue, String> {
        let window = web_sys::window().ok_or("no window")?;
        let audio_context: Function = Reflect::get(&window, &"AudioContext".into())
            .map_err(words)?
            .dyn_into()
            .map_err(|_| "no AudioContext".to_owned())?;
        let options = Object::new();
        set(&options, "latencyHint", &"interactive".into());
        Reflect::construct(&audio_context, &js_sys::Array::of1(&options)).map_err(words)
    }

    /// The context asked to sound, if there is one: it does when the browser lets it.
    pub fn resume(context: &Option<JsValue>) {
        if let Some(context) = context {
            let _ = call(context, "resume", &[]);
        }
    }

    /// Whether the browser gives the engine its sound now.
    pub fn runs(js: &JsValue) -> bool {
        Reflect::get(js, &"context".into())
            .and_then(|context| Reflect::get(&context, &"state".into()))
            .is_ok_and(|state| state.as_string().as_deref() == Some("running"))
    }

    async fn opened(player: &EnginePlayer, context: &JsValue) -> Result<JsValue, String> {
        let module = import(&format!("{}studio-engine.js", engine_base()))
            .await
            .map_err(|why| format!("the engine isn't served here ({why})"))?;
        let media = match &player.media {
            Media::Drive { api, org } => {
                let options = Object::new();
                set(&options, "api", &api.as_str().into());
                set(&options, "space", &org.as_str().into());
                // An id is a tree path: signed by the hash Drive lists for it.
                let hashes = player.library.hashes.clone();
                let source = Closure::<dyn Fn(JsValue) -> JsValue>::new(move |id: JsValue| {
                    let id = id.as_string().unwrap_or_default();
                    let body = Object::new();
                    let hash = drive_access::DocPath::new(&id).and_then(|path| hashes.borrow().get(&path).cloned());
                    match hash {
                        Some(hash) => set(&body, "hash", &hash.into()),
                        None => set(&body, "hash", &id.into()),
                    }
                    body.into()
                });
                set(&options, "source", source.as_ref());
                source.forget();
                construct(&module, "DriveMedia", &[options.into()])?
            }
            Media::Plain(base) => construct(&module, "HttpRangeMedia", &[base.as_str().into()])?,
        };
        let open = Object::new();
        set(&open, "context", context);
        set(&open, "media", &media);
        let origin = web_sys::window().ok_or("no window")?.location().origin().map_err(words)?;
        set(&open, "dist", &format!("{origin}{}", engine_base()).into());
        let class = Reflect::get(&module, &"StudioEngine".into()).map_err(words)?;
        let engine = ask(&class, "open", &[open.into()]).await?;
        if let Some(url) = &player.follow {
            call(&engine, "follow", &[url.as_str().into()])?;
        }
        Ok(engine)
    }

    /// The sound brought to where the clock is, which goes on meanwhile:
    /// that place's sound fetched, then sought again and played.
    async fn join(player: &EnginePlayer, js: &JsValue) {
        let here = || player.clock.position().at(now_ms()).max(0.0);
        player.engine.borrow_mut().brought = Some(now_ms());
        let _ = ask(js, "seek", &[here().into()]).await;
        let _ = ask(js, "settled", &[]).await;
        if player.clock.position().playing {
            let _ = ask(js, "seek", &[here().into()]).await;
        }
        // Asked again: it may have been paused while that place was sought.
        if player.clock.position().playing {
            let _ = ask(js, "play", &[]).await;
        }
        player.engine.borrow_mut().brought = Some(now_ms());
    }

    /// What was asked while it opened or loaded, done in order.
    pub fn drain(player: EnginePlayer) {
        wasm_bindgen_futures::spawn_local(async move {
            loop {
                let (js, next) = {
                    let mut engine = player.engine.borrow_mut();
                    let Some(js) = engine.js.clone() else { return };
                    if engine.queued.is_empty() {
                        return;
                    }
                    (js, engine.queued.remove(0))
                };
                let wanted = player.clock.position();
                // The song the set is on now, its session loaded first.
                if let Some(song) = wanted.song.clone()
                    && player.engine.borrow().loaded.as_ref() != Some(&song)
                    && let Some(json) = player.project_json(&song)
                    && let Ok(project) = js_sys::JSON::parse(&json)
                {
                    if player.references {
                        // The song before is over, however long this one takes to come.
                        let _ = ask(&js, "stop", &[]).await;
                    }
                    if ask(&js, "load", &[project]).await.is_ok() {
                        player.engine.borrow_mut().loaded = Some(song);
                        let inputs = player.engine.borrow().inputs.clone();
                        inputs.iter().for_each(|action| act(&js, action));
                        if player.references {
                            // What was pressed meanwhile the clock has done already.
                            player.engine.borrow_mut().queued.retain(|action| matches!(action, ShowAction::Guide { .. }));
                            join(&player, &js).await;
                            continue;
                        }
                        let _ = ask(&js, "seek", &[wanted.seconds.into()]).await;
                        if wanted.playing {
                            let _ = ask(&js, "play", &[]).await;
                        }
                    }
                    continue;
                }
                let _ = match next {
                    ShowAction::PlayFrom { .. } | ShowAction::Play | ShowAction::Seek { .. } if player.references => {
                        join(&player, &js).await;
                        Ok(JsValue::NULL)
                    }
                    ShowAction::PlayFrom { seconds, .. } => {
                        let _ = ask(&js, "seek", &[seconds.into()]).await;
                        ask(&js, "play", &[]).await
                    }
                    ShowAction::Cue { seconds, .. } | ShowAction::Seek { seconds } => ask(&js, "seek", &[seconds.into()]).await,
                    ShowAction::Play => ask(&js, "play", &[]).await,
                    ShowAction::Pause => ask(&js, "stop", &[]).await,
                    ShowAction::Guide { on } => {
                        let command = Object::new();
                        let transport = Object::new();
                        set(&transport, "action", &"set_metronome".into());
                        set(&transport, "on", &on.into());
                        set(&command, "transport", &transport);
                        ask(&js, "command", &[command.into()]).await
                    }
                    ShowAction::Ended { .. } => Ok(JsValue::NULL),
                };
            }
        });
    }

    /// The engine stopped and its context closed.
    pub fn close(js: &JsValue) {
        let _ = call(js, "stop", &[]);
        if let Ok(context) = Reflect::get(js, &"context".into()) {
            let _ = call(&context, "close", &[]);
        }
        said("closed");
    }

    /// Where the engine's transport is: seconds, playing.
    pub fn playhead(js: &JsValue) -> Option<(f64, bool)> {
        let head = call(js, "playhead", &[]).ok()?;
        if head.is_null() || head.is_undefined() {
            return None;
        }
        let seconds = Reflect::get(&head, &"seconds".into()).ok()?.as_f64()?;
        let playing = Reflect::get(&head, &"playing".into()).ok()?.as_bool().unwrap_or(false);
        Some((seconds, playing))
    }

    /// An edit on the engine's copy of the session.
    /// The meters in the engine's last report (`studio-engine.js`'s `report`).
    #[cfg(feature = "session-pages")]
    pub fn levels(js: &JsValue) -> Vec<(mixer::StripId, mixer::Levels)> {
        #[derive(serde::Deserialize)]
        struct Heard {
            master: mixer::Levels,
            tracks: std::collections::BTreeMap<u64, mixer::Levels>,
        }
        let heard = Reflect::get(js, &"report".into()).ok().filter(JsValue::is_object);
        let text = heard
            .and_then(|report| js_sys::JSON::stringify(&report).ok())
            .and_then(|text| text.as_string());
        let Some(Heard { master, tracks }) = text.and_then(|text| serde_json::from_str(&text).ok()) else {
            return Vec::new();
        };
        let tracks = tracks
            .into_iter()
            .map(|(id, levels)| (mixer::StripId::Track(track::TrackId(id)), levels));
        std::iter::once((mixer::StripId::MASTER, master)).chain(tracks).collect()
    }

    pub fn act(js: &JsValue, action: &ProjectAction) {
        if let Ok(json) = serde_json::to_string(action)
            && let Ok(action) = js_sys::JSON::parse(&json)
        {
            let _ = call(js, "act", &[action]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_are_named_as_the_session_page_names_them_and_only_control_is_silent() {
        assert_eq!(mode_named("synced"), Some(Mode::Synced));
        assert_eq!(mode_named("nope"), None);
        let opens = |mode| {
            launcher_model::device_mode::DeviceMode {
                mode,
                ..Default::default()
            }
            .opens_audio()
        };
        assert!(!opens(Mode::Control) && opens(Mode::Full));
    }

    #[test]
    fn the_lights_go_on_by_the_clock_until_the_sound_is_where_they_are() {
        let clock = (12.0, true);
        assert_eq!(leads(clock, Some((11.95, true))), Leads::Sound(11.95));
        // Still opening or loading; held by the browser; never opened.
        assert_eq!(leads(clock, Some((0.0, false))), Leads::ClockAndBring);
        assert_eq!(leads(clock, None), Leads::Clock);
        // Behind after the browser held it, or a press moved the song.
        assert_eq!(leads(clock, Some((4.0, true))), Leads::ClockAndBring);
        // Paused, the clock's place, though the sound's last report says it plays.
        assert_eq!(leads((12.0, false), Some((12.1, true))), Leads::Clock);
    }

    #[test]
    fn an_items_media_is_named_from_its_songs_folder() {
        assert_eq!(
            media_id("Studio/Songs/Paper Boats", "Media/drums.wav", false),
            "Studio/Songs/Paper Boats/Media/drums.wav"
        );
        assert_eq!(
            media_id("Studio/Songs/Paper Boats", "../Shared/click.wav", false),
            "Studio/Songs/Shared/click.wav"
        );
        assert_eq!(
            media_id("Studio/Songs/Paper Boats", "Media/drums.wav", true),
            "drums.wav",
            "plain ranges: the file under the media URL"
        );
        let mut project =
            serde_json::json!({"items": [{"kind": "audio", "data": {"source": "Media/a.wav"}}, {"kind": "midi", "data": {"source": "x"}}]});
        rename_media(&mut project, &|source| format!("S/{source}"));
        assert_eq!(project["items"][0]["data"]["source"], "S/Media/a.wav");
        assert_eq!(project["items"][1]["data"]["source"], "x", "only audio items' media");
    }
}
