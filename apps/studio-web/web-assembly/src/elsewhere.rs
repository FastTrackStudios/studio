//! This browser and a person's other computers: a song on one of those,
//! played there and heard here (`home-machine` says what each part is; an
//! installed Session's end of the same is `studio-assembly`'s `remote`).
//!
//! A page reaches others only through our relay, which passes on what it
//! can't read. Its key and the list of computers it knows are kept in this
//! browser alone; nobody can call it.

mod account;

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

pub use account::Signed;
use account_devices::Clock;
use futures_util::future::{AbortHandle, abortable};
pub use home_link::desk::AskError;
use home_link::{desk::Desk, pair};
use home_machine::{
    code::Code,
    desk::{Answer, Ask, Offered, Open, Say, Unknown},
    effects::Reading,
    machines::{Machine, Machines},
};
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayUrl, SecretKey};
use iroh_carrier::{Traffic, Tunnels};
use js_sys::{Float64Array, Function, Promise, Reflect, Uint8Array};
use media::{MediaId, MediaPeaks};
use serde::{Deserialize, Serialize};
pub use setlist_files::text::song_from_text;
use sound_link::{
    device::{self, OUR_RELAY, Reach},
    listening::{self, Listening},
};
use sound_stream::{Buffer, Counts, Moment, Packet, bare};
use wasm_bindgen::{JsCast as _, JsValue, closure::Closure};
use wasm_bindgen_futures::{JsFuture, spawn_local};

/// What the desk there says.
pub type Heard = home_link::desk::Heard;
/// How the line to it is.
pub type Way = home_link::desk::Way;
/// How long the sound waits here before it's heard.
pub type Listens = sound_link::listening::Listens;
/// How the sound comes, in numbers.
pub type Told = sound_link::listening::Told;

/// Where this browser keeps its key and whom it knows.
const KEPT: &str = "fts-other-computers";

#[derive(Serialize, Deserialize)]
struct Kept {
    key: String,
    machines: Machines,
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}

fn read() -> Option<Kept> {
    serde_json::from_str(&storage()?.get_item(KEPT).ok()??).ok()
}

/// This browser among the others.
#[derive(Clone)]
pub struct Elsewhere(Rc<Inner>);

struct Inner {
    /// Where the scripts and the loudspeaker's module are served.
    scripts: String,
    now: RefCell<Now>,
}

#[derive(Default)]
struct Now {
    key: Option<SecretKey>,
    machines: Machines,
    /// They're in the browser's storage: gone from there, another tab
    /// signed out.
    kept: bool,
    endpoint: Option<Endpoint>,
    browser: Option<JsValue>,
    /// The browser says when the page is looked at again.
    looks_back: bool,
    sound: Option<JsValue>,
    clock: Clock,
    /// Why this browser isn't on the account, or its server can't be asked.
    went: Option<account::Went>,
}

impl Now {
    /// The key isn't this browser's any more, and neither are its lines.
    fn close(&mut self) {
        if let Some(endpoint) = self.endpoint.take() {
            spawn_local(async move { endpoint.close().await });
        }
    }
}

impl Elsewhere {
    /// What this browser knows from before. Nothing is opened yet; `scripts`
    /// is where the page's engine is served.
    #[must_use]
    pub fn here(scripts: String) -> Elsewhere {
        let here = Elsewhere(Rc::new(Inner {
            scripts,
            now: RefCell::new(Now {
                went: account::went(),
                ..Now::default()
            }),
        }));
        here.take_in_kept();
        here
    }

    /// The computers whose songs can be opened here.
    #[must_use]
    pub fn known(&self) -> Vec<Machine> {
        self.0.now.borrow().machines.homes().cloned().collect()
    }

    /// Know the computer that shows the code `typed`: its key and its name.
    ///
    /// # Errors
    ///
    /// Why not, in words for whoever typed it.
    pub async fn pair(&self, typed: &str) -> Result<(String, String), String> {
        let code = Code::typed(typed).map_err(|why| why.to_string())?;
        let endpoint = self.endpoint().await?;
        let met = pair::call(&endpoint, address(pair::meeting(&code))?, &code, &self.name())
            .await
            .map_err(|why| why.to_string())?;
        self.change(|machines| machines.offered_by(&met.key.to_string(), &met.name))?;
        Ok((met.key.to_string(), met.name))
    }

