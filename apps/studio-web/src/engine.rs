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
//! song's reference (Ignition, FastTrackStudio) the clock is the set
//! throughout: the lights and the chart go on whether or not the sound can,
//! and the sound is kept where they are ([`astray`]).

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
use crate::show::ClockPlayer;
#[cfg(target_arch = "wasm32")]
use crate::show::now_ms;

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
    /// The reference is being brought to the clock; and it's to be once more after.
    #[cfg(target_arch = "wasm32")]
    bringing: bool,
    #[cfg(target_arch = "wasm32")]
    again: bool,
    /// When it was brought last, on the page's clock.
    #[cfg(target_arch = "wasm32")]
    brought: f64,
    opening: bool,
    /// What was asked is being done ([`web::drain`]).
    #[cfg(target_arch = "wasm32")]
    draining: bool,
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

/// Further from the clock than this (seconds), the reference is brought to it.
#[cfg(any(test, target_arch = "wasm32"))]
const APART: f64 = 0.2;
/// How long the reference has to settle once brought, before it's looked at again, ms.
#[cfg(target_arch = "wasm32")]
const SETTLING: f64 = 2_000.0;

/// Whether the reference isn't where the clock is, each at its seconds and
/// playing or not; `None`: the engine hasn't the clock's song.
#[cfg(any(test, target_arch = "wasm32"))]
fn astray((at, plays): (f64, bool), sound: Option<(f64, bool)>) -> bool {
    match sound {
        Some((heard, true)) => !plays || (at - heard).abs() > APART,
        Some((_, false)) | None => plays,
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
        let at = match &order.songs().get(song.song)?.what {
            launcher_model::RowKind::Song { folder: Some(folder), .. } => Some(std::path::Path::new(folder)),
            _ => None,
        };
        if read.project == project::ProjectState::default()
            && (self.references || at.is_some_and(|folder| crate::library::is_coming(store, folder)))
        {
            // Its session hasn't come yet: asked for again until it has.
            return None;
        }
        let folder = at.and_then(crate::library::doc_path).map(|path| path.0).unwrap_or_default();
        let plain = matches!(self.media, Media::Plain(_));
        let song = if self.references {
            Cow::Owned(reference_playback::reference_playback(
                &read.project,
                |kind| matches!(kind, "audio" | "midi"),
                false,
            ))
        } else {
            Cow::Borrowed(&read.project)
        };
        let mut project = serde_json::to_value(&*song).ok()?;
        rename_media(&mut project, &|source| media_id(&folder, source, plain));
        serde_json::to_string(&project).ok()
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
            // A reference goes by the clock, which has done it.
            if !self.references {
                engine.queued.push(action.clone());
            }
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
            (true, _) if self.references => web::bring(self.clone()),
            (true, _) => web::drain(self.clone()),
            (false, true) => web::open(self.clone()),
            _ => {}
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = opened;
        Ok(())
    }

    fn position(&self) -> ShowPosition {
        #[cfg(target_arch = "wasm32")]
        let cut_off = web::cut_off(&self.engine.borrow().context);
        #[cfg(target_arch = "wasm32")]
        if cut_off && !self.references && self.clock.position().playing {
            // It doesn't burst out by itself minutes later: Play goes on.
            let _ = self.act(&ShowAction::Pause);
        }
        let kept = self.clock.position();
        #[cfg(target_arch = "wasm32")]
        if self.references {
            web::keep_up(self, &kept);
        } else {
            let engine = self.engine.borrow();
            if let (Some(js), true) = (&engine.js, engine.loaded.is_some() && engine.loaded == kept.song)
                && let Some((seconds, playing)) = web::playhead(js)
            {
                return ShowPosition {
                    seconds,
                    playing: playing && !cut_off,
                    stamp: now_ms(),
                    ..kept
                };
            }
        }
        kept
    }

    fn renumbered(&self, to: usize) {
        let was = self.clock.position().song;
        self.clock.renumbered(to);
        let mut engine = self.engine.borrow_mut();
        // The session it holds is that song's still.
        if engine.loaded.is_some() && engine.loaded == was {
            engine.loaded = self.clock.position().song;
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod web {
    //! The page's side of `web/engine/js/studio-engine.js`.

    use js_sys::{Function, Object, Promise, Reflect};
    use project::ProjectAction;
    use show_position::{ShowAction, ShowPlayer as _, ShowPosition, SongOf};
    use wasm_bindgen::prelude::*;
    use wasm_bindgen_futures::JsFuture;

    /// The longest a place's sound is waited for before it plays with what is here.
    const FETCHING: std::time::Duration = std::time::Duration::from_secs(4);

    use super::{EnginePlayer, Media, SETTLING, astray, engine_base, now_ms};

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
                Ok(context) => match opened(&player, &context).await {
                    Ok(engine) => Ok(engine),
                    Err(why) => {
                        // The next press makes one of its own; a browser allows only a few.
                        player.engine.borrow_mut().context = None;
                        let _ = call(&context, "close", &[]);
                        Err(why)
                    }
                },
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
            match player.references {
                true => bring(player),
                false => drain(player),
            }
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
        let context = Reflect::construct(&audio_context, &js_sys::Array::of1(&options)).map_err(words)?;
        // Without it, a sound the browser takes waits for a press.
        let _ = Function::new_with_args("context", GOES_ON).call1(&JsValue::NULL, &context);
        Ok(context)
    }

    /// The browser takes a page's sound (a call, another app) and gives
    /// nothing back unasked: asked for five seconds, then left until a press.
    const GOES_ON: &str = "
        let since = null;
        const over = () => performance.now() - since > 5000;
        const ask = () => {
            if (since === null || over() || context.state === 'closed') return;
            const resumed = context.resume();
            if (resumed && resumed.catch) resumed.catch(() => {});
            setTimeout(ask, 500);
        };
        context.addEventListener('statechange', () => {
            if (context.state === 'running' || context.state === 'closed') since = null;
            else if (since === null) { since = performance.now(); setTimeout(ask, 0); }
        });
        context.pressed = () => { if (since !== null) { since = performance.now(); ask(); } };
        context.cutOff = () => since !== null && over();
    ";

    /// Whether the browser took the sound, too long ago for it to go on by itself.
    pub fn cut_off(context: &Option<JsValue>) -> bool {
        context
            .as_ref()
            .and_then(|context| call(context, "cutOff", &[]).ok())
            .is_some_and(|cut| cut.is_truthy())
    }

    /// The context asked to sound, if there is one: it does when the browser lets it.
    pub fn resume(context: &Option<JsValue>) {
        if let Some(context) = context {
            let _ = call(context, "resume", &[]);
            let _ = call(context, "pressed", &[]);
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
                let fresh = Closure::<dyn Fn() -> Promise>::new(|| {
                    wasm_bindgen_futures::future_to_promise(async {
                        let token = studio_web_assembly::sign_in::fresh_token(60_000.0).await;
                        Ok(token.map_or(JsValue::NULL, JsValue::from))
                    })
                });
                set(&options, "fresh", fresh.as_ref());
                fresh.forget();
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
        let _ = ask(context, "resume", &[]).await;
        if let Some(url) = &player.follow {
            call(&engine, "follow", &[url.as_str().into()])?;
        }
        Ok(engine)
    }

    /// The reference brought to the clock if it strayed (loaded late, held
    /// by the device, its session only now here); looked at with every frame.
    pub fn keep_up(player: &EnginePlayer, clock: &ShowPosition) {
        let strayed = {
            let engine = player.engine.borrow();
            let Some(js) = engine.js.as_ref().filter(|js| runs(js)) else {
                return;
            };
            let now = now_ms();
            !engine.bringing && now - engine.brought > SETTLING && astray((clock.at(now), clock.playing), heard(&engine, js, clock))
        };
        if strayed {
            bring(player.clone());
        }
    }

    /// Where the reference is, if the engine has the clock's song.
    fn heard(engine: &super::Engine, js: &JsValue, clock: &ShowPosition) -> Option<(f64, bool)> {
        (engine.loaded.is_some() && engine.loaded == clock.song).then(|| playhead(js))?
    }

    /// The reference brought to where the clock is: its song, its place,
    /// playing or not. One at a time; asked meanwhile, once more after.
    pub fn bring(player: EnginePlayer) {
        let js = {
            let mut engine = player.engine.borrow_mut();
            let Some(js) = engine.js.clone() else { return };
            if engine.bringing {
                engine.again = true;
                return;
            }
            engine.bringing = true;
            js
        };
        wasm_bindgen_futures::spawn_local(async move {
            loop {
                player.engine.borrow_mut().again = false;
                brought(&player, &js).await;
                let mut engine = player.engine.borrow_mut();
                engine.brought = now_ms();
                engine.bringing = engine.again && !engine.closed;
                if !engine.bringing {
                    return;
                }
            }
        });
    }

    /// Once through [`bring`]: whatever is pressed meanwhile is the next time's.
    async fn brought(player: &EnginePlayer, js: &JsValue) {
        let clock = || player.clock.position();
        let here = || JsValue::from(clock().at(now_ms()).max(0.0));
        let wanted = clock();
        let same = |song: &SongOf| clock().song.as_ref() == Some(song);
        let Some(song) = wanted.song.clone() else { return };
        if player.engine.borrow().loaded.as_ref() != Some(&song) {
            // The song before is over, however long this one takes to come.
            let _ = ask(js, "stop", &[]).await;
            let Some(project) = player.project_json(&song).and_then(|json| js_sys::JSON::parse(&json).ok()) else {
                return;
            };
            if ask(js, "load", &[project]).await.is_err() {
                return;
            }
            player.engine.borrow_mut().loaded = Some(song.clone());
        }
        let _ = metronome(js, wanted.guide).await;
        if !clock().playing {
            let _ = ask(js, "stop", &[]).await;
            let _ = ask(js, "seek", &[here()]).await;
            return;
        }
        let at = clock();
        if !astray((at.at(now_ms()), at.playing), heard(&player.engine.borrow(), js, &at)) {
            return;
        }
        // That place's sound fetched while the clock goes on, then sought again.
        let _ = ask(js, "seek", &[here()]).await;
        let fetched = std::pin::pin!(ask(js, "settled", &[]));
        futures_util::future::select(fetched, futures_timer::Delay::new(FETCHING)).await;
        if clock().playing && same(&song) {
            let _ = ask(js, "seek", &[here()]).await;
        }
        // Looked at again: it may have been paused, or another opened, meanwhile.
        if clock().playing && same(&song) {
            let _ = ask(js, "play", &[]).await;
        }
    }

    /// The click, on or off.
    async fn metronome(js: &JsValue, on: bool) -> Result<JsValue, String> {
        let command = Object::new();
        let transport = Object::new();
        set(&transport, "action", &"set_metronome".into());
        set(&transport, "on", &on.into());
        set(&command, "transport", &transport);
        ask(js, "command", &[command.into()]).await
    }

    /// What was asked while it opened or loaded, done in order; one at a
    /// time, so a song loaded late never plays over the one gone on to.
    pub fn drain(player: EnginePlayer) {
        if std::mem::replace(&mut player.engine.borrow_mut().draining, true) {
            return;
        }
        wasm_bindgen_futures::spawn_local(async move {
            while !player.engine.borrow().closed {
                let Some(js) = player.engine.borrow().js.clone() else { break };
                // The song the set is on now, its session loaded first.
                let song = player.clock.position().song;
                if let Some(song) = song
                    && !player.engine.borrow().queued.is_empty()
                    && player.engine.borrow().loaded.as_ref() != Some(&song)
                {
                    load(&player, &js, song).await;
                    continue;
                }
                let next = {
                    let mut engine = player.engine.borrow_mut();
                    if engine.queued.is_empty() {
                        break;
                    }
                    engine.queued.remove(0)
                };
                let _ = match next {
                    ShowAction::PlayFrom { seconds, .. } => {
                        let _ = ask(&js, "seek", &[seconds.into()]).await;
                        ask(&js, "play", &[]).await
                    }
                    ShowAction::Cue { seconds, .. } | ShowAction::Seek { seconds } => ask(&js, "seek", &[seconds.into()]).await,
                    ShowAction::Play => ask(&js, "play", &[]).await,
                    ShowAction::Pause => ask(&js, "stop", &[]).await,
                    ShowAction::Guide { on } => metronome(&js, on).await,
                    ShowAction::Ended { .. } => Ok(JsValue::NULL),
                };
            }
            player.engine.borrow_mut().draining = false;
        });
    }

    /// `song`'s session in the engine, as the set stands once it's there:
    /// what was asked for until then is in that.
    async fn load(player: &EnginePlayer, js: &JsValue, song: SongOf) {
        /// How often the set is looked at for having gone on.
        const LOOKED: std::time::Duration = std::time::Duration::from_millis(200);
        // The song before is over, however long this one takes to come.
        let _ = ask(js, "stop", &[]).await;
        player.engine.borrow_mut().loaded = None;
        let on_it = || !player.engine.borrow().closed && player.clock.position().song.as_ref() == Some(&song);
        // Its session still on its way, it's heard once that's here.
        let project = loop {
            let project = player.project_json(&song).and_then(|json| js_sys::JSON::parse(&json).ok());
            if project.is_some() || !on_it() {
                break project;
            }
            futures_timer::Delay::new(LOOKED).await;
        };
        let loaded = match project {
            Some(project) => {
                // Gone on from while it still loads, it isn't waited for.
                let args = [project];
                let loading = std::pin::pin!(ask(js, "load", &args));
                let left = std::pin::pin!(async {
                    while on_it() {
                        futures_timer::Delay::new(LOOKED).await;
                    }
                });
                match futures_util::future::select(loading, left).await {
                    futures_util::future::Either::Left((loaded, _)) => loaded.is_ok(),
                    futures_util::future::Either::Right(_) => return,
                }
            }
            None => false,
        };
        let now = player.clock.position();
        if now.song.as_ref() != Some(&song) {
            return;
        }
        player.engine.borrow_mut().queued.clear();
        if !loaded {
            return;
        }
        player.engine.borrow_mut().loaded = Some(song);
        let inputs = player.engine.borrow().inputs.clone();
        inputs.iter().for_each(|action| act(js, action));
        let _ = metronome(js, now.guide).await;
        let _ = ask(js, "seek", &[now.seconds.into()]).await;
        // Paused, or gone on, meanwhile: that is queued.
        if now.playing {
            let _ = ask(js, "play", &[]).await;
        }
    }

    /// The engine stopped and its context closed.
    pub fn close(js: &JsValue) {
        let _ = call(js, "stop", &[]);
        // Its workers and its show link with it.
        let _ = call(js, "close", &[]);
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
    fn a_reference_is_astray_when_it_isnt_where_the_clock_is() {
        let clock = (12.0, true);
        assert!(!astray(clock, Some((11.95, true))));
        assert!(astray(clock, Some((4.0, true))), "the device held it, or a press moved the song");
        assert!(astray(clock, Some((12.0, false))), "loaded, not playing yet");
        assert!(astray(clock, None), "another song's, or its session not here");
        assert!(astray((12.0, false), Some((12.1, true))), "paused: it doesn't sound on");
        assert!(!astray((12.0, false), Some((3.0, false))) && !astray((12.0, false), None));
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
