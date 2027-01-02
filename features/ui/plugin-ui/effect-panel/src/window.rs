//! The panel in a window (Blitz): a header strip, the view switch, the
//! "set in Pro" mark and a value readout, over the package drawn live by
//! frame into the page's scene.
//!
//! Standard controls, on every package: double-click resets a control to
//! its default; Alt+double-click, a click on the readout, or Enter types
//! its value. Everything else a hand does is the face's ([`Hand`]). Keys go
//! through the plug-in's own keymap (`plugin-input`'s `control` context:
//! Enter is `control.type_value`, the arrows step, Backspace resets), on
//! the control last touched, and one it doesn't take is the face's; while
//! the face uses the keyboard (text typed into, a menu open) it has them
//! first.
//!
//! It is painted while something in it moves, and not otherwise
//! ([`PanelSurface::needs_draw`]).

mod budget;
use budget::Pictures;
use std::cell::{OnceCell, RefCell};
use std::collections::BTreeMap;
use std::hash::{Hash as _, Hasher as _};
use std::rc::Rc;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use anyrender::{PaintScene as _, Scene};
use blitz_dom::Widget;
use blitz_dom::node::ComputedStyles;
use blitz_traits::events::{BlitzPointerId, BlitzWheelDelta, MouseEventButton, UiEvent};
use dioxus::html::input_data::keyboard_types::{Code, NamedKey};
use dioxus::prelude::*;
use effect_face::Held;
use effect_face::Place;
use effect_face::host::Ask;
use eq_regions::Profiles;
use face_library::{Library, Reads, Wanted};
use frame::embed::{AnyRender, Button, Modifiers, PanelLayer};
use frame::surface::runtime::{Key as FaceKey, KeyCode};
use kurbo::Affine;
use web_time::Instant;

mod decay;
use crate::ahead::Ahead;
use crate::hand::{Hand, Heard, Modifier, Press};
use crate::names::Names;
use crate::surface::{HostBar, KeyPress, PanelSurface};
use crate::view::{self, Change, Looks};

/// How often the library folders are looked at for a saved file.
const RELOAD: Duration = Duration::from_millis(400);

/// The faces library a window's panels draw from: installed once, near the
/// root ([`use_faces_provider`]).
#[derive(Clone)]
pub struct Faces {
    pub library: PanelLibrary,
    /// Bumped each time the library is read again (a file saved).
    pub generation: Signal<u64>,
    pub instruments: Instruments,
}

/// What the equalisers of a window call their regions by.
#[derive(Clone)]
pub struct Instruments {
    /// Read by the first equaliser shown.
    profiles: Rc<OnceCell<Arc<Profiles>>>,
    /// Whether the regions are shown: on every equaliser, or on none.
    pub shown: Signal<bool>,
}

impl Instruments {
    fn profiles(&self) -> Arc<Profiles> {
        self.profiles.get_or_init(|| Arc::new(crate::names::profiles())).clone()
    }
}

/// How a library is read the first time.
type ReadLibrary = fn() -> Library;

/// Shared by panels in the same window. Nothing is read until a panel
/// asks: windows without effects never read the factory.
#[derive(Clone)]
pub struct PanelLibrary {
    library: Arc<RwLock<Library>>,
    reads: Arc<Reads>,
    wanted: Wanted,
    /// Starts the first read, on a thread of its own; none once it did.
    start: Rc<std::cell::Cell<Option<ReadLibrary>>>,
    /// Fetches what an effect is drawn with, where there is no folder.
    fetch: Rc<std::cell::Cell<Option<Callback<String>>>>,
    /// Empty until its first read.
    loads: bool,
    ahead: Ahead,
}

impl PanelLibrary {
    /// `library`, read already, and its folders watched.
    fn watching(library: Library) -> Self {
        let library = Arc::new(RwLock::new(library));
        Self {
            reads: face_library::watch(&library, RELOAD),
            library,
            loads: false,
            ..Self::loading()
        }
    }

    /// `library`, read on a thread of its own from now on.
    fn read_apart(library: impl FnOnce() -> Library + Send + 'static) -> Self {
        let shared = Self::loading();
        shared.wanted.ask_all();
        face_library::load(library, &shared.library, &shared.wanted, &shared.reads, RELOAD);
        shared
    }

    fn deferred(start: fn() -> Library) -> Self {
        Self {
            start: Rc::new(std::cell::Cell::new(Some(start))),
            ..Self::loading()
        }
    }

    /// Nothing in it, and nothing reading it yet.
    fn loading() -> Self {
        Self {
            library: Arc::new(RwLock::new(Library::unread(Vec::new(), Vec::new()))),
            reads: Arc::default(),
            wanted: Wanted::default(),
            start: Rc::default(),
            fetch: Rc::default(),
            loads: true,
            ahead: Ahead::default(),
        }
    }

    fn started(&self) {
        if let Some(start) = self.start.take() {
            face_library::load(start, &self.library, &self.wanted, &self.reads, RELOAD);
        }
    }

    /// `effect` is drawn, or may soon be: what it's drawn with is read, if
    /// it isn't, before anything else.
    pub fn want(&self, effect: &str) {
        if self.is_loading(effect) {
            self.wanted.ask(effect);
            self.started();
            if let Some(fetch) = self.fetch.get() {
                fetch.call(effect.to_owned());
            }
        }
    }

    /// Every effect's packages are needed (to list them).
    pub fn want_all(&self) {
        self.wanted.ask_all();
        self.started();
    }

    /// Whether what `effect` is drawn with isn't read yet, so isn't known.
    /// (A browser has no thread to read it on: there it is fetched, or never
    /// known.)
    #[must_use]
    pub fn is_loading(&self, effect: &str) -> bool {
        let comes = self.loads && (!cfg!(target_arch = "wasm32") || self.fetch.get().is_some());
        comes && self.library.read().is_ok_and(|library| !library.is_read(effect))
    }

    /// The look a block of `effect` set to show `face` opens with at `place`
    /// is made, off this thread, for when it's opened. Nothing, while it
    /// isn't read.
    pub fn make_ahead(&self, looks: &Looks, effect: &str, face: Option<&str>, place: Option<Place>) {
        let look = self
            .library
            .read()
            .ok()
            .and_then(|library| looks.shown(&library, effect, face).cloned());
        if let Some(look) = look {
            self.ahead.make(&look.at(place));
        }
    }

    /// How many times it was read, without starting the first read.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.reads.count()
    }
}

impl std::ops::Deref for PanelLibrary {
    type Target = Arc<RwLock<Library>>;
    fn deref(&self) -> &Self::Target {
        self.started();
        &self.library
    }
}

#[test]
fn only_the_first_panel_starts_the_shared_library() {
    let library = PanelLibrary::deferred(|| Library::open(Vec::new(), Vec::new()));
    let second = library.clone();
    assert_eq!(second.generation(), 0);
    assert!(library.is_loading("eq"));
    let start = library.start.take();
    assert!(start.is_some(), "asking whether it's there doesn't start it");
    library.start.set(start);
    second.want("eq");
    assert!(library.start.take().is_none());
    assert!(Arc::ptr_eq(&library, &second));
}

/// The tempo every panel below reads, quarter notes a minute, from its
/// host (Session's song, Signal's rig): what their pictures' beat grids,
/// their synced times and a note value typed on a time follow. `None` (or
/// no host saying) is [`effect_face::DEFAULT_TEMPO`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tempo(pub Option<f64>);

/// Give every panel below the host's tempo, `bpm()`: read in an effect, so
/// it is kept current as what it reads changes without re-rendering the
/// component that calls this.
pub fn use_tempo(bpm: impl Fn() -> Option<f64> + 'static) {
    let mut shared = use_context_provider(|| Signal::new(Tempo(None)));
    use_effect(move || {
        let now = Tempo(bpm());
        if *shared.peek() != now {
            shared.set(now);
        }
    });
}

/// Whether whoever looks at the window has asked their system for less
/// motion ([`effect_face::host::LESS_MOTION`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LessMotion(pub bool);

/// How often a window looks whether less motion is wanted.
const MOTION_LOOKED_AT: Duration = Duration::from_millis(500);

