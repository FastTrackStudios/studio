//! Ignition's engine in the stage's page ([`ignition_engine::Ignition`]):
//! made from the venue the stage read, the first time the holding page
//! presses something, and from then on what lights the stage.
//!
//! The holding page posts `{asks: [<LightAsk>], state: <Busk>}` (what its
//! pages asked, with its busk as it stands; none, only to have the desk),
//! `{busk: <BuskPress>}` (this engine's own busk) or `{press:
//! <PlaybackAction>}` (the desk), as JSON values. The desk goes back to it
//! as it changes: `{desk: "<PhoneDesk>", manual: <bool>}`, JSON text. The
//! host element says how it went: `data-ignition` (`ready · <columns>
//! columns`, or `failed: …`).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;

use ignition_engine::{Ignition, Rig};
use wasm_bindgen::JsValue;

thread_local! {
    /// The venue's documents and profile, kept from the stage's read.
    static FILES: RefCell<Option<Files>> = const { RefCell::new(None) };
    static IGNITION: RefCell<Option<Ignition>> = const { RefCell::new(None) };
    /// The universes the engine writes, handed to the feed.
    static UNIVERSES: RefCell<Option<stage_3d::DmxUniverses>> = const { RefCell::new(None) };
    /// The desk last handed to the holding page (`Ignition::changes`), and when.
    static TOLD: std::cell::Cell<(u64, f64)> = const { std::cell::Cell::new((0, 0.0)) };
}

struct Files {
    venue: String,
    texts: BTreeMap<String, String>,
    profile: Option<String>,
}

/// How often at most the desk is handed to the holding page, milliseconds.
const TELL_EVERY: f64 = 80.0;

/// Keeps what the stage read of venue `venue`, for the engine.
pub(crate) fn keep(venue: &str, texts: BTreeMap<String, String>, profile: Option<String>) {
    FILES.with(|files| {
        *files.borrow_mut() = Some(Files {
            venue: venue.to_owned(),
            texts,
            profile,
        })
    });
}

/// A message from the holding page, done when it's one of Ignition's:
/// whether it was.
pub(crate) fn heard(data: &JsValue) -> bool {
    let field = |name: &str| {
        js_sys::Reflect::get(data, &name.into())
            .ok()
            .filter(|value| !value.is_undefined() && !value.is_null())
    };
    if js_sys::Reflect::has(data, &"show".into()).unwrap_or(false) {
        play_show(field("show").as_ref());
        return true;
    }
    let (busk, press, asks) = (field("busk"), field("press"), field("asks"));
    if busk.is_none() && press.is_none() && asks.is_none() {
        return false;
    }
    let json = |value: &JsValue| {
        js_sys::JSON::stringify(value)
            .ok()
            .and_then(|text| text.as_string())
            .unwrap_or_default()
    };
    with_engine(|ignition| {
        if let Some(busk) = &busk {
            match serde_json::from_str::<launcher_model::busk::BuskPress>(&json(busk)) {
                Ok(press) => ignition.busk_press(press),
                Err(why) => tracing::warn!(%why, "stage-web: a busk press that doesn't read"),
            }
        }
        // What the holding page's pages asked (it holds the busk).
        if let Some(asks) = &asks {
            let state = field("state").and_then(|state| serde_json::from_str(&json(&state)).ok());
            match serde_json::from_str::<Vec<launcher_model::live_fx::LightAsk>>(&json(asks)) {
                Ok(asks) => ignition.asks_from_page(state, asks),
                Err(why) => tracing::warn!(%why, "stage-web: asks that don't read"),
            }
        }
        if let Some(press) = &press {
            match serde_json::from_str::<playback::PlaybackAction>(&json(press)) {
                Ok(press) => {
                    if let Err(why) = ignition.press(&press) {
                        tracing::warn!(%why, "stage-web: the desk refused a press");
                    }
                }
                Err(why) => tracing::warn!(%why, "stage-web: a desk press that doesn't read"),
            }
        }
    });
    true
}

