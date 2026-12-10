//! The set heard: the web audio engine (`apps/studio-web-engine`, served
//! at `/studio/engine/` by `just web-engine`) as the page's [`ShowPlayer`],
//! for the modes that need sound (Synced, Follow, Full: `?mode=`; Control,
//! the default, fetches none of it). It opens on the first press that plays
//! (the browser lets audio start from a press), its media through Drive's
//! signed URLs (`DriveMedia`; the made-up library's plain ranges), and
//! loads each song's session as the set reaches it. Its playhead is then
//! where the set is; a show link (`?follow=`) has it follow another device's
//! transport. Until it's open, and for the song and the guide it keeps,
//! a [`ClockPlayer`] does the bookkeeping.

use std::cell::RefCell;
use std::rc::Rc;

use project::ProjectAction;
use show_position::{ShowAction, ShowError, ShowPlayer, ShowPosition, SongOf};

use crate::library::Library;
use crate::show::{ClockPlayer, now_ms};

/// Where the engine's module and scripts are served.
pub const ENGINE_BASE: &str = "/studio/engine/";

/// How much engine this page runs (`?mode=`), the Session page's four.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    /// No sound: the set read along with.
    #[default]
    Control,
    /// The references, in time with the show.
    Synced,
    /// Following the show's transport.
    Follow,
    /// The whole session, its own transport.
    Full,
}

impl Mode {
    pub fn named(name: &str) -> Option<Mode> {
        Some(match name.to_ascii_lowercase().as_str() {
            "control" => Mode::Control,
            "synced" => Mode::Synced,
            "follow" => Mode::Follow,
            "full" => Mode::Full,
            _ => return None,
        })
    }

    pub fn hears(self) -> bool {
        self != Mode::Control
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
    opening: bool,
    /// The song whose session the engine holds.
    loaded: Option<SongOf>,
    /// What to do once open and loaded, latest last.
    queued: Vec<ShowAction>,
}

/// The engine, as the set's player.
#[derive(Clone)]
pub struct EnginePlayer {
    clock: Rc<ClockPlayer>,
    engine: Rc<RefCell<Engine>>,
    library: Library,
    media: Media,
    follow: Option<String>,
}

impl EnginePlayer {
    pub fn new(library: Library, media: Media, follow: Option<String>) -> EnginePlayer {
        EnginePlayer { clock: Rc::default(), engine: Rc::default(), library, media, follow }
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

    /// The session of `song`, as JSON for the engine.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code, reason = "only a browser's engine loads it"))]
    fn project_json(&self, song: &SongOf) -> Option<String> {
        let store = &self.library.store;
        let order = crate::library::running_order(store, &setlist::SetlistId(song.setlist.clone()))?;
        let read = crate::library::read_song(store, &order, song.song)?;
        serde_json::to_string(&read.project).ok()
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
            let start = !open && !engine.opening && matches!(action, ShowAction::PlayFrom { .. } | ShowAction::Play | ShowAction::Cue { .. });
            if start {
                engine.opening = true;
            }
            (open, start)
        };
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
                return ShowPosition { seconds, playing, stamp: now_ms(), ..kept };
            }
        }
        let _ = now_ms;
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

    use super::{ENGINE_BASE, EnginePlayer, Media};

    fn words(why: JsValue) -> String {
        why.as_string().or_else(|| why.dyn_ref::<js_sys::Error>().map(|error| String::from(error.message()))).unwrap_or_else(|| format!("{why:?}"))
    }

    fn call(object: &JsValue, name: &str, args: &[JsValue]) -> Result<JsValue, String> {
        let method: Function = Reflect::get(object, &name.into()).map_err(words)?.dyn_into().map_err(|_| format!("no {name}"))?;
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
        let promise: Promise = importer.call1(&JsValue::NULL, &url.into()).map_err(words)?.dyn_into().map_err(|_| "import gave no promise".to_owned())?;
        JsFuture::from(promise).await.map_err(words)
    }

    /// `new Class(args…)`.
    fn construct(module: &JsValue, class: &str, args: &[JsValue]) -> Result<JsValue, String> {
        let class: Function = Reflect::get(module, &class.into()).map_err(words)?.dyn_into().map_err(|_| format!("no {class}"))?;
        Reflect::construct(&class, &args.iter().collect::<js_sys::Array>()).map_err(words)
    }

    /// The engine opened in its own context, then what was asked of it done.
    pub fn open(player: EnginePlayer) {
        wasm_bindgen_futures::spawn_local(async move {
            match opened(&player).await {
                Ok(js) => {
                    said("open");
                    let mut engine = player.engine.borrow_mut();
                    engine.js = Some(js);
                    engine.opening = false;
                }
                Err(why) => {
                    said(&format!("failed: {why}"));
                    let mut engine = player.engine.borrow_mut();
                    engine.opening = false;
                    engine.queued.clear();
                    return;
                }
            }
            drain(player);
        });
    }

    /// The engine's state on the page's root (`data-engine`), for whoever looks.
    fn said(state: &str) {
        if let Some(root) = web_sys::window().and_then(|window| window.document()).and_then(|document| document.document_element()) {
            let _ = root.set_attribute("data-engine", state);
        }
    }

    async fn opened(player: &EnginePlayer) -> Result<JsValue, String> {
        let module = import(&format!("{ENGINE_BASE}studio-engine.js")).await.map_err(|why| format!("the engine isn't served here ({why})"))?;
        let window = web_sys::window().ok_or("no window")?;
        let audio_context: Function = Reflect::get(&window, &"AudioContext".into()).map_err(words)?.dyn_into().map_err(|_| "no AudioContext".to_owned())?;
        let options = Object::new();
        set(&options, "latencyHint", &"interactive".into());
        let context = Reflect::construct(&audio_context, &js_sys::Array::of1(&options)).map_err(words)?;
        let media = match &player.media {
            Media::Drive { api, org } => {
                let options = Object::new();
                set(&options, "api", &api.as_str().into());
                set(&options, "space", &org.as_str().into());
                construct(&module, "DriveMedia", &[options.into()])?
            }
            Media::Plain(base) => construct(&module, "HttpRangeMedia", &[base.as_str().into()])?,
        };
        let open = Object::new();
        set(&open, "context", &context);
        set(&open, "media", &media);
        let origin = window.location().origin().map_err(words)?;
        set(&open, "dist", &format!("{origin}{ENGINE_BASE}").into());
        let class = Reflect::get(&module, &"StudioEngine".into()).map_err(words)?;
        let engine = ask(&class, "open", &[open.into()]).await?;
        let _ = ask(&context, "resume", &[]).await;
        if let Some(url) = &player.follow {
            call(&engine, "follow", &[url.as_str().into()])?;
        }
        Ok(engine)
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
                    if ask(&js, "load", &[project]).await.is_ok() {
                        player.engine.borrow_mut().loaded = Some(song);
                        let _ = ask(&js, "seek", &[wanted.seconds.into()]).await;
                        if wanted.playing {
                            let _ = ask(&js, "play", &[]).await;
                        }
                    }
                    continue;
                }
                let _ = match next {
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
        assert_eq!(Mode::named("Synced"), Some(Mode::Synced));
        assert_eq!(Mode::named("nope"), None);
        assert!(!Mode::Control.hears() && Mode::Full.hears());
    }
}