/// Tell every panel below whether less motion is wanted, `less()`: the
/// system's answer, which it can't tell a page of, so it's looked at now
/// and then and an open panel follows the setting. A window drawn headless
/// isn't told, and moves whatever this machine is set to.
pub fn use_less_motion(less: impl Fn() -> bool + Clone + 'static) {
    let mut shared = use_context_provider(|| Signal::new(LessMotion(less())));
    use_future(move || {
        let less = less.clone();
        async move {
            loop {
                let now = LessMotion(less());
                if *shared.peek() != now {
                    shared.set(now);
                }
                futures_timer::Delay::new(MOTION_LOOKED_AT).await;
            }
        }
    });
}

/// Whether less motion is wanted in this window ([`use_less_motion`]): what
/// reads it is drawn again when that changes.
#[must_use]
pub fn less_motion() -> bool {
    try_consume_context::<Signal<LessMotion>>().is_some_and(|less| less.read().0)
}

/// The look every effect below opens with ([`Looks`]), kept current by its
/// host: open panels change as it does. Without one, the factory's.
#[derive(Clone, Copy)]
pub struct OpensWith(pub Signal<Looks>);

/// The looks now, read by the component that calls this.
#[must_use]
pub fn use_looks() -> Looks {
    try_use_context::<OpensWith>()
        .map(|looks| looks.0.read().clone())
        .unwrap_or_default()
}

/// Whether the window of the panels below has the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowFocus(pub bool);

/// Tell every panel below when its window loses the keyboard: set what this
/// returns from the window's own focus event, which the page isn't told of.
/// A key held then comes up in another window, so the panels let theirs go.
pub fn use_window_focus() -> Signal<WindowFocus> {
    use_context_provider(|| Signal::new(WindowFocus(true)))
}

/// `playing` let go of when the window loses the keyboard ([`WindowFocus`]):
/// `on_heard` has what that did.
pub(crate) fn use_let_go(playing: &Playing, on_heard: impl Fn(Heard) + 'static) {
    let focus = try_use_context::<Signal<WindowFocus>>();
    let playing = playing.clone();
    use_effect(move || {
        if focus.is_some_and(|focus| !focus.read().0) {
            on_heard(playing.unfocus());
        }
    });
}

/// `held` with the host's tempo in it ([`effect_face::TEMPO`]), unless its
/// host put one there itself.
pub(crate) fn use_held_tempo(mut held: Held) -> Held {
    let tempo = try_use_context::<Signal<Tempo>>().and_then(|t| t.read().0);
    if let Some(bpm) = tempo {
        held.entry(effect_face::TEMPO.to_string()).or_insert(bpm);
    }
    held
}

/// Install `library` for every panel below, reading its folders again when
/// a file in them changes: on a thread of its own ([`face_library::watch`]),
/// this window's only told of it.
pub fn use_faces_provider(library: impl FnOnce() -> Library) -> Faces {
    let library = use_hook(|| PanelLibrary::watching(library()));
    use_panel_library(library)
}

/// [`use_faces_provider`], `library` read on a thread of its own: the window
/// is up at once, its panels' faces once they're there.
pub fn use_faces_loading(library: impl FnOnce() -> Library + Send + 'static) -> Faces {
    let library = use_hook(|| PanelLibrary::read_apart(library));
    use_panel_library(library)
}

/// The faces installed above, as they are; with none there,
/// [`use_faces_loading`].
pub fn use_faces_here(library: impl FnOnce() -> Library + Send + 'static) -> Faces {
    let above = use_hook(try_consume_context::<Faces>);
    let library = use_hook(|| match &above {
        Some(faces) => faces.library.clone(),
        None => PanelLibrary::read_apart(library),
    });
    use_faces_of(library, above)
}

/// Start the background loader and folder watcher when a panel first
/// needs a face. Windows without effects never read the factory.
pub fn use_faces_on_demand(start: fn() -> Library) -> Faces {
    let library = use_hook(|| PanelLibrary::deferred(start));
    use_panel_library(library)
}

/// [`use_faces_on_demand`] when `later`, [`use_faces_provider`] when not: as
/// it was at the first render, one and the same hook either way.
pub fn use_faces_from(library: fn() -> Library, later: bool) -> Faces {
    let library = use_hook(|| {
        if later {
            PanelLibrary::deferred(library)
        } else {
            PanelLibrary::watching(library())
        }
    });
    use_panel_library(library)
}

/// The faces of a page with no folders to read (a browser): each effect's is
/// fetched when it is first drawn, as a phone has it
/// ([`face_library::fetched::on_a_phone`], which says what `get` is asked).
pub fn use_faces_fetched<F>(schemas: fn() -> Vec<effect_face::Schema>, get: fn(String) -> F) -> Faces
where
    F: Future<Output = Option<Vec<u8>>> + 'static,
{
    let schemas = use_hook(|| Rc::new(schemas()));
    let library = use_hook(|| PanelLibrary {
        library: Arc::new(RwLock::new(Library::awaiting(schemas.iter().map(|schema| schema.effect.clone())))),
        ..PanelLibrary::loading()
    });
    let (shared, reads) = (library.library.clone(), library.reads.clone());
    let asked = use_hook(|| Rc::new(RefCell::new(std::collections::BTreeSet::new())));
    let fetch = use_callback(move |effect: String| {
        if !asked.borrow_mut().insert(effect.clone()) {
            return;
        }
        let (schemas, shared, reads) = (schemas.clone(), shared.clone(), reads.clone());
        spawn(async move {
            let package = face_library::fetched::on_a_phone(&effect, &schemas, get).await;
            if let Ok(mut library) = shared.write() {
                library.arrived(&effect, package);
            }
            reads.add();
        });
    });
    library.fetch.set(Some(fetch));
    use_panel_library(library)
}

fn use_panel_library(library: PanelLibrary) -> Faces {
    use_faces_of(library, None)
}

/// `above` as it is; with none, `library` installed for what's below.
fn use_faces_of(library: PanelLibrary, above: Option<Faces>) -> Faces {
    let installs = above.is_none();
    use_hook(|| installs.then(|| provide_context(Pictures::default())));
    let mut generation = use_signal(|| 0_u64);
    let shown = use_signal(|| true);
    let faces = use_hook(|| {
        above.unwrap_or_else(|| {
            provide_context(Faces {
                library: library.clone(),
                generation,
                instruments: Instruments {
                    profiles: Rc::default(),
                    shown,
                },
            })
        })
    });
    // Told by the thread that reads it: a panel waiting for its look has it
    // in the next frame.
    use_future(move || {
        let reads = library.reads.clone();
        async move {
            if !installs {
                return;
            }
            let mut seen = 0;
            loop {
                seen = reads.past(seen).await;
                *generation.write() += 1;
            }
        }
    });
    faces
}

/// A slot control under a context press, in window coordinates. Only a
/// host with an automation editor provides this context.
#[derive(Clone, PartialEq)]
pub struct EnvelopeRequest {
    pub slot: u64,
    /// The effect's parameter, by its own id.
    pub key: String,
    pub x: f32,
    pub y: f32,
}
#[derive(Clone, Copy)]
pub struct EnvelopeHost(pub Signal<Option<EnvelopeRequest>>);

/// The window an effect's panel is in, for the header of a face that draws
/// one: provided by the window around the panel. A face with no such header
/// leaves it all to the window's own bars.
#[derive(Clone, Copy, PartialEq)]
pub struct HostHeader {
    pub bar: ReadSignal<HostBar>,
    /// What the header asks for.
    pub ask: Callback<Ask>,
    /// The face drawn now has a header for these.
    pub drawn: Signal<bool>,
    /// The window's own bars are shown all the same.
    pub more: Signal<bool>,
}

impl HostHeader {
    /// Whether the face's header stands for the window's own bars.
    #[must_use]
    pub fn stands_in(&self) -> bool {
        *self.drawn.read() && !*self.more.read()
    }
}