    /// What the others call it.
    #[must_use]
    pub fn name(&self) -> String {
        let browser = self.0.now.borrow().browser.clone();
        let said = browser.and_then(|browser| call(&browser, "name", &[]).ok()?.as_string());
        said.unwrap_or_else(|| "A browser".into())
    }

    /// A number that's this browser's alone, the same each time; none before
    /// it has a key.
    #[must_use]
    pub fn number(&self) -> Option<u64> {
        let key = self.0.now.borrow().key.as_ref()?.public();
        key.as_bytes().first_chunk().map(|first| u64::from_le_bytes(*first))
    }

    /// # Errors
    ///
    /// It couldn't be kept, in words.
    pub fn forget(&self, key: &str) -> Result<(), String> {
        self.change(|machines| _ = machines.forget(key))
    }

    fn change(&self, change: impl FnOnce(&mut Machines)) -> Result<(), String> {
        self.take_in_kept();
        let mut now = self.0.now.borrow_mut();
        change(&mut now.machines);
        let key = now.key.as_ref().ok_or("this browser has no key yet")?;
        let kept = Kept {
            key: key.to_bytes().iter().map(|byte| format!("{byte:02x}")).collect(),
            machines: now.machines.clone(),
        };
        let kept = serde_json::to_string(&kept).map_err(|why| why.to_string())?;
        let storage = storage().ok_or("this browser keeps nothing for this page: is it a private window?")?;
        storage
            .set_item(KEPT, &kept)
            .map_err(|_| "this browser had no room to remember your computers")?;
        now.kept = true;
        Ok(())
    }

    /// The page's script that knows this browser, once it's here.
    async fn browser(&self) -> Result<JsValue, String> {
        let known = self.0.now.borrow().browser.clone();
        if let Some(browser) = known {
            return Ok(browser);
        }
        let browser = import(&format!("{}this-browser.js", self.0.scripts)).await?;
        Ok(self.0.now.borrow_mut().browser.insert(browser).clone())
    }

    /// This browser's key: the one it has, or a new one.
    fn key(&self) -> Result<SecretKey, String> {
        self.take_in_kept();
        let mut now = self.0.now.borrow_mut();
        if let Some(key) = &now.key {
            return Ok(key.clone());
        }
        let mut random = [0; 32];
        getrandom::fill(&mut random).map_err(|why| why.to_string())?;
        Ok(now.key.insert(SecretKey::from_bytes(&random)).clone())
    }

    /// This browser's endpoint, opened if it isn't, in this tab from now on.
    async fn endpoint(&self) -> Result<Endpoint, String> {
        self.endpoint_for(false).await
    }

    // A background refresh must never take the line from a tab playing a song.
    async fn endpoint_for(&self, browse: bool) -> Result<Endpoint, String> {
        if let Some(endpoint) = &self.0.now.borrow().endpoint {
            return Ok(endpoint.clone());
        }
        let browser = self.browser().await?;
        let lost = {
            let page = Rc::downgrade(&self.0);
            // The next tab has it: this one's lines end.
            Closure::<dyn FnMut()>::new(move || {
                let endpoint = page.upgrade().and_then(|page| page.now.borrow_mut().endpoint.take());
                if let Some(endpoint) = endpoint {
                    spawn_local(async move { endpoint.close().await });
                }
            })
        };
        let mine = call(&browser, "takeOver", &[lost.as_ref(), &JsValue::from_bool(browse)])?;
        let granted = JsFuture::from(Promise::from(mine)).await.map_err(words)?;
        if granted.as_bool() == Some(false) {
            return Err("another tab is using this computer".into());
        }
        // Called at most once, whenever another tab takes over.
        lost.forget();
        let key = self.key()?;
        let reach = Reach::Relayed {
            relays: vec![OUR_RELAY.into()],
        };
        let endpoint = device::open(key, &reach, Vec::new()).await.map_err(|why| why.to_string())?;
        let back = {
            let page = Rc::downgrade(&self.0);
            // A phone that was locked finds its lines dead: looked at at once.
            Closure::<dyn FnMut()>::new(move || {
                let endpoint = page.upgrade().and_then(|page| page.now.borrow().endpoint.clone());
                if let Some(endpoint) = endpoint {
                    spawn_local(async move { endpoint.network_change().await });
                }
            })
        };
        let mut now = self.0.now.borrow_mut();
        if !std::mem::replace(&mut now.looks_back, true) {
            call(&browser, "whenBack", &[back.as_ref()])?;
            // Heard for the page's life.
            back.forget();
        }
        now.endpoint = Some(endpoint.clone());
        Ok(endpoint)
    }

