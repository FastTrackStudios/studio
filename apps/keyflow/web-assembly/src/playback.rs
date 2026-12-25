//! Keyflow's sound in the page: the window's [`Playback`] over
//! `web/engine/js/keyflow-engine.js` (an AudioWorklet running the desktop's
//! chain, `apps/keyflow/web-engine-assembly`).
//!
//! Nothing of it is fetched or started until the first press of Play: the
//! browser lets audio start from a press, so the press makes and resumes
//! the `AudioContext` itself, then the engine's script, module, piano and
//! (when the chart names one) recording come over the network.

use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::rc::Rc;

use keyflow_pages::playback::Heard;
use keyflow_playback::{Follow, Recording};

/// Where a recording the chart names comes from: its id (the file's path on
/// Drive) to a URL the page can stream it from, or why it can't.
pub type Resolving = Pin<Box<dyn Future<Output = Result<String, String>>>>;

/// What turns a recording's id into its URL (the app's way in to its files).
#[derive(Clone)]
pub struct Resolver(pub Rc<dyn Fn(String) -> Resolving>);

impl PartialEq for Resolver {
    fn eq(&self, other: &Resolver) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// A file's id in the tree: its path with `.` and `..` worked out, joined
/// by `/` (a chart in `Studio/Songs/Tide` naming `../Shared/click.wav`).
#[must_use]
pub fn media_id(file: &Path) -> String {
    let mut parts: Vec<String> = Vec::new();
    for part in file.components() {
        match part {
            std::path::Component::CurDir | std::path::Component::RootDir | std::path::Component::Prefix(_) => {}
            std::path::Component::ParentDir => {
                parts.pop();
            }
            std::path::Component::Normal(name) => parts.push(name.to_string_lossy().into_owned()),
        }
    }
    parts.join("/")
}

/// What the window hears, as the worklet is told it: at the speed it's
/// practised at, on the worklet's own seconds ([`Heard::retimed`]).
#[must_use]
pub fn follow_of(heard: &Heard) -> Follow {
    let heard = &heard.clone().retimed();
    Follow {
        item: heard.item.clone(),
        tempo: heard.tempo.clone(),
        references: heard
            .references
            .iter()
            .map(|reference| Recording {
                item: reference.item.clone(),
                media: media_id(&reference.file),
            })
            .collect(),
        count_in: heard.count_in,
        click: heard.click,
        looped: heard.looped,
    }
}

#[cfg(target_arch = "wasm32")]
pub use bridge::WebPiano;

#[cfg(target_arch = "wasm32")]
mod bridge {
    use std::cell::RefCell;
    use std::rc::Rc;

    use js_sys::{Function, Object, Promise, Reflect};
    use keyflow_pages::playback::{Heard, Playback};
    use wasm_bindgen::prelude::*;
    use wasm_bindgen_futures::JsFuture;

    use super::{Resolver, follow_of};

    /// Where the engine's script, module and piano are served from.
    const ENGINE: &str = "/engine/";

    /// The press itself: an `AudioContext` made and resumed, and a silent
    /// sound started in it (iOS Safari opens its output for that), the
    /// sound playing though the ringer is muted (`audioSession`, where
    /// Safari has it). Written as the press runs it, so it is in its call stack.
    const UNLOCK: &str = "
        try { if (navigator.audioSession) navigator.audioSession.type = 'playback'; } catch (_) {}
        const Context = window.AudioContext || window.webkitAudioContext;
        const context = new Context({ latencyHint: 'interactive' });
        const resumed = context.resume();
        if (resumed && resumed.catch) resumed.catch(() => {});
        const source = context.createBufferSource();
        source.buffer = context.createBuffer(1, 1, context.sampleRate);
        source.connect(context.destination);
        source.start(0);
        return context;
    ";

    /// What the piano is, as the window has asked of it.
    #[derive(Default)]
    struct State {
        heard: Option<Heard>,
        level: Option<f32>,
        /// Where to play from once the engine is open (the last press).
        wanted: Option<f64>,
        engine: Option<JsValue>,
        opening: bool,
        failed: Option<String>,
    }

    impl State {
        /// How many of the song's seconds pass in one of the engine's.
        fn speed(&self) -> f64 {
            self.heard.as_ref().map_or(1.0, |heard| heard.speed)
        }
    }

    /// The engine's own mix for the piano at `level` with the recordings as
    /// they are: 0 the recordings alone, a half both full.
    fn mix_of(level: f32) -> JsValue {
        f64::from(level.clamp(0.0, 1.0) / 2.0).into()
    }

    /// Keyflow's [`Playback`] in a browser.
    pub struct WebPiano {
        state: Rc<RefCell<State>>,
        resolve: Option<Resolver>,
    }

    impl WebPiano {
        #[must_use]
        pub fn new(resolve: Option<Resolver>) -> WebPiano {
            WebPiano {
                state: Rc::default(),
                resolve,
            }
        }
    }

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

    /// The `AudioContext`, made in the press.
    fn unlock() -> Result<JsValue, String> {
        Function::new_no_args(UNLOCK).call0(&JsValue::NULL).map_err(words)
    }

    fn set(object: &Object, key: &str, value: &JsValue) {
        // A fresh object takes any key.
        let _ = Reflect::set(object, &key.into(), value);
    }