/// A panel being played: its surface, the hand on it and its clock.
struct Played {
    context: Option<EnvelopeRequest>,
    panel: PanelSurface,
    motion: Option<crate::motion::Motion>,
    hand: Hand,
    started: Instant,
    /// Where it was last pressed, in its element.
    pressed: (f32, f32),
    /// The package's placement in the element: its scale and offset.
    view: Affine,
    /// Held while text on the face is typed into: the window's own keys
    /// stand aside.
    typing: Option<keyboard_focus::Claim>,
    /// The window's it's in: its hand is heard outside the runtime.
    keyboard: keyboard_focus::Keyboard,
    /// What was done, until the drawing hands it on.
    heard: Heard,
    /// Has the drawing hand on what was done, and the window draw it.
    update: Arc<dyn Fn() + Send + Sync>,
}

impl Played {
    fn new(panel: PanelSurface, update: Arc<dyn Fn() + Send + Sync>) -> Played {
        Played {
            context: None,
            panel,
            motion: None,
            hand: Hand::default(),
            started: Instant::now(),
            pressed: (0.0, 0.0),
            view: Affine::IDENTITY,
            typing: None,
            keyboard: keyboard_focus::Keyboard::here(),
            heard: Heard::default(),
            update,
        }
    }

    /// An element point in the package's designed coordinates.
    fn designed(&self, x: f64, y: f64) -> (f64, f64) {
        let p = self.view.inverse() * kurbo::Point::new(x, y);
        (p.x, p.y)
    }

    /// Ms since it was made: the time its picture runs on.
    fn t(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1000.0
    }

    /// `act` done to the panel now, by its hand.
    fn act<R>(&mut self, act: impl FnOnce(&mut Hand, &mut PanelSurface, f64) -> R) -> R {
        let t = self.t();
        let done = act(&mut self.hand, &mut self.panel, t);
        if self.panel.is_edited() {
            self.typing.get_or_insert_with(|| self.keyboard.claim());
        } else {
            self.typing = None;
        }
        done
    }

    /// `heard` for the drawing to hand on.
    fn hear(&mut self, heard: Heard) {
        if heard.is_empty() {
            return;
        }
        self.heard.and(heard);
        (self.update)();
    }

    /// It goes away: what is pressed on it let go, and all it hasn't handed
    /// on yet.
    fn close(&mut self) -> Heard {
        let last = self.act(Hand::close);
        let mut heard = std::mem::take(&mut self.heard);
        heard.and(last);
        heard
    }
}

/// The panel drawn now, for the element around it to hand keys to: the
/// drawing puts itself here.
#[derive(Clone, Default)]
pub(crate) struct Playing(Rc<RefCell<Option<Rc<RefCell<Played>>>>>);

impl PartialEq for Playing {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Playing {
    /// `act` done to the panel drawn now, and drawn if it shows; `None`
    /// before there is one. (An event on the drawing itself is drawn by the
    /// window; a key goes to the element around it.)
    pub(crate) fn act<R>(&self, act: impl FnOnce(&mut Hand, &mut PanelSurface, f64) -> R) -> Option<R> {
        let played = self.0.borrow().clone()?;
        let mut played = played.borrow_mut();
        let done = played.act(act);
        if played.panel.needs_draw() {
            (played.update)();
        }
        Some(done)
    }

    /// Where the panel drawn now was last pressed, in its element.
    fn pressed(&self) -> (f32, f32) {
        self.0.borrow().as_ref().map_or((0.0, 0.0), |p| p.borrow().pressed)
    }

    /// A point of its element in the designed coordinates of the panel
    /// drawn now.
    pub(crate) fn designed(&self, x: f64, y: f64) -> (f64, f64) {
        self.0.borrow().as_ref().map_or((x, y), |played| played.borrow().designed(x, y))
    }

    /// The panel drawn now.
    fn drawn(&self) -> Option<Rc<RefCell<Played>>> {
        self.0.borrow().clone()
    }

    /// `played` is the panel drawn from now on: what the one before it still
    /// had to say.
    fn put(&self, played: &Rc<RefCell<Played>>) -> Heard {
        let before = self.0.borrow_mut().replace(Rc::clone(played));
        before.map(|p| p.borrow_mut().close()).unwrap_or_default()
    }

    /// `played` is drawn no more: what it still had to say, unless another
    /// took its place and said it.
    fn take(&self, played: &Rc<RefCell<Played>>) -> Heard {
        let mut now = self.0.borrow_mut();
        if !now.as_ref().is_some_and(|n| Rc::ptr_eq(n, played)) {
            return Heard::default();
        }
        *now = None;
        played.borrow_mut().close()
    }

    /// What a value typed on control `address` is typed into
    /// ([`PanelSurface::said`]).
    fn said(&self, address: String) -> String {
        self.0.borrow().as_ref().map(|p| p.borrow().panel.said(&address)).unwrap_or(address)
    }

    /// Whether the face is using the keyboard.
    fn wants_keyboard(&self) -> bool {
        self.0.borrow().as_ref().is_some_and(|p| p.borrow().panel.wants_keyboard())
    }

    fn has_picked(&self) -> bool {
        self.0.borrow().as_ref().is_some_and(|p| p.borrow().panel.has_picked())
    }

    /// A key went down: a modifier turns the drag under way fine; any other
    /// is offered to the face. What it did, or `None` when it's not the
    /// face's.
    fn key_down(&self, e: &KeyboardEvent) -> Option<Heard> {
        let mods = e.modifiers();
        let mods = Modifiers {
            fine: mods.shift(),
            alt: mods.ctrl() || mods.meta(),
            option: mods.alt(),
        };
        let key = face_key(&e.key())?;
        let press = KeyPress {
            key,
            cap: cap(e.code()),
            mods,
            repeats: e.is_auto_repeating(),
        };
        self.act(|hand, panel, t| hand.key(panel, press, t))?
    }

    fn key_up(&self, e: &KeyboardEvent) -> Heard {
        if let Some(modifier) = modifier(&e.key()) {
            self.act(|hand, panel, _| hand.modifier(panel, modifier, false));
            return Heard::default();
        }
        let changes = face_key(&e.key()).and_then(|key| self.act(|_, panel, t| panel.key_up(key, cap(e.code()), t)));
        Heard {
            changes: changes.unwrap_or_default(),
            ..Heard::default()
        }
    }

