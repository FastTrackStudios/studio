//! Signal's tab (Signal, Switches, Macros, Browser): Signal's own pages
//! (`signal-live-view`) over the profile, unplugged (a controller) until
//! Load starts a rig in this page's AudioWorklet (`apps/signal-web`, as
//! `docs/web.md` mounts it): `SignalRig` from its `signal_rig.js`, the
//! instrument from the audio interface, each capture the profile names
//! read from Drive (`Studio/Signal/<path>`), and a [`LinkedRig`] the pages
//! play, its calls carried to the worklet's port about 30 times a second.

use std::rc::Rc;
use std::sync::Arc;

use dioxus::prelude::*;
use launcher_model::navigation::Tab;
use signal_live_view::{Live, LiveRef, RigHere, RigState};
use signal_performance::Profile;
use studio_web_assembly::LinkedRig;

use crate::library::Library;

/// Where Signal's browser rig is served: `apps/signal-web`'s module and
/// scripts, copied beside the page (`just bundle-web`).
pub const SIGNAL_BASE: &str = "/studio/signal/";

/// Drive's folder for the files a profile names (captures, cabinet IRs).
const SIGNAL_FILES: &str = "Studio/Signal";

/// The profile Signal opens with: the starter (the worship guitar), its
/// captures in Drive's `Studio/Signal/captures`.
fn profile() -> Profile {
    signal_performance::worship_guitar("captures")
}

/// The rig started here: the worklet's node, and the mirror the pages play.
#[derive(Clone)]
struct Started {
    linked: Arc<LinkedRig>,
    #[cfg(target_arch = "wasm32")]
    rig: wasm_bindgen::JsValue,
    /// Set when it's unloaded: the link stops carrying.
    stopped: Rc<std::cell::Cell<bool>>,
}

impl PartialEq for Started {
    fn eq(&self, other: &Started) -> bool {
        Arc::ptr_eq(&self.linked, &other.linked)
    }
}

/// Signal's page for `tab`, its rig started here or not.
#[component]
pub fn SignalTab(tab: Tab, library: Library) -> Element {
    let profile = use_hook(profile);
    let mut started = use_signal(|| None::<Started>);
    let mut failed = use_signal(|| None::<String>);
    let mut loading = use_signal(|| false);
    let state = match (&*started.read(), loading()) {
        (Some(_), _) => RigState::Loaded,
        // Starting (the browser asks for the microphone): presses wait.
        (None, true) => RigState::Controller { failed: None },
        (None, false) => RigState::Controller { failed: failed() },
    };
    let on_load = {
        let profile = profile.clone();
        EventHandler::new(move |load: bool| {
            if !load {
                if let Some(was) = started.take() {
                    unload(&was);
                }
                return;
            }
            if loading() || started.peek().is_some() {
                return;
            }
            loading.set(true);
            let (profile, library) = (profile.clone(), library.clone());
            spawn(async move {
                match start(&profile, &library).await {
                    Ok(now) => {
                        failed.set(None);
                        started.set(Some(now));
                    }
                    Err(why) => failed.set(Some(why)),
                }
                loading.set(false);
            });
        })
    };
    // Made again as the rig's state changes (the sidebar reads it once, the
    // page holds its `Live`): a one-item list keyed by the state, the way
    // Dioxus remounts for certain.
    let key = format!("{state:?}{}", loading());
    let here = RigHere { state, on_load };
    let now = started();
    rsx! {
        for key in [key] {
            SignalPage { key: "{key}", tab, profile: profile.clone(), started: now.clone(), here: here.clone() }
        }
    }
}

/// One of Signal's pages over `profile`, played by the rig `started` here
/// (none: unplugged); `here` its sidebar's Load.
#[component]
fn SignalPage(tab: Tab, profile: Profile, started: Option<Started>, here: RigHere) -> Element {
    use_context_provider(|| here.clone());
    let live = use_hook(|| {
        LiveRef(Rc::new(match &started {
            Some(now) => Live::held(now.linked.clone(), "This browser".to_owned(), profile.clone()),
            None => Live::unplugged(profile.clone()),
        }))
    });
    rsx! {
        div { "data-signal-tab": "{tab.name()}", style: "position:absolute; inset:0; display:flex; padding:12px 12px 96px; box-sizing:border-box;",
            match tab {
                Tab::Switches => rsx! { signal_live_view::SignalSwitches { live } },
                Tab::Macros => rsx! { signal_live_view::SignalMacros { live } },
                Tab::Browser => rsx! { signal_live_view::SignalBrowser { live } },
                _ => rsx! { signal_live_view::SignalProfile { live } },
            }
        }
    }
}

/// Stop the worklet's rig and the link.
fn unload(started: &Started) {
    started.stopped.set(true);
    #[cfg(target_arch = "wasm32")]
    {
        let _ = web::call(&started.rig, "unload", &[]);
    }
}

/// Start `profile`'s rig in this page: the worklet, the microphone, the
/// files from Drive, then the link carried.
///
/// # Errors
///
/// The module didn't load, the microphone was refused, the rig refused the profile.
#[cfg(target_arch = "wasm32")]
async fn start(profile: &Profile, library: &Library) -> Result<Started, String> {
    let (rig, rate) = web::start(profile, library).await?;
    let linked = Arc::new(LinkedRig::new(&profile.rig_patches(), rate, Arc::new(studio_web_assembly::builtin_parameters)));
    let started = Started { linked, rig, stopped: Rc::default() };
    web::carry(started.clone());
    Ok(started)
}

#[cfg(not(target_arch = "wasm32"))]
async fn start(_profile: &Profile, _library: &Library) -> Result<Started, String> {
    Err("only a browser starts a rig this way".into())
}

