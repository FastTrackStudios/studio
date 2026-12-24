//! Ignition's pages and the stage's page, talking: the stage lights itself
//! with an engine of its own (`stage-web`'s `ignition`), so what the pages
//! ask of the desk goes to it, and the desk they show is the one it says.

use dioxus::prelude::*;
use launcher_model::busk::{Busk, Drive};
use launcher_model::desk::PhoneDesk;
use launcher_model::live_fx::LightAsk;
use launcher_model::live_play::AutoAsk;
use launcher_view::{BuskShared, now_ms};

/// The desk on the stage's page and the busk over it, for as long as this
/// page is open: a tab or a song opened keeps both.
#[derive(Clone, Copy)]
pub(crate) struct StageLink {
    pub(crate) busk: Signal<Busk>,
    /// The desk as the stage's engine last said it.
    pub(crate) desk: Signal<PhoneDesk>,
    /// The lights off the show by hand.
    pub(crate) manual: Signal<bool>,
    /// Counted up each time the stage's page starts listening.
    pub(crate) ready: Signal<u32>,
}

/// The link, made the first time, with the busk given to the pages.
pub(crate) fn use_stage_link() -> StageLink {
    let link = use_root_context(|| StageLink {
        busk: Signal::new_in_scope(Busk::default(), ScopeId::ROOT),
        desk: Signal::new_in_scope(PhoneDesk::default(), ScopeId::ROOT),
        manual: Signal::new_in_scope(false, ScopeId::ROOT),
        ready: Signal::new_in_scope(0, ScopeId::ROOT),
    });
    use_context_provider(|| BuskShared(link.busk));
    link
}

impl StageLink {
    /// What a page asked, done: the busk's part here, the desk's there.
    pub(crate) fn ask(self, asked: LightAsk) {
        let at = now_ms();
        match asked {
            LightAsk::Drives(drives) => {
                let bpm = self.busk.peek().bpm;
                if self.busk.peek().auto && !drives.is_empty() {
                    let mut busk = self.busk;
                    busk.write().planner.manual(at, bpm);
                }
                self.send(vec![LightAsk::Drives(drives)]);
            }
            LightAsk::FromLibrary(id) => {
                // Seeded there first, then taken up as a press here.
                self.send(vec![LightAsk::FromLibrary(id.clone())]);
                self.play(|busk| busk.take_library_look(&id, at));
            }
            LightAsk::AutoGo => self.play(|busk| busk.auto_play(&self.desk.peek(), AutoAsk::Go, at, None)),
            LightAsk::Reroll => self.play(|busk| busk.auto_play(&self.desk.peek(), AutoAsk::Reroll, at, None)),
            other => self.send(vec![other]),
        }
    }

    /// `change` of the busk, and what it asks of the desk sent.
    fn play(self, change: impl FnOnce(&mut Busk) -> Vec<Drive>) {
        let mut busk = self.busk;
        let mut next = busk.peek().clone();
        let drives = change(&mut next);
        if next != *busk.peek() {
            busk.set(next);
        }
        if !drives.is_empty() {
            self.send(vec![LightAsk::Drives(drives)]);
        }
    }

    /// The asks posted with the busk as it stands (none: only to have the desk).
    pub(crate) fn send(self, asks: Vec<LightAsk>) {
        let (Ok(asks), Ok(state)) = (serde_json::to_string(&asks), serde_json::to_string(&*self.busk.peek())) else {
            return;
        };
        post(&format!(r#"{{"asks":{asks},"state":{state}}}"#));
    }
}

/// The busk's clock while a page of Ignition's shows: what runs on time (a
/// build, GO on the next beat, the ending, AUTO, in the song's `section`).
pub(crate) fn use_clock(link: StageLink, section: impl Fn() -> Option<i64> + Copy + 'static) {
    use_future(move || async move {
        let mut ticks = 0_u32;
        loop {
            crate::browser::sleep(40).await;
            ticks = ticks.wrapping_add(1);
            if !link.busk.peek().ticking() {
                continue;
            }
            let at = now_ms();
            link.play(|busk| busk.tick(at));
            let auto = {
                let busk = link.busk.peek();
                busk.auto && busk.hold.is_none()
            };
            if auto && ticks.is_multiple_of(5) && !link.desk.peek().groups.is_empty() {
                link.play(|busk| busk.auto_play(&link.desk.peek(), AutoAsk::Think, at, section()));
            }
        }
    });
}

/// JSON `message` posted to the stage's frame, when there is one.
pub(crate) fn post(message: &str) {
    #[cfg(target_arch = "wasm32")]
    {
        use wasm_bindgen::JsCast as _;
        let frame = web_sys::window()
            .and_then(|window| window.document())
            .and_then(|document| document.get_element_by_id("ignition-stage-frame"))
            .and_then(|element| element.dyn_into::<web_sys::HtmlIFrameElement>().ok())
            .and_then(|frame| frame.content_window());
        if let (Some(frame), Ok(message)) = (frame, js_sys::JSON::parse(message)) {
            let _ = frame.post_message(&message, "*");
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = message;
}

/// The stage's page listened to for as long as this lives.
pub(crate) struct StageHeard {
    #[cfg(target_arch = "wasm32")]
    heard: wasm_bindgen::closure::Closure<dyn FnMut(web_sys::MessageEvent)>,
}

impl StageHeard {
    /// Its word that it listens (`{stage: "ready"}`), and its desk
    /// (`{desk: "<PhoneDesk>", manual: <bool>}`), kept in `link`.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn new(link: StageLink) -> Self {
        use wasm_bindgen::JsCast as _;
        let heard = wasm_bindgen::closure::Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |event: web_sys::MessageEvent| {
            let field = |name: &str| js_sys::Reflect::get(&event.data(), &name.into()).ok();
            let StageLink {
                mut desk,
                mut manual,
                mut ready,
                ..
            } = link;
            if field("stage").and_then(|word| word.as_string()).as_deref() == Some("ready") {
                ready += 1;
            }
            if let Some(said) = field("desk").and_then(|desk| desk.as_string())
                && let Ok(said) = serde_json::from_str::<PhoneDesk>(&said)
            {
                if *desk.peek() != said {
                    desk.set(said);
                }
                let by_hand = field("manual").and_then(|on| on.as_bool()).unwrap_or(false);
                if *manual.peek() != by_hand {
                    manual.set(by_hand);
                }
            }
        });
        if let Some(window) = web_sys::window() {
            let _ = window.add_event_listener_with_callback("message", heard.as_ref().unchecked_ref());
        }
        Self { heard }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn new(_link: StageLink) -> Self {
        Self {}
    }
}

#[cfg(target_arch = "wasm32")]
impl Drop for StageHeard {
    fn drop(&mut self) {
        use wasm_bindgen::JsCast as _;
        if let Some(window) = web_sys::window() {
            let _ = window.remove_event_listener_with_callback("message", self.heard.as_ref().unchecked_ref());
        }
    }
}