    fn unfocus(&self) -> Heard {
        self.act(Hand::unfocus).unwrap_or_default()
    }
}

/// The modifier `key` is, if it is one.
fn modifier(key: &Key) -> Option<Modifier> {
    match key {
        Key::Named(NamedKey::Shift) => Some(Modifier::Shift),
        Key::Named(NamedKey::Alt) => Some(Modifier::Alt),
        Key::Named(NamedKey::Control) | Key::Named(NamedKey::Meta) => Some(Modifier::Command),
        _ => None,
    }
}

/// The key cap `code` names, as the face tells caps apart; `None` when the
/// window doesn't know it.
fn cap(code: Code) -> Option<KeyCode> {
    if code == Code::Unidentified {
        return None;
    }
    let mut hasher = std::hash::DefaultHasher::new();
    code.hash(&mut hasher);
    // Any number that is the same going down and coming up.
    Some(KeyCode(hasher.finish() as u32))
}

/// A window's key as the face hears it; `None` for one no face uses.
fn face_key(key: &Key) -> Option<FaceKey> {
    Some(match key {
        Key::Named(NamedKey::ArrowUp) => FaceKey::Up,
        Key::Named(NamedKey::ArrowDown) => FaceKey::Down,
        Key::Named(NamedKey::ArrowLeft) => FaceKey::Left,
        Key::Named(NamedKey::ArrowRight) => FaceKey::Right,
        Key::Named(NamedKey::PageUp) => FaceKey::PageUp,
        Key::Named(NamedKey::PageDown) => FaceKey::PageDown,
        Key::Named(NamedKey::Home) => FaceKey::Home,
        Key::Named(NamedKey::End) => FaceKey::End,
        Key::Named(NamedKey::Enter) => FaceKey::Enter,
        Key::Named(NamedKey::Escape) => FaceKey::Escape,
        Key::Named(NamedKey::Tab) => FaceKey::Tab,
        Key::Named(NamedKey::Backspace) => FaceKey::Backspace,
        Key::Named(NamedKey::Delete) => FaceKey::Delete,
        Key::Character(text) => {
            let mut letters = text.chars();
            match (letters.next()?, letters.next()) {
                (' ', None) => FaceKey::Space,
                (letter, None) => FaceKey::Char(letter),
                (_, Some(_)) => return None,
            }
        }
        _ => return None,
    })
}

/// A block of `effect` holding `held`, shown through `face` (a package's
/// id, `None` the effect's own Pro). `live` reads the effect's analysis feeds
/// (`gain_reduction` → its values): what it reads (a beat, a meter) says when
/// they are read again, and only the picture is drawn again then. `on_change` hears every change a
/// gesture or the header asks for, together (send them as one undo step).
#[component]
pub fn EffectPanel(
    slot: Option<String>,
    effect: String,
    held: Held,
    face: Option<String>,
    live: Option<Callback<(), Feeds>>,
    /// The block's files (its asset, its state): what its file pickers show.
    #[props(default)]
    files: effect_face::Files,
    /// The words the block keeps (what an equaliser's bands are called), and
    /// what its track is called with the folders it is in, from the inside
    /// out: an equaliser takes its instrument from that.
    #[props(default)]
    words: BTreeMap<String, String>,
    #[props(default)] tracks: Vec<String>,
    /// How far down the window its place starts: what is over it (a title
    /// strip) stays over it when it's expanded.
    #[props(default)]
    top: f64,
    /// Where it is, if the window isn't one on a desk ([`At`] unless said).
    place: Option<Place>,
    on_change: EventHandler<Vec<Change>>,
    /// The hand took hold of the face (before what it changes), and let go
    /// of it (after).
    on_hold: Option<EventHandler<bool>>,
) -> Element {
    let faces = use_context::<Faces>();
    let looks = use_looks();
    let held = use_held_tempo(held);
    let _ = faces.generation.read();
    let mut entry: Signal<Option<(String, String)>> = use_signal(|| None);
    // Over the whole window, for a place too small for the view (an iPad's
    // FX row): the header's expand button.
    let mut expanded = use_signal(|| false);
    let mut actual_size = use_signal(|| false);
    let mut touched: Signal<Option<String>> = use_signal(|| None);
    // Where it was touched: a value typed from the keyboard is typed there,
    // not over whatever was pressed since.
    let mut touched_at = use_signal(|| (0.0_f32, 0.0_f32));
    let mut entry_at = use_signal(|| (0.0_f32, 0.0_f32));
    // The file picker open, by its key, and what's typed to narrow it.
    let mut picking: Signal<Option<String>> = use_signal(|| None);
    let mut narrow: Signal<String> = use_signal(String::new);
    // The panel's own element: it takes the keyboard back from a value
    // typed, so the next key is the panel's again.
    let mut root: Signal<Option<Rc<MountedData>>> = use_signal(|| None);
    let playing = use_hook(Playing::default);
    // The plug-in's keymap: the editor's (a person's changes over the
    // factory's), else the factory's.
    let input = use_hook(|| {
        try_consume_context::<plugin_input::SharedInput>()
            .unwrap_or_else(|| plugin_input::SharedInput::new(plugin_input::PluginInput::factory(plugin_input::Offered::new("effects"))))
    });
    faces.library.want(&effect);
    let library = faces.library.read().map_err(|_| ());
    let Ok(library) = library else {
        return rsx! { div { "The faces library is unavailable." } };
    };
    let Some(package) = looks.shown(&library, &effect, face.as_deref()).cloned() else {
        if faces.library.is_loading(&effect) {
            return rsx! { div { "data-panel-loading": "", style: "width:100%; height:100%; background:#121419;" } };
        }
        return rsx! { div { style: "color:#8b93a3; padding:8px;", "No interface for {effect}." } };
    };
    let names = (effect == "eq").then(|| Names {
        words,
        tracks,
        profiles: faces.instruments.profiles(),
        shown: *faces.instruments.shown.read(),
    });
    let place = place.or(try_use_context::<At>().and_then(|At(place)| place));
    let package = package.at(place);
    let choices = view::choices(&library, &looks, &effect, &held);
    // The saved view isn't here: its Pro stands in, and is what's lit.
    let missing = face.clone().filter(|id| view::is_missing(&library, &effect, Some(id)));
    let own_pro = looks.own(&library, &effect).is_some_and(|p| p.face.id() == package.face.id());
    drop(library);
    let shown_id = package.face.id().to_string();
    let marked = view::pro_settings(&package.face, &held);
    let held_now = held.clone();
    let key = drawn_key(&package);
    let algorithm = package
        .face
        .schema()
        .selected_algorithm(&held)
        .map(str::to_string)
        .unwrap_or_default();

    let switch_to = {
        let (faces, effect, held) = (faces.clone(), effect.clone(), held.clone());
        move |to: Option<String>| {
            let changes = faces
                .library
                .read()
                .map(|l| view::switch(&l, &effect, to.as_deref(), &held))
                .unwrap_or_default();
            if !changes.is_empty() {
                on_change.call(changes);
            }
        }
    };
    let clear = {
        let (package, held) = (package.clone(), held.clone());
        move |_| on_change.call(view::clear_pro_settings(&package.face, &held))
    };
    let readout = touched.read().as_ref().and_then(|address| {
        let control = package.face.control(address)?;
        Some((address.clone(), control.label.clone(), package.face.text(address, &held_now)?))
    });
    let commit = {
        let package = package.clone();
        #[allow(unused_mut, reason = "the closure sets the entry signal")]
        move |(address, text): (String, String)| {
            match package.face.typed(&address, &text, effect_face::tempo(&held_now)) {
                Ok(edits) => on_change.call(view::changes(crate::sync::kept(&package.face, &held_now, edits))),
                Err(why) => tracing::info!(target: "faces", %why, "typed value refused"),
            }
            entry.set(None);
            take_keyboard(root);
        }
    };
    let host = try_use_context::<HostHeader>();
    let bar_hidden = host.is_some_and(|host| host.stands_in());
    let drawn = package.clone();
    let pressed = playing.clone();
    let mut regions = faces.instruments.shown;
    let on_heard = use_callback(move |heard: Heard| {
        // (A drawer opened or a page turned is nobody's value to type.)
        if let Some(address) = heard.touched.filter(|a| drawn.face.control(a).is_none_or(|c| !c.is_a_page())) {
            touched.set(Some(address));
            touched_at.set(pressed.pressed());
        }
        if let Some(address) = heard.entry {
            entry_at.set(pressed.pressed());
            entry.set(Some((address, String::new())));
        }
        let (asked, changes): (Vec<Change>, Vec<Change>) =
            (heard.changes.into_iter()).partition(|c| matches!(c, Change::Pick(_) | Change::Ask(_) | Change::Regions(_)));
        for asked in asked {
            match asked {
                Change::Pick(key) => {
                    narrow.set(String::new());
                    picking.set(Some(key));
                }
                Change::Ask(ask) => {
                    if let Some(host) = host {
                        host.ask.call(ask);
                    }
                }
                Change::Regions(shown) => regions.set(shown),
                _ => {}
            }
        }
        let hold = |now: bool| {
            if let Some(on_hold) = on_hold.filter(|_| heard.held == Some(now)) {
                on_hold.call(now);
            }
        };
        hold(true);
        if !changes.is_empty() {
            on_change.call(changes);
        }
        hold(false);
    });
    use_let_go(&playing, move |heard| on_heard.call(heard));
    let picker = picking.read().clone().and_then(|key| {
        let (_, spec) = package.face.files().find(|(k, _)| *k == key)?;
        Some((key, spec.label.clone(), spec.accepts.clone()))
    });
    let picks = picker.is_some();
    let sources = try_use_context::<FileSources>();
    let (face_width, face_height) = package.face.size();
    // The native canvas takes the wheel for its knobs. Give each
    // direction a reachable button even on a screen without scroll bars.
    let mut viewport = use_signal(|| (0_f64, 0_f64));
    let mut offset = use_signal(|| (0_f64, 0_f64));
    let (vw, vh) = viewport();
    let (across, down) = ((face_width - vw).max(0.), (face_height - vh).max(0.));
    let (x, y) = (offset().0.min(across), offset().1.min(down));
    let canvas_size = if actual_size() {
        format!(
            "position:absolute;left:-{x}px;top:-{y}px;width:{}px;height:{}px;",
            face_width.max(vw),
            face_height.max(vh)
        )
    } else {
        "width:100%;height:100%;".to_owned()
    };
    let over_control = entry.read().is_some().then(|| *entry_at.read()).map_or_else(String::new, |(x, y)| {
        let (x, y) = ((x - 44.0).max(0.0), (y - 15.0).max(0.0));
        format!("position:absolute; z-index:20; left:{x}px; top:{y}px; width:88px; height:30px; box-sizing:border-box; padding:5px 10px; background:#ececec; color:#0a0a0a; border:0; border-radius:7px; outline:none; font-size:14px; font-weight:600;")
    });
    let bar = "display:flex; flex-shrink:0; align-items:flex-start; gap:6px; padding:4px 8px; background:#121419; border-bottom:1px solid #2c313b; font-size:11px; color:#d9dde5; font-family:Fira Sans, DejaVu Sans, sans-serif;";
    let accent = accent();
    let chip = |on: bool| {
        if on {
            format!(
                "flex:0 0 auto; white-space:nowrap; min-height:24px; padding:2px 8px; border-radius:4px; border:1px solid {accent}; background:{accent}30; color:#d9dde5;"
            )
        } else {
            "flex:0 0 auto; white-space:nowrap; min-height:24px; padding:2px 8px; border-radius:4px; border:1px solid #2c313b; background:#14171c; color:#8b93a3;".to_owned()
        }
    };
    rsx! {
        div { "data-effect-panel": "{effect}", "data-face": "{shown_id}", "data-algorithm": "{algorithm}", "data-expanded": "{expanded}",
            style: if expanded() { "position:fixed; left:0; top:{top}px; width:100vw; height:calc(100vh - {top}px); z-index:1000; display:flex; flex-direction:column; background:#121419; outline:none;" } else { "position:relative; display:flex; flex-direction:column; width:100%; height:100%; background:#121419; outline:none;" },
            // Takes the keyboard on a click: a key is the plug-in keymap's
            // (a key it doesn't bind goes on to the host).
            tabindex: "0",
            onmounted: move |e: MountedEvent| root.set(Some(e.data())),
            onkeydown: {
                let (package, held, mut commit, playing) = (package.clone(), held.clone(), commit.clone(), playing.clone());
                move |e: KeyboardEvent| {
                    if let Some(modifier) = modifier(&e.key()) {
                        playing.act(|hand, panel, _| hand.modifier(panel, modifier, true));
                        return;
                    }
                    // Over the list of files, the keys are its field's, and
                    // Escape puts the list away (not the window).
                    if picks {
                        if face_key(&e.key()) == Some(FaceKey::Escape) {
                            e.prevent_default();
                            e.stop_propagation();
                            picking.set(None);
                            take_keyboard(root);
                        }
                        return;
                    }
                    // Typing in the header's field, its keys are its own.
                    let typing = entry.peek().clone();
                    // Escape leaves the value as it was, and the keys are
                    // the panel's again.
                    if typing.is_some() && face_key(&e.key()) == Some(FaceKey::Escape) {
                        e.prevent_default();
                        e.stop_propagation();
                        entry.set(None);
                        take_keyboard(root);
                        return;
                    }
                    let to_face = || {
                        if typing.is_some() {
                            return false;
                        }
                        let Some(heard) = playing.key_down(&e) else { return false };
                        e.prevent_default();
                        e.stop_propagation();
                        on_heard.call(heard);
                        true
                    };
                    let removes = matches!(face_key(&e.key()), Some(FaceKey::Delete | FaceKey::Backspace)) && playing.has_picked();
                    if (removes || playing.wants_keyboard()) && to_face() {
                        return;
                    }
                    let mods = e.modifiers();
                    let mods = key_bindings::Modifiers { ctrl: mods.ctrl(), alt: mods.alt(), shift: mods.shift(), meta: mods.meta() };
                    let key = match input.key_down(&plugin_input::controls::context(), &e.key().to_string(), mods) {
                        plugin_input::KeyDown::Run(call) => plugin_input::controls::ControlKey::named(&call.name).map(|key| (key, call)),
                        plugin_input::KeyDown::Repeat => return,
                        plugin_input::KeyDown::Pass => None,
                    };
                    let Some((key, call)) = key else {
                        to_face();
                        return;
                    };
                    // Typing, the field keeps every key but the one that
                    // commits it (Enter).
                    if let Some(typed) = typing {
                        if key == plugin_input::controls::ControlKey::TypeValue {
                            e.prevent_default();
                            commit(typed);
                        }
                        return;
                    }
                    let plugin = input.read().plugin().to_owned();
                    let keyed = plugin_input::traced(&plugin, &call.name, plugin_input::Source::Key, || view::keyed(&package, &held, touched.peek().as_deref(), key));
                    match keyed {
                        Some(view::Keyed::Type(address)) => {
                            entry_at.set(*touched_at.peek());
                            entry.set(Some((playing.said(address), String::new())));
                        }
                        Some(view::Keyed::Changes(changes)) => on_change.call(changes),
                        None => return,
                    }
                    e.prevent_default();
                }
            },
            onkeyup: {
                let playing = playing.clone();
                move |e: KeyboardEvent| on_heard.call(playing.key_up(&e))
            },
            onfocusout: {
                let playing = playing.clone();
                move |_| on_heard.call(playing.unfocus())
            },
            // With no bar to type in, a value is typed over its control.
            if bar_hidden && let Some((address, text)) = entry.read().clone() {
                ValueEntry { now: package.face.text(&address, &held), place: "{over_control}", address, text, entry }
            }
            if !bar_hidden {
            div { style: "{bar}",
                // As many rows as the views need, so what's beside them (the
                // way to the whole window) is always in reach.
                div { style: "flex:1 1 0; min-width:0; display:flex; flex-wrap:wrap; align-items:center; gap:4px 6px;",
                    for choice in choices {
                        {
                            let on = choice.id.as_deref().map_or(own_pro, |id| id == package.face.id());
                            let to = choice.id.clone();
                            let switch_to = switch_to.clone();
                            let title = if choice.fits { String::new() } else { format!("Switches the algorithm to {}", choice.algorithm.clone().unwrap_or_default()) };
                            rsx! {
                                button { "data-view": "{choice.id.clone().unwrap_or_else(|| \"pro\".into())}", title: "{title}", style: "{chip(on)}", onclick: move |_| switch_to(to.clone()), "{choice.name}" }
                            }
                        }
                    }
                    if let Some(id) = missing {
                        span { "data-missing-view": "{id}", title: "This block was saved with the view {id}, which isn't installed here. Its choice is kept until another is picked.", style: "color:#8b93a3;", "{id} isn't installed" }
                    }
                    if !marked.is_empty() {
                        span { "data-pro-settings": "{marked.len()}", title: "Set in Pro and kept: {marked.join(\", \")}", style: "padding:2px 8px; border-radius:4px; border:1px solid #f7b955; color:#f7b955;",
                            "Pro settings active · {marked.len()}"
                        }
                        button { "data-clear-pro-settings": "", style: "{chip(false)}", onclick: clear, "Clear" }
                    }
                }
                // Kept free while nothing is touched: a readout that comes up
                // under a hand must not push the views, and the panel, about.
                div { style: "flex:0 1 190px; min-width:0; display:flex; justify-content:flex-end; overflow:hidden;",
                    if let Some((address, text)) = entry.read().clone() {
                        // A form: Enter submits it, as a text field's own; leaving
                        // the field lets the entry go.
                        ValueEntry { address, text, entry, place: "width:110px; background:#14171c; color:#d9dde5; border:1px solid {accent}; border-radius:4px; padding:1px 6px;" }
                    } else if let Some((address, label, text)) = readout {
                        button { "data-readout": "{address}", title: "Type a value", style: "{chip(false)} min-width:150px; text-align:right;",
                            onclick: {
                                let playing = playing.clone();
                                move |_| entry.set(Some((playing.said(address.clone()), String::new())))
                            },
                            "{label}: {text}"
                        }
                    }
                }
                if actual_size() {
                    for (label,title,dx,dy) in [("←","Left",-1.,0.),("→","Right",1.,0.),("↑","Up",0.,-1.),("↓","Down",0.,1.)]{
                        if (dx!=0. && across>0.) || (dy!=0. && down>0.){
                            button{style:"{chip(false)}",title,onclick:move |_|offset.set(((x+dx*vw*0.75).clamp(0.,across),(y+dy*vh*0.75).clamp(0.,down))),"{label}"}
                        }
                    }
                }
                button { "data-panel-size":"{actual_size}", style:"{chip(actual_size())}", title:"Switch between fit and actual size", onclick: move |_| {offset.set((0.,0.));actual_size.toggle()},
                    if actual_size() {"Fit"} else {"100%"}
                }
                button { "data-panel-expand": "{expanded}", title: if expanded() { "Back to its place" } else { "Over the whole window" }, style: "{chip(expanded())}",
                    onclick: move |_| expanded.toggle(),
                    if expanded() { "Close" } else { "Expand" }
                }
            }
            }
            div { style: "position:relative;flex:1 1 0; min-height:0; min-width:0; overflow:hidden;",
                onresize:move |e|if let Ok(size)=e.get_content_box_size(){viewport.set((size.width,size.height))},
                div {style:"{canvas_size}",
                // Keyed by the package and the library's read: another one is a
                // new surface, not the last one kept (a key counts in a list).
                for key in [key.clone()] {
                    Drawn { key: "{key}", package: Shared(Arc::clone(&package)), held: held.clone(), live, slot:slot.clone(), files: files.clone(), names: names.clone(), playing: playing.clone(), on_heard }
                }
            }
            }
            if let Some((key, label, accepts)) = picker {
                crate::picker::FilePicker {
                    label,
                    offered: sources.as_ref().map_or_else(|| crate::files::in_signal_home(&accepts), |s| (s.0)(&accepts)),
                    chosen: package.face.file(&key, &files),
                    narrow,
                    on_pick: {
                        let (package, files) = (package.clone(), files.clone());
                        move |path: Option<String>| {
                            if let Some(change) = view::choose_file(&package.face, &key, path.as_deref(), &files) {
                                on_change.call(vec![change]);
                            }
                            picking.set(None);
                            take_keyboard(root);
                        }
                    },
                    on_close: move |_| {
                        picking.set(None);
                        take_keyboard(root);
                    },
                }
            }
        }
    }
}

/// The app's accent (`#rrggbb`), for what is on or being typed in the
/// panel. Given as a context by the app; the panel's own blue without it.
#[derive(Clone, Copy)]
pub struct Accent(pub &'static str);

fn accent() -> &'static str {
    try_consume_context::<Accent>().map_or("#38bdf8", |accent| accent.0)
}

/// `element` takes the keyboard: the panel's own, back from what was typed.
pub(crate) fn take_keyboard(element: Signal<Option<Rc<MountedData>>>) {
    if let Some(element) = element.peek().clone() {
        spawn(async move {
            let _ = element.set_focus(true).await;
        });
    }
}

/// The value being typed. Enter commits it (the panel's keymap, as the
/// key bubbles out); Escape or leaving the field lets the entry go. It holds the
/// keyboard while it's open, so the window's keys stand aside for the
/// typing. `now` is what the value is, seen until something is typed.
#[component]
fn ValueEntry(address: String, text: String, entry: Signal<Option<(String, String)>>, now: Option<String>, place: String) -> Element {
    let _typing = use_hook(|| Rc::new(keyboard_focus::claim()));
    rsx! {
        input {
            "data-value-entry": "{address}",
            autofocus: true,
            style: "{place}",
            placeholder: now,
            value: "{text}",
            oninput: move |e| entry.set(Some((address.clone(), e.value()))),
            onblur: move |_| entry.set(None),
        }
    }
}

/// Where a host's file pickers find files: the files with any of these
/// extensions. Without one, the Signal home's.
#[derive(Clone)]
pub struct FileSources(pub Arc<Offering>);

/// What finds the files with any of some extensions.
pub type Offering = dyn Fn(&[String]) -> Vec<crate::files::Offered> + Send + Sync;

/// What a drawing of `package` is keyed by: the same one stays as it is
/// when others are read, one read again is drawn anew. (Its drawing holds
/// it, so another can't take its address meanwhile.)
pub(crate) fn drawn_key(package: &Arc<face_library::Package>) -> String {
    format!("{}@{:p}", package.face.id(), Arc::as_ptr(package))
}

/// Where the effects of a window are played, for those that have a drawing
/// for it (none, a window on a desk): a context the window's owner provides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct At(pub Option<Place>);

/// A package as a prop: the same one while it is the same read.
#[derive(Clone)]
pub(crate) struct Shared(pub(crate) Arc<face_library::Package>);

impl PartialEq for Shared {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[component]
pub(crate) fn Drawn(
    /// A graph embedded in a shallow rack fills both axes. Pointer conversion
    /// uses this same transform in reverse.
    #[props(default)]
    fill_graph: bool,
    slot: Option<String>,
    package: Shared,
    held: Held,
    live: Option<Callback<(), Feeds>>,
    #[props(default)] files: effect_face::Files,
    names: Option<Names>,
    playing: Playing,
    /// What is over it plays it.
    #[props(default)]
    by_fingers: bool,
    #[props(default)] embedded: bool,
    on_heard: EventHandler<Heard>,
) -> Element {
    let menu = try_use_context::<EnvelopeHost>();
    let slot = menu.and_then(|_| slot.as_deref()?.parse::<u64>().ok());
    let Shared(package) = package;
    // Another view, or a package read again, is another drawing: the last
    // one's button is let go and its changes said first.
    let played: Rc<RefCell<Played>> = use_hook(|| {
        let update = dioxus::dioxus_vdom::schedule_update();
        let panel = try_consume_context::<Faces>().map_or_else(
            || PanelSurface::new(Arc::clone(&package)),
            |faces| faces.library.ahead.take(&package),
        );
        let played = Rc::new(RefCell::new(Played::new(panel, update)));
        if by_fingers || embedded {
            played.borrow_mut().motion = Some(Default::default());
        }
        let last = playing.put(&played);
        if !last.is_empty() {
            spawn(async move { on_heard.call(last) });
        }
        played
    });
    use_drop({
        let (playing, played) = (playing.clone(), Rc::clone(&played));
        move || {
            let last = playing.take(&played);
            if !last.is_empty() {
                on_heard.call(last);
            }
        }
    });
    let host = try_use_context::<HostHeader>();
    let mut host_shown: Signal<Option<HostBar>> = use_signal(|| None);
    if let Some(host) = host {
        let bar = host.bar.read().clone();
        if host_shown.peek().as_ref() != Some(&bar) {
            played.borrow_mut().panel.show_host(Some(&bar));
            host_shown.set(Some(bar));
        }
    }
    let has_header = use_hook(|| played.borrow().panel.has_host_header());
    use_effect(move || {
        if let Some(mut host) = host
            && *host.drawn.peek() != has_header
        {
            host.drawn.set(has_header);
        }
    });
    let less = less_motion();
    let mut less_shown = use_signal(|| false);
    if *less_shown.peek() != less {
        played.borrow_mut().panel.show_less_motion(less);
        less_shown.set(less);
    }
    let mut shown: Signal<Option<Held>> = use_signal(|| None);
    if shown.peek().as_ref() != Some(&held) {
        played.borrow_mut().panel.show(&held);
        shown.set(Some(held));
    }
    let mut files_shown: Signal<Option<effect_face::Files>> = use_signal(|| None);
    if files_shown.peek().as_ref() != Some(&files) {
        played.borrow_mut().panel.show_files(&files);
        files_shown.set(Some(files));
    }
    if let Some(names) = names {
        played.borrow_mut().panel.show_names(names);
    }
    let layers = use_hook(|| {
        let pictures = if !by_fingers && !embedded {
            try_consume_context::<Pictures>()
        } else {
            None
        };
        LAYERS.map(|layer| {
            let widget = Painted {
                pictures: pictures.clone(),
                embedded,
                textured: false,
                tiny: false,
                recorded: None,
                fill_graph,
                slot,
                layer,
                played: Rc::clone(&played),
            };
            // A meter or playhead elsewhere can repaint the whole page. Reuse
            // this layer's texture until it has a change of its own.
            #[cfg(not(target_arch = "wasm32"))]
            return dioxus_native_dom::CustomWidgetAttr::new(fts_audio_ui::widget::Rasterized::new(widget));
            // A page in a browser draws a widget on a canvas.
            #[cfg(target_arch = "wasm32")]
            return web_canvas::Hosted::new(widget);
        })
    });
    let [under, moving, over] = layers;
    if let Some(EnvelopeHost(mut request)) = menu
        && let Some(value) = played.borrow_mut().context.take()
    {
        spawn(async move {
            request.set(Some(value));
        });
    }
    let taken = std::mem::take(&mut played.borrow_mut().heard);
    if !taken.is_empty() {
        spawn(async move { on_heard.call(taken) });
    }
    const LAYER: &str = "position:absolute; inset:0; display:block; width:100%; height:100%;";
    #[cfg(target_arch = "wasm32")]
    let drawn = rsx! {
        for widget in [under, moving, over] {
            web_canvas::WidgetCanvas { widget, style: "{LAYER} pointer-events:none;" }
        }
    };
    #[cfg(not(target_arch = "wasm32"))]
    let drawn = rsx! {
        object { style: "{LAYER} pointer-events:none;", data: under }
        object { style: "{LAYER} pointer-events:none;", data: moving }
        // The one on top is played.
        object { style: if by_fingers { "{LAYER} pointer-events:none;" } else { "{LAYER} touch-action:none;" }, "data-package": "{package.face.id()}", data: over }
    };
    rsx! {
        div { style: "position:relative; width:100%; height:100%;",
            {drawn}
            if let Some(live) = live {
                Fed { live, playing: playing.clone() }
            }
        }
    }
}

/// An effect's analysis feeds: each one's name and its values.
pub type Feeds = Vec<(String, Vec<f64>)>;

/// Nothing of its own on the page: it reads the feeds for the panel drawn
/// now, so that a new reading runs this and none of what is around it.
#[component]
fn Fed(live: Callback<(), Feeds>, playing: Playing) -> Element {
    let feeds = live.call(());
    if let Some(played) = playing.drawn() {
        let mut played = played.borrow_mut();
        let t = played.t();
        for (feed, values) in &feeds {
            let Played { panel, motion, .. } = &mut *played;
            if let Some(motion) = motion {
                motion.receive(panel, feed, values, t);
            } else {
                panel.feed(feed, values, t);
            }
        }
    }
    rsx! {}
}

/// A panel's layers from the bottom up, a texture each: while a spectrum
/// plays, only the one that moves is drawn again.
const LAYERS: [PanelLayer; 3] = [PanelLayer::Under, PanelLayer::Moving, PanelLayer::Over];

/// One layer of a panel on the page.
struct Painted {
    pictures: Option<Pictures>,
    embedded: bool,
    textured: bool,
    tiny: bool,
    // Software renderers have no texture to reuse on a page scroll.
    recorded: Option<((u32, u32, f64), Scene)>,
    fill_graph: bool,
    slot: Option<u64>,
    layer: PanelLayer,
    played: Rc<RefCell<Played>>,
}

impl Painted {
    /// An element point in the package's designed coordinates.
    fn designed(&self, x: f32, y: f32) -> (f64, f64) {
        self.played.borrow().designed(f64::from(x), f64::from(y))
    }