#[cfg(target_arch = "wasm32")]
mod web {
    //! The page's side of `apps/signal-web/js/signal_rig.js`.

    use drive_access::{DocPath, DriveAccess as _};
    use js_sys::{Array, Function, Object, Promise, Reflect, Uint8Array};
    use signal_performance::Profile;
    use studio_web_assembly::{LinkedRigState, RigCommand};
    use wasm_bindgen::prelude::*;
    use wasm_bindgen_futures::{JsFuture, future_to_promise};

    use super::{SIGNAL_BASE, SIGNAL_FILES, Started};
    use crate::library::Library;

    fn said(why: JsValue) -> String {
        why.as_string().or_else(|| why.dyn_ref::<js_sys::Error>().map(|error| String::from(error.message()))).unwrap_or_else(|| format!("{why:?}"))
    }

    /// `object.name(args…)`.
    pub fn call(object: &JsValue, name: &str, args: &[JsValue]) -> Result<JsValue, String> {
        let method: Function = Reflect::get(object, &name.into()).map_err(said)?.dyn_into().map_err(|_| format!("no {name}"))?;
        method.apply(object, &args.iter().collect::<Array>()).map_err(said)
    }

    /// `object.name(args…)`, awaited.
    async fn ask(object: &JsValue, name: &str, args: &[JsValue]) -> Result<JsValue, String> {
        let promise: Promise = call(object, name, args)?.dyn_into().map_err(|_| format!("{name} gave no promise"))?;
        JsFuture::from(promise).await.map_err(said)
    }

    fn json(value: &impl serde::Serialize) -> Result<JsValue, String> {
        js_sys::JSON::parse(&serde_json::to_string(value).map_err(|why| why.to_string())?).map_err(said)
    }

    /// The module at `url`, imported (the page's own `import()`).
    async fn import(url: &str) -> Result<JsValue, String> {
        let importer = Function::new_with_args("url", "return import(url)");
        let promise: Promise = importer.call1(&JsValue::NULL, &url.into()).map_err(said)?.dyn_into().map_err(|_| "import gave no promise".to_owned())?;
        JsFuture::from(promise).await.map_err(said)
    }

    /// The worklet's rig made, the instrument in, `profile` loaded with
    /// its files from Drive; and the context's rate.
    pub async fn start(profile: &Profile, library: &Library) -> Result<(JsValue, u32), String> {
        let module = import(&format!("{SIGNAL_BASE}signal_rig.js")).await.map_err(|why| format!("Signal's rig isn't served here ({why})"))?;
        let class = Reflect::get(&module, &"SignalRig".into()).map_err(said)?;
        let options = Object::new();
        Reflect::set(&options, &"base".into(), &SIGNAL_BASE.into()).map_err(said)?;
        let rig = ask(&class, "create", &[options.into()]).await?;
        ask(&rig, "useInput", &["mic".into()]).await.map_err(|why| format!("No instrument: {why}"))?;
        let library = library.clone();
        let fetch_bytes = Closure::<dyn FnMut(JsValue) -> Promise>::new(move |path: JsValue| {
            let library = library.clone();
            future_to_promise(async move {
                let path = path.as_string().unwrap_or_default();
                let Some(doc) = DocPath::new(&format!("{SIGNAL_FILES}/{}", path.trim_start_matches('/'))) else { return Ok(JsValue::NULL) };
                // A file Drive hasn't: the block passes its sound through.
                Ok(match library.drive.read(&library.org, &doc).await {
                    Ok(bytes) => Uint8Array::from(bytes.as_slice()).buffer().into(),
                    Err(_) => JsValue::NULL,
                })
            })
        });
        let loaded = ask(&rig, "load", &[json(profile)?, fetch_bytes.as_ref().clone()]).await;
        // Kept for the rig's later loads of the same files.
        fetch_bytes.forget();
        loaded.map_err(|why| format!("The rig refused the profile: {why}"))?;
        let context = Reflect::get(&rig, &"ctx".into()).map_err(said)?;
        let rate = Reflect::get(&context, &"sampleRate".into()).map_err(said)?.as_f64().unwrap_or(48_000.0);
        Ok((rig, rate as u32))
    }

    /// The link, until unloaded: about 30 times a second the pages' calls
    /// sent in order; the rig's state 3 times a second and its latest
    /// frames (the tuner's) 10 times.
    pub fn carry(started: Started) {
        wasm_bindgen_futures::spawn_local(async move {
            let mut tick = 0_u32;
            while !started.stopped.get() {
                let mut commands = started.linked.take_outgoing();
                if tick % 10 == 0 {
                    commands.push(RigCommand::State);
                }
                if tick % 3 == 0 {
                    commands.push(RigCommand::Heard);
                }
                for command in commands {
                    let Ok(message) = json(&command) else { continue };
                    let Ok(answer) = ask(&started.rig, "command", &[message]).await else { continue };
                    let Some(text) = js_sys::JSON::stringify(&answer).ok().and_then(|text| text.as_string()) else { continue };
                    match command {
                        RigCommand::State => {
                            if let Ok(state) = serde_json::from_str::<LinkedRigState>(&text) {
                                started.linked.heard_state(&state);
                            }
                        }
                        RigCommand::Heard => {
                            if let Ok(frames) = serde_json::from_str::<Vec<f32>>(&text) {
                                started.linked.heard_frames(frames);
                            }
                        }
                        _ => {}
                    }
                }
                tick = tick.wrapping_add(1);
                gloo_sleep(33).await;
            }
        });
    }

    async fn gloo_sleep(ms: i32) {
        let promise = Promise::new(&mut |done, _| {
            if let Some(window) = web_sys::window() {
                let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(&done, ms);
            }
        });
        let _ = JsFuture::from(promise).await;
    }
}