    /// The engine opened on `context`, then what was asked of it done.
    fn open(state: Rc<RefCell<State>>, resolve: Option<Resolver>, context: JsValue) {
        wasm_bindgen_futures::spawn_local(async move {
            let opened = opened(&resolve, &context).await;
            let mut now = state.borrow_mut();
            now.opening = false;
            match opened {
                Ok(engine) => {
                    if let Some(heard) = &now.heard {
                        tell(&engine, heard);
                    }
                    if let Some(level) = now.level {
                        let _ = call(&engine, "mix", &[mix_of(level)]);
                    }
                    // Pressed again, or stopped, while it opened: the last press stands.
                    if let Some(seconds) = now.wanted {
                        let _ = call(&engine, "play", &[(seconds / now.speed()).into()]);
                    }
                    now.engine = Some(engine);
                }
                Err(why) => {
                    tracing::warn!(%why, "keyflow: the sound didn't open");
                    now.failed = Some(format!("No sound: {why}"));
                }
            }
        });
    }

    async fn opened(resolve: &Option<Resolver>, context: &JsValue) -> Result<JsValue, String> {
        let origin = web_sys::window().ok_or("no window")?.location().origin().map_err(words)?;
        let dist = format!("{origin}{ENGINE}");
        let importer = Function::new_with_args("url", "return import(url)");
        let module = JsFuture::from(Promise::from(
            importer
                .call1(&JsValue::NULL, &format!("{dist}keyflow-engine.js").into())
                .map_err(words)?,
        ))
        .await
        .map_err(|why| format!("the engine isn't served here ({})", words(why)))?;
        let options = Object::new();
        set(&options, "context", context);
        set(&options, "dist", &dist.into());
        if let Some(resolve) = resolve.clone() {
            let resolving = Closure::<dyn Fn(JsValue) -> Promise>::new(move |id: JsValue| {
                let resolve = resolve.clone();
                wasm_bindgen_futures::future_to_promise(async move {
                    (resolve.0)(id.as_string().unwrap_or_default())
                        .await
                        .map(JsValue::from)
                        .map_err(JsValue::from)
                })
            });
            set(&options, "resolve", resolving.as_ref());
            // The engine asks for the page's life.
            resolving.forget();
        }
        let class = Reflect::get(&module, &"KeyflowEngine".into()).map_err(words)?;
        let opening = call(&class, "open", &[options.into()])?;
        JsFuture::from(Promise::from(opening)).await.map_err(words)
    }

    /// `heard`, told to the engine as JSON.
    fn tell(engine: &JsValue, heard: &Heard) {
        match serde_json::to_string(&follow_of(heard)) {
            Ok(json) => {
                let _ = call(engine, "follow", &[json.into()]);
            }
            Err(why) => tracing::warn!(%why, "keyflow: the chart couldn't be told to the engine"),
        }
    }

    impl Playback for WebPiano {
        fn follow(&self, heard: &Heard) {
            let mut state = self.state.borrow_mut();
            state.heard = Some(heard.clone());
            // Before the first press nothing is open, and nothing is made.
            if let Some(engine) = &state.engine {
                tell(engine, heard);
            }
        }

        fn play(&self, seconds: f64) {
            let mut state = self.state.borrow_mut();
            state.wanted = Some(seconds);
            if let Some(engine) = &state.engine {
                let _ = call(engine, "play", &[(seconds / state.speed()).into()]);
                return;
            }
            if state.opening {
                return;
            }
            // The press: the context is made in it, before anything is awaited.
            match unlock() {
                Ok(context) => {
                    state.opening = true;
                    state.failed = None;
                    open(self.state.clone(), self.resolve.clone(), context);
                }
                Err(why) => state.failed = Some(format!("No sound: {why}")),
            }
        }

        fn stop(&self) {
            let mut state = self.state.borrow_mut();
            state.wanted = None;
            if let Some(engine) = &state.engine {
                let _ = call(engine, "stop", &[]);
            }
        }

        fn position(&self) -> Option<f64> {
            let state = self.state.borrow();
            match &state.engine {
                Some(engine) => call(engine, "position", &[])
                    .ok()
                    .and_then(|at| at.as_f64())
                    .map(|at| at * state.speed()),
                // Pressed, the sound still on its way: the playhead is where it was pressed.
                // (Where it didn't open, it doesn't play: said by `silent`.)
                None => state.wanted.filter(|_| state.failed.is_none()),
            }
        }

        fn silent(&self) -> Option<String> {
            let state = self.state.borrow();
            if let Some(why) = &state.failed {
                return Some(why.clone());
            }
            match &state.engine {
                Some(engine) => call(engine, "silent", &[]).ok().and_then(|said| said.as_string()),
                None if state.opening => Some("The piano is loading".to_owned()),
                None => None,
            }
        }

        fn strike(&self, pitches: &[u8]) {
            // Not open yet: silent, and nothing of the sound fetched for it.
            // The first press of Play opens it.
            if let Some(engine) = &self.state.borrow().engine {
                let _ = call(engine, "strike", &[js_sys::Uint8Array::from(pitches).into()]);
            }
        }

        fn level(&self, piano: f32) {
            let mut state = self.state.borrow_mut();
            state.level = Some(piano);
            if let Some(engine) = &state.engine {
                let _ = call(engine, "mix", &[mix_of(piano)]);
            }
        }
    }
}