    /// `act` done by the hand, and what it did handed on.
    fn hand(&self, act: impl FnOnce(&mut Hand, &mut PanelSurface, f64) -> Heard) {
        let mut played = self.played.borrow_mut();
        let heard = played.act(act);
        played.hear(heard);
    }
}

fn mods(m: blitz_traits::events::Modifiers) -> Modifiers {
    Modifiers {
        fine: m.shift(),
        alt: m.ctrl() || m.meta(),
        option: m.alt(),
    }
}

/// A mouse button as a face knows it; the side buttons are the host's.
fn button(b: MouseEventButton) -> Option<Button> {
    match b {
        MouseEventButton::Main => Some(Button::Left),
        MouseEventButton::Secondary => Some(Button::Right),
        MouseEventButton::Auxiliary => Some(Button::Middle),
        MouseEventButton::Fourth | MouseEventButton::Fifth => None,
    }
}

/// Another finger beside the first: the panel is played with one.
fn is_other_finger(id: BlitzPointerId) -> bool {
    matches!(id, BlitzPointerId::Finger(n) if n > 0)
}

/// How many notches up a wheel turned. This is the window's own turn, above
/// nought going up; only what a web handler hears (`onwheel`) is turned
/// round. Shift turns a wheel sideways on some systems; the turn is the
/// same one.
fn notches(delta: &BlitzWheelDelta, mods: Modifiers) -> f64 {
    let (dx, dy) = match delta {
        BlitzWheelDelta::Lines(dx, dy) => (*dx, *dy),
        BlitzWheelDelta::Pixels(dx, dy) => (dx / 40.0, dy / 40.0),
    };
    if mods.fine && dy == 0.0 { dx } else { dy }
}

impl Widget for Painted {
    fn can_create_surfaces(&mut self, ctx: &mut dyn anyrender::RenderContext) {
        // Rasterized already keeps the texture on a GPU. A recording is
        // needed only when scrolling replays the picture into the page.
        self.textured = self.embedded && ctx.renderer_specific_context().is_some();
        if self.layer == PanelLayer::Moving
            && let Some(pictures) = &self.pictures
        {
            pictures.drew(Instant::now());
        }
        self.recorded = None;
    }