    /// Whether another tab of this browser took over: this one's lines ended.
    #[must_use]
    pub fn is_elsewhere(&self) -> bool {
        self.0.now.borrow().endpoint.is_none()
    }

    /// Read a library without preparing a speaker or joining a song.
    pub async fn library(&self, key: &str) -> Result<Vec<home_machine::desk::Listing>, home_link::desk::AskError> {
        use home_link::desk::AskError;
        if !self.known().iter().any(|machine| machine.key == key && machine.offers) {
            return Err(AskError::NotThere);
        }
        let home = address(key.parse().map_err(|_| AskError::NotThere)?).map_err(|_| AskError::NotThere)?;
        let endpoint = self.endpoint_for(true).await.map_err(|_| AskError::NotThere)?;
        // Only load the script. The audio device stays closed until a press.
        let _ = self.prepare_sound().await;
        home_link::desk::library(endpoint, home, self.name()).await
    }

    /// Call the computer whose key is `key`. One that doesn't answer is no
    /// error: it's tried until it does.
    ///
    /// # Errors
    ///
    /// Why this browser can't call anyone, in words.
    pub async fn visit(&self, key: &str) -> Result<Visit, String> {
        let id: EndpointId = key.parse().map_err(|_| "that computer's key isn't one")?;
        let endpoint = self.endpoint().await?;
        self.prepare_sound().await?;
        self.visit_on(endpoint, id)
    }

    async fn prepare_sound(&self) -> Result<(), String> {
        // Here before anyone presses Play: a browser gives sound to a press alone.
        if self.0.now.borrow().sound.is_none() {
            let sound = import(&format!("{}far-sound.js", self.0.scripts)).await?;
            let ready = call(&sound, "ready", &[&self.0.scripts.as_str().into()])?;
            JsFuture::from(Promise::from(ready)).await.map_err(words)?;
            self.0.now.borrow_mut().sound = Some(sound);
        }
        Ok(())
    }

    /// A listed device has its endpoint and script ready. Open the speaker
    /// during the touch itself, before any network or browser await.
    pub fn pressed(&self, key: &str, rate: u32) -> Option<Visit> {
        if !self.known().iter().any(|m| m.offers && m.key == key) {
            return None;
        }
        let endpoint = self.0.now.borrow().endpoint.clone()?;
        let visit = self.visit_on(endpoint, key.parse().ok()?).ok()?;
        visit.pressed(rate);
        Some(visit)
    }

    fn visit_on(&self, endpoint: Endpoint, id: EndpointId) -> Result<Visit, String> {
        let sound = self.0.now.borrow().sound.clone().ok_or("the sound's script went away")?;
        let home = address(id)?;
        let heard: Arc<Mutex<VecDeque<Heard>>> = Arc::default();
        let hear = {
            let heard = Arc::clone(&heard);
            Arc::new(move |news| heard.lock().unwrap_or_else(PoisonError::into_inner).push_back(news))
        };
        Ok(Visit {
            desk: Desk::open(endpoint.clone(), home.clone(), self.name(), hear),
            tunnels: Tunnels::new(endpoint.clone(), home.clone(), Traffic::default()),
            heard,
            listening: Arc::default(),
            sound: Rc::new(Loudspeaker {
                script: sound,
                scripts: self.0.scripts.clone(),
                now: RefCell::default(),
            }),
            keeping: Cell::default(),
            endpoint,
            home,
        })
    }
}

/// Where the machine whose key is `key` is found: at our relay, told by nobody.
fn address(key: EndpointId) -> Result<EndpointAddr, String> {
    let relay: RelayUrl = OUR_RELAY.parse().map_err(|_| "the relay's address isn't one")?;
    Ok(EndpointAddr::new(key).with_relay_url(relay))
}

/// Sitting here at another computer. Dropping it is leaving.
pub struct Visit {
    desk: Desk,
    tunnels: Tunnels,
    heard: Arc<Mutex<VecDeque<Heard>>>,
    listening: Arc<Listening>,
    sound: Rc<Loudspeaker>,
    keeping: Cell<Option<AbortHandle>>,
    endpoint: Endpoint,
    home: EndpointAddr,
}

impl Visit {
    #[must_use]
    pub fn way(&self) -> Way {
        self.desk.way()
    }

    /// What came since it was last asked, in order.
    #[must_use]
    pub fn news(&self) -> Vec<Heard> {
        self.heard.lock().unwrap_or_else(PoisonError::into_inner).drain(..).collect()
    }