/// `{show: {song, show}}` (a song's session text and the text of the show
/// file its `light-show` line names): that show plays from now on, at the
/// song's seconds. `{show: null}`: the desk plays again.
fn play_show(show: Option<&JsValue>) {
    let text = |value: &JsValue, name: &str| js_sys::Reflect::get(value, &name.into()).ok().and_then(|text| text.as_string());
    let Some(show) = show else {
        IGNITION.with(|ignition| {
            if let Some(ignition) = ignition.borrow_mut().as_mut() {
                ignition.leave_song();
            }
        });
        crate::page::mark("data-show", "none");
        return;
    };
    let (Some(song), Some(file)) = (text(show, "song"), text(show, "show")) else {
        tracing::warn!("stage-web: a show without its texts");
        return;
    };
    let started = js_sys::Date::now();
    with_engine(|ignition| match ignition.play_song(&song, &file) {
        Ok(items) => crate::page::mark(
            "data-show",
            &format!("playing · {items} items · built in {} ms", (js_sys::Date::now() - started) as u64),
        ),
        Err(why) => {
            tracing::warn!(%why, "stage-web: a song's show didn't read");
            crate::page::mark("data-show", &format!("failed: {why}"));
        }
    });
}

/// The engine's frame at `now` (the page's milliseconds) into the stage's
/// universes, when the engine runs.
pub(crate) fn step(now: f64) {
    IGNITION.with(|ignition| {
        let mut ignition = ignition.borrow_mut();
        let Some(ignition) = ignition.as_mut() else { return };
        tell(ignition, now);
        let frame = ignition.frame_or_song(now, crate::page::song_at());
        UNIVERSES.with(|universes| {
            if let Some(universes) = universes.borrow().as_ref() {
                for (number, levels) in frame.numbers.iter().zip(frame.levels.iter()) {
                    if *number != 0 {
                        universes.write_universe(*number, levels);
                    }
                }
            }
        });
    });
}

/// The desk handed to the holding page when it changed.
fn tell(ignition: &Ignition, now: f64) {
    let (told, at) = TOLD.get();
    if ignition.changes() == told || now - at < TELL_EVERY {
        return;
    }
    TOLD.set((ignition.changes(), now));
    let Ok(desk) = serde_json::to_string(&ignition.phone_desk()) else {
        return;
    };
    let message = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&message, &"desk".into(), &desk.into());
    let _ = js_sys::Reflect::set(&message, &"manual".into(), &ignition.live().manual.into());
    if let Some(Ok(Some(parent))) = web_sys::window().map(|window| window.parent()) {
        let _ = parent.post_message(&message, "*");
    }
}

/// `then` with the engine, made the first time.
fn with_engine(then: impl FnOnce(&mut Ignition)) {
    IGNITION.with(|ignition| {
        let mut ignition = ignition.borrow_mut();
        if ignition.is_none() {
            match make() {
                Ok(made) => {
                    crate::page::mark("data-ignition", &format!("ready · {} columns", made.desk().columns.len()));
                    let universes = stage_3d::DmxUniverses::new();
                    UNIVERSES.with(|kept| *kept.borrow_mut() = Some(universes.clone()));
                    crate::page::use_engine(universes);
                    *ignition = Some(made);
                }
                Err(why) => {
                    tracing::warn!(%why, "stage-web: Ignition's engine didn't start");
                    crate::page::mark("data-ignition", &format!("failed: {why}"));
                    return;
                }
            }
        }
        if let Some(ignition) = ignition.as_mut() {
            then(ignition);
        }
    });
}

/// The engine, from the venue the stage read and the shipped effect library.
fn make() -> Result<Ignition, String> {
    FILES.with(|files| {
        let files = files.borrow();
        let files = files.as_ref().ok_or("the stage hasn't read its venue yet")?;
        let read = |path: &Path| path.to_str().and_then(|path| files.texts.get(path)).map(|text| Ok(text.clone()));
        let profile = files.profile.as_deref().unwrap_or(lighting_data::IGNITION_PROFILE);
        let rig = Rig::read(Path::new(&format!("venues/{}", files.venue)), profile, &read).map_err(|why| why.to_string())?;
        Ok(Ignition::new(rig, &light_effect_library::Library::shipped()))
    })
}