    fn handle_event(&mut self, event: &UiEvent) {
        match event {
            UiEvent::PointerDown(e)
            | UiEvent::PointerMove(e)
            | UiEvent::PointerUp(e)
            | UiEvent::PointerCancel(e)
            | UiEvent::PointerLeave(e)
                if is_other_finger(e.id) => {}
            UiEvent::PointerDown(e) => {
                let Some(button) = button(e.button) else { return };
                let press = Press {
                    at: self.designed(e.element.x, e.element.y),
                    button,
                    mods: mods(e.mods),
                };
                if let (Button::Right, Some(slot)) = (button, self.slot) {
                    let mut played = self.played.borrow_mut();
                    if let Some(key) = played.panel.drives_at(press.at.0, press.at.1) {
                        played.context = Some(EnvelopeRequest {
                            slot,
                            key,
                            x: e.coords.client_x,
                            y: e.coords.client_y,
                        });
                        (played.update)();
                        return;
                    }
                }
                self.played.borrow_mut().pressed = (e.element.x, e.element.y);
                self.hand(|hand, panel, t| hand.press(panel, press, t));
            }
            UiEvent::PointerMove(e) => {
                let at = self.designed(e.element.x, e.element.y);
                self.hand(|hand, panel, t| hand.moved(panel, at, mods(e.mods), t));
            }
            UiEvent::PointerUp(e) => {
                let Some(button) = button(e.button) else { return };
                let at = self.designed(e.element.x, e.element.y);
                self.hand(|hand, panel, t| hand.release(panel, at, button, t));
            }
            UiEvent::PointerCancel(_) => self.hand(Hand::cancel),
            UiEvent::PointerLeave(_) => self.hand(Hand::leave),
            UiEvent::Wheel(e) => {
                let at = self.designed(e.element.x, e.element.y);
                let mods = mods(e.mods);
                self.hand(|hand, panel, t| hand.wheel(panel, at, notches(&e.delta, mods), mods, t));
            }
            // Keys come through the element around the panel: the plug-in's
            // keymap has them first.
            UiEvent::KeyUp(_) | UiEvent::KeyDown(_) | UiEvent::Ime(_) | UiEvent::AppleStandardKeybinding(_) | UiEvent::Paste(_) => {}
        }
    }

