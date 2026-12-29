//! Someone with a link hears another's machine in this browser, and nothing
//! else (`listen-link`; at that machine, `sound-link`'s `guests`).
//!
//! They're nobody that machine knows, nor will it know them again: this page
//! has a key of its own for as long as it's open, and keeps nothing.

use std::{cell::Cell, cell::RefCell, rc::Rc, sync::Arc};

use futures_util::future::{AbortHandle, abortable};
use iroh::{Endpoint, RelayUrl, SecretKey, TransportAddr};
use js_sys::Promise;
use listen_link::Invitation;
use sound_link::{
    away::Called,
    device::{self, OUR_RELAY, Reach},
    listening::{self, Listening, Listens},
};
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::{JsFuture, spawn_local};

use super::{Loudspeaker, Room, Told, call, import, words};

/// A sample rate until that machine says its own.
const LIKELY: u32 = 48_000;

/// This page, once it can hear someone. Dropping it is leaving.
pub struct Guest {
    endpoint: Endpoint,
    sound: Rc<Loudspeaker>,
    listening: Arc<Listening>,
    keeping: Cell<Option<AbortHandle>>,
}

impl Guest {
    /// What it takes, here before anyone presses: a browser gives sound to a
    /// press alone. `scripts` is where the page's engine is served.
    ///
    /// # Errors
    ///
    /// Why this browser can't, in words.
    pub async fn ready(scripts: String) -> Result<Guest, String> {
        let script = import(&format!("{scripts}far-sound.js")).await?;
        let ready: JsValue = call(&script, "ready", &[&scripts.as_str().into()])?;
        JsFuture::from(Promise::from(ready)).await.map_err(words)?;
        let reach = Reach::Relayed {
            relays: vec![OUR_RELAY.into()],
        };
        let mut random = [0; 32];
        getrandom::fill(&mut random).map_err(|why| why.to_string())?;
        let endpoint = device::open(SecretKey::from_bytes(&random), &reach, Vec::new()).await;
        Ok(Guest {
            endpoint: endpoint.map_err(|why| why.to_string())?,
            sound: Rc::new(Loudspeaker {
                script,
                scripts,
                now: RefCell::default(),
            }),
            // Nobody plays along with it: long enough that a bad line isn't heard.
            listening: Arc::new(Listening::new(Listens::Closely)),
            keeping: Cell::default(),
        })
    }

    /// In the press itself: hear who gave out `invitation`, by its `password`
    /// (none: ""), until [`Self::stop`] or [`Told::refused`] for good.
    ///
    /// # Errors
    ///
    /// It isn't a link anyone could answer to.
    pub fn listen(&self, invitation: &Invitation, password: &str) -> Result<(), String> {
        self.stop();
        let relay: RelayUrl = OUR_RELAY.parse().map_err(|_| "the relay's address isn't one")?;
        let called = Called::by_link(&self.endpoint, invitation, password, TransportAddr::Relay(relay));
        let called = called.map_err(|why| why.to_string())?;
        self.sound.open(LIKELY);
        self.sound.ask("stayAwake", &[&true.into()]);
        let room = Room(Rc::clone(&self.sound));
        let (keeps, leave) = abortable(listening::keep(self.endpoint.clone(), called, room, Arc::clone(&self.listening)));
        self.keeping.set(Some(leave));
        spawn_local(async move {
            let _: Result<(), _> = keeps.await;
        });
        Ok(())
    }

    pub fn stop(&self) {
        if let Some(keeping) = self.keeping.take() {
            keeping.abort();
        }
        self.sound.close();
        self.listening.forget();
    }

    #[must_use]
    pub fn told(&self) -> Told {
        self.listening.told()
    }

    /// Whether the browser gives the page its sound; none before it's asked for.
    #[must_use]
    pub fn sounds(&self) -> Option<bool> {
        self.sound.runs()
    }
}

impl Drop for Guest {
    fn drop(&mut self) {
        self.stop();
        let endpoint = self.endpoint.clone();
        spawn_local(async move { endpoint.close().await });
    }
}