    /// False while it can't be reached.
    pub fn say(&self, say: Say) -> bool {
        self.desk.say(say)
    }

    /// # Errors
    ///
    /// Why not, in words.
    pub async fn projects(&self) -> Result<Vec<Offered>, String> {
        match self.desk.ask(Ask::Projects).await {
            Ok(Answer::Projects(projects)) => Ok(projects),
            Ok(_) => Err(Unknown.to_string()),
            Err(why) => Err(why.to_string()),
        }
    }

    /// Have it open `project`, or a copy of it: what's open there once it is.
    ///
    /// # Errors
    ///
    /// Why not, in words.
    pub async fn open(&self, project: u64, copy: bool) -> Result<Open, String> {
        self.opened(Ask::Open { project, copy }).await
    }

    /// Have it make a new song, called `name` if that says anything, and
    /// open it.
    ///
    /// # Errors
    ///
    /// Why not, in words.
    pub async fn new_song(&self, name: String, bpm: Option<f64>) -> Result<Open, String> {
        self.opened(Ask::New { name, bpm }).await
    }

    async fn opened(&self, ask: Ask) -> Result<Open, String> {
        match self.desk.ask(ask).await {
            Ok(Answer::Opened(open)) => Ok(open),
            Ok(_) => Err(Unknown.to_string()),
            Err(why) => Err(why.to_string()),
        }
    }

    /// What `media` looks like, as far as that computer can say now.
    pub async fn looks_like(&self, media: MediaId, fine: bool) -> Option<MediaPeaks> {
        match self.desk.ask(Ask::Peaks { media, fine }).await {
            Ok(Answer::Peaks(peaks)) => peaks.map(home_machine::desk::Peaks::unpacked),
            _ => None,
        }
    }

    /// What the effects of `slots` show there just now; none when that
    /// computer doesn't say.
    pub async fn effects_show(&self, slots: Vec<u64>) -> Option<Reading> {
        match self.desk.ask(Ask::Effects { slots }).await {
            Ok(Answer::Effects(reading)) => Some(reading),
            _ => None,
        }
    }

    /// The way into its session, as `peer`.
    #[must_use]
    pub fn carrier(&self, peer: u64) -> carrier::CarrierRef {
        Arc::new(self.tunnels.tunnel(carrier::PeerId(peer)))
    }

    /// Someone presses to hear it: the loudspeaker is opened now, at that
    /// computer's `rate`, for a browser opens one in a press alone.
    pub fn pressed(&self, rate: u32) {
        self.sound.open(rate);
    }

    /// Have its sound come from now on.
    pub fn hear(&self) {
        if let Some(keeping) = self.keeping.take() {
            self.keeping.set(Some(keeping));
            return;
        }
        let keeps = listening::keep(
            self.endpoint.clone(),
            self.home.clone(),
            Room(Rc::clone(&self.sound)),
            Arc::clone(&self.listening),
        );
        let (keeps, leave) = abortable(keeps);
        self.keeping.set(Some(leave));
        spawn_local(async move {
            let _: Result<(), _> = keeps.await;
        });
    }

    pub fn listen(&self, listens: Listens) {
        self.listening.choose(listens);
    }

    #[must_use]
    pub fn told(&self) -> Told {
        self.listening.told()
    }

    /// The last of that computer's frames given to the loudspeaker, and the
    /// frame that leaves it now.
    #[must_use]
    pub fn heard(&self) -> (Option<Moment>, u64) {
        (self.sound.heard().0, self.sound.clock())
    }

    /// Whether the browser gives the page its sound; none before it's asked for.
    #[must_use]
    pub fn sounds(&self) -> Option<bool> {
        let speaker = self.sound.now.borrow().clone()?;
        Some(get(&speaker, "runs").is_truthy())
    }

    /// The screen stays on, or may go off again.
    pub fn stay_awake(&self, on: bool) {
        self.sound.ask("stayAwake", &[&on.into()]);
    }
}

impl Drop for Visit {
    fn drop(&mut self) {
        if let Some(keeping) = self.keeping.take() {
            keeping.abort();
        }
        self.sound.close();
    }
}

/// The page's loudspeaker (`web/engine/js/far-sound.js`).
struct Loudspeaker {
    script: JsValue,
    scripts: String,
    now: RefCell<Option<JsValue>>,
}