    // Frames go on while something moves, also those it isn't painted in.
    fn requires_redraw(&self) -> bool {
        let played = self.played.borrow();
        self.layer == PanelLayer::Moving && (played.panel.needs_draw() || played.motion.as_ref().is_some_and(crate::motion::Motion::moving))
    }

    fn needs_redraw(&self) -> bool {
        let mut played = self.played.borrow_mut();
        let t = played.t();
        if self.layer == PanelLayer::Moving {
            let playing = played.motion.as_ref().is_some_and(crate::motion::Motion::moving);
            if self.tiny {
                return played.panel.cell_due(t, playing);
            }
            if playing {
                return true;
            }
            if let Some(pictures) = &self.pictures {
                return played.panel.window_due(t, pictures.room(Instant::now()));
            }
        }
        played.panel.layer_needs_draw(self.layer, t)
    }

    fn paint(&mut self, _ctx: &mut dyn anyrender::RenderContext, _styles: &ComputedStyles, width: u32, height: u32, scale: f64) -> Scene {
        let mut scene = Scene::new();
        if width < 2 || height < 2 {
            return scene;
        }
        let (w, h) = self.played.borrow().panel.size();
        let (bw, bh) = (f64::from(width) / scale.max(0.01), f64::from(height) / scale.max(0.01));
        self.tiny = self.embedded && bw <= 120.0 && bh <= 60.0;
        let size = (width, height, scale);
        if self.tiny
            && let Some((last, recording)) = &self.recorded
            && *last == size
            && !self.needs_redraw()
        {
            return recording.clone();
        }
        let fit = (bw / w).min(bh / h).max(0.01);
        let offset = ((bw - w * fit) / 2.0, (bh - h * fit) / 2.0);
        let view = if self.fill_graph {
            self.played.borrow_mut().panel.layout_row(bw, bh);
            Affine::IDENTITY
        } else {
            Affine::translate(offset) * Affine::scale(fit)
        };
        let mut played = self.played.borrow_mut();
        played.view = view;
        let t = played.t();
        if self.layer == PanelLayer::Moving {
            let Played { panel, motion, .. } = &mut *played;
            if let Some(motion) = motion {
                motion.advance(panel, t);
            }
            let changes = played.panel.poll(t);
            played.hear(Heard {
                changes,
                ..Heard::default()
            });
        }
        played
            .panel
            .paint_layer(self.layer, &mut AnyRender(&mut scene), Affine::scale(scale) * view, t);
        if self.layer == PanelLayer::Moving
            && let Some(pictures) = &self.pictures
        {
            pictures.drew(Instant::now());
        }
        self.recorded = None;
        if self.tiny && !self.textured {
            let commands = if scene.shared.is_empty() {
                scene.commands
            } else {
                scene.flattened()
            };
            scene = Scene::new();
            scene.append_shared(&Arc::new(commands), Affine::IDENTITY);
            self.recorded = Some((size, scene.clone()));
        }
        scene
    }
}

/// A block's view drawn alone, scaled to its box, with no header: a mixer
/// strip's slot, a rack row. Its gestures are the panel's.
#[component]
pub fn EffectView(
    /// The insert rack offers the effect's two main controls under its picture.
    #[props(default)]
    strip_controls: bool,
    #[props(default)] fill_graph: bool,
    slot: Option<String>,
    effect: String,
    held: Held,
    face: Option<String>,
    live: Option<Callback<(), Feeds>>,
    on_change: EventHandler<Vec<Change>>,
    /// As the panel's.
    on_hold: Option<EventHandler<bool>>,
) -> Element {
    let faces = use_context::<Faces>();
    let looks = use_looks();
    let held = use_held_tempo(held);
    let _ = faces.generation.read();
    faces.library.want(&effect);
    let package = faces
        .library
        .read()
        .ok()
        .and_then(|l| looks.shown(&l, &effect, face.as_deref()).cloned());
    let Some(original) = package else {
        return rsx! {};
    };
    let package = original.at(Some(Place::Strip));
    let fill_graph = !Arc::ptr_eq(&original, &package) && (fill_graph || package.scene.nodes.values().any(|node| node.name == "picture"));
    let key = drawn_key(&package);
    let playing = use_hook(Playing::default);
    let on_heard = move |heard: Heard| {
        let hold = |now: bool| {
            if let Some(on_hold) = on_hold.filter(|_| heard.held == Some(now)) {
                on_hold.call(now);
            }
        };
        hold(true);
        if !heard.changes.is_empty() {
            on_change.call(heard.changes);
        }
        hold(false);
    };
    use_let_go(&playing, on_heard);
    let size = if strip_controls { "flex:1; min-height:0;" } else { "height:100%;" };
    rsx! {
        div { "data-effect-view": "{effect}", "data-face": "{package.face.id()}", style: "width:100%; {size} outline:none;",
            onkeydown: {
                let playing = playing.clone();
                move |e: KeyboardEvent| {
                    if let Some(modifier) = modifier(&e.key()) {
                        playing.act(|hand, panel, _| hand.modifier(panel, modifier, true));
                    } else if let Some(heard) = playing.key_down(&e) {
                        e.prevent_default();
                        e.stop_propagation();
                        on_heard(heard);
                    }
                }
            },
            onkeyup: {
                let playing = playing.clone();
                move |e: KeyboardEvent| on_heard(playing.key_up(&e))
            },
            onfocusout: {
                let playing = playing.clone();
                move |_| on_heard(playing.unfocus())
            },
            if fill_graph && effect=="reverb" && package.face.control(crate::tail::RING).is_some() {
                decay::Decay {held:held.clone(),live,on_change,on_hold}
            } else {
                for key in [key.clone()] {
                Drawn { key: "{key}", package: Shared(Arc::clone(&package)), held: held.clone(), slot:slot.clone(), fill_graph, embedded: true, live, playing: playing.clone(), on_heard }
                }
            }
        }
        if strip_controls {
            crate::phone::StripKnobs { package: Shared(original), held, on_change, on_hold }
        }
    }
}

/// One line naming a block's view and the algorithm it runs, and the Pro
/// settings a face keeps: what a narrow place says when it can't draw the
/// view.
#[component]
pub fn ViewLabel(effect: String, held: Held, face: Option<String>) -> Element {
    let faces = use_context::<Faces>();
    let looks = use_looks();
    let _generation = *faces.generation.read();
    let Some(label) = faces
        .library
        .read()
        .ok()
        .and_then(|l| view::label(&l, &looks, &effect, face.as_deref(), &held))
    else {
        return rsx! {};
    };
    let algorithm = label.algorithm.clone().unwrap_or_default();
    let shown = if label.algorithm.is_none() || label.view == algorithm {
        label.view.clone()
    } else if label.view == "Pro" {
        format!("{algorithm} · Pro")
    } else {
        format!("{} · {algorithm}", label.view)
    };
    rsx! {
        div { "data-view-label": "{label.view}", "data-algorithm": "{algorithm}",
            style: "display:flex; align-items:center; gap:4px; height:16px; padding:0 6px; font-size:10px; color:#d9dde5; background:#121419; border-bottom:1px solid #2c313b; font-family:Fira Sans, DejaVu Sans, sans-serif; white-space:nowrap; overflow:hidden;",
            span { "{shown}" }
            if label.pro_settings > 0 {
                span { title: "{label.pro_settings} Pro settings kept", style: "width:6px; height:6px; border-radius:3px; background:#f7b955;" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Modifiers = Modifiers {
        fine: false,
        alt: false,
        option: false,
    };
    const SHIFT: Modifiers = Modifiers { fine: true, ..NONE };

    /// The window's own turn, as a mouse sends it: up is above nought.
    #[test]
    fn a_wheel_turned_up_is_notches_up() {
        assert_eq!(notches(&BlitzWheelDelta::Lines(0.0, 1.0), NONE), 1.0);
        assert_eq!(notches(&BlitzWheelDelta::Lines(0.0, -3.0), NONE), -3.0);
        assert_eq!(notches(&BlitzWheelDelta::Pixels(0.0, 80.0), NONE), 2.0);
        assert_eq!(notches(&BlitzWheelDelta::Lines(0.0, 1.0), SHIFT), 1.0);
        assert_eq!(notches(&BlitzWheelDelta::Lines(1.0, 0.0), SHIFT), 1.0, "turned sideways by Shift");
    }
}