impl Loudspeaker {
    /// Opened at `rate`, in place of one at another. Whether it could be.
    fn open(&self, rate: u32) -> bool {
        let here = self.now.borrow().as_ref().map(|speaker| get(speaker, "rate").as_f64());
        if here == Some(Some(f64::from(rate))) {
            self.ask("resume", &[]);
            return true;
        }
        self.close();
        let class = get(&self.script, "FarSound").dyn_into::<Function>();
        let args = js_sys::Array::of2(&self.scripts.as_str().into(), &rate.into());
        match class.map(|class| Reflect::construct(&class, &args)) {
            Ok(Ok(speaker)) => {
                *self.now.borrow_mut() = Some(speaker);
                true
            }
            why => {
                tracing::warn!(?why, rate, "this browser opens no loudspeaker at that rate");
                false
            }
        }
    }

    fn close(&self) {
        self.ask("close", &[]);
        *self.now.borrow_mut() = None;
    }

    fn ask(&self, method: &str, args: &[&JsValue]) {
        if let Some(speaker) = &*self.now.borrow()
            && let Err(why) = call(speaker, method, args)
        {
            tracing::warn!(why, method, "the loudspeaker");
        }
    }

    fn clock(&self) -> u64 {
        let now = self.now.borrow();
        let clock = now.as_ref().and_then(|speaker| call(speaker, "now", &[]).ok()?.as_f64());
        clock.unwrap_or_default() as u64
    }

    fn heard(&self) -> (Option<Moment>, Counts) {
        let heard = self.now.borrow().as_ref().map(|speaker| get(speaker, "heard"));
        let Some(Ok(numbers)) = heard.map(JsValue::dyn_into::<Float64Array>) else {
            return (None, Counts::default());
        };
        let mut heard = [0.0; bare::HEARD];
        if numbers.length() as usize == heard.len() {
            numbers.copy_to(&mut heard);
        }
        let (moment, counts, _) = bare::hear(heard);
        (moment, counts)
    }
}

struct Room(Rc<Loudspeaker>);
struct Player(Rc<Loudspeaker>);

fn held(buffer: Buffer) -> [JsValue; 4] {
    let [least, most, begins] = [buffer.least, buffer.most, buffer.begins].map(|frames| (frames as u32).into());
    [least, most, buffer.catches_up.into(), begins]
}

impl listening::Room for Room {
    type Player = Player;

    fn player(&self, rate: u32, buffer: Buffer) -> Option<Player> {
        self.0.open(rate).then(|| {
            let [least, most, catches_up, begins] = held(buffer);
            self.0.ask("player", &[&rate.into(), &least, &most, &catches_up, &begins]);
            Player(Rc::clone(&self.0))
        })
    }
}

impl listening::Player for Player {
    fn give(&mut self, packet: Packet) {
        let bytes = Uint8Array::from(bare::written(&packet).as_slice());
        self.0.ask("packet", &[&bytes]);
    }

    fn set_buffer(&mut self, buffer: Buffer) {
        let [least, most, catches_up, begins] = held(buffer);
        self.0.ask("buffer", &[&least, &most, &catches_up, &begins]);
    }

    fn heard(&self) -> (Option<Moment>, Counts) {
        self.0.heard()
    }
}

/// `ms` later, on the browser's own timer.
pub async fn after(time: Duration) {
    let wait = Promise::new(&mut |done, _| {
        let later = Function::new_with_args("done, ms", "setTimeout(done, ms)");
        // It takes any function and any number.
        let _ = later.call2(&JsValue::NULL, &done, &(time.as_millis() as f64).into());
    });
    let _ = JsFuture::from(wait).await;
}

fn get(of: &JsValue, name: &str) -> JsValue {
    Reflect::get(of, &name.into()).unwrap_or(JsValue::UNDEFINED)
}

fn call(of: &JsValue, method: &str, args: &[&JsValue]) -> Result<JsValue, String> {
    let function: Function = get(of, method).dyn_into().map_err(|_| format!("there is no {method}"))?;
    Reflect::apply(&function, of, &args.iter().copied().collect::<js_sys::Array>()).map_err(words)
}

async fn import(url: &str) -> Result<JsValue, String> {
    let import = Function::new_with_args("url", "return import(url)");
    let module = import.call1(&JsValue::NULL, &url.into()).map_err(words)?;
    JsFuture::from(Promise::from(module)).await.map_err(words)
}

fn words(why: JsValue) -> String {
    get(&why, "message").as_string().unwrap_or_else(|| format!("{why:?}"))
}
