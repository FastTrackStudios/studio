//! A window with no screen: any Dioxus root laid out and drawn by Blitz on
//! the CPU, sent real pointer, key and wheel events through Blitz's own
//! event driver (hit-testing, bubbling, the view's handlers), and read back
//! as a structural tree and as pixels.
//!
//! Any root can be mounted: the whole Studio window, one view, a gallery
//! shot, one component. The clock is the caller's: nothing here reads wall
//! time.

use std::collections::HashMap;
use std::sync::Arc;

use blitz_dom::node::{ImageData, SpecialElementData, SvgImageData};
use blitz_dom::{BaseDocument, Document as _, DocumentConfig, Node, NodeId};
use blitz_traits::events::{
    BlitzKeyEvent, BlitzPointerEvent, BlitzPointerId, BlitzWheelDelta, BlitzWheelEvent, Code, Key, KeyState, Location, Modifiers,
    MouseEventButton, MouseEventButtons, PointerCoords, PointerDetails, UiEvent,
};
use blitz_traits::shell::{ColorScheme, Viewport};
use dioxus::prelude::VirtualDom;
use dioxus_native_dom::DioxusDocument;

use crate::tree::{Element, Tree};

/// The one font every headless window draws with, whatever the machine
/// has: FreeSans (GPL with the font exception), the engraver's copy, so
/// text has the same size and shape on every machine. Blitz is given it for
/// the page's text; for the text inside an SVG, see [`SvgText`].
const FONT: &[u8] = include_bytes!("../../../../music/engraving/engraver/fonts/FreeSans.ttf");

/// How an SVG is read with [`FONT`] as the only font there is, whatever
/// families its text names.
fn svg_options() -> usvg::Options<'static> {
    let mut fonts = usvg::fontdb::Database::new();
    fonts.load_font_data(FONT.to_vec());
    // A family it hasn't, and a generic one, is this one.
    fonts.set_serif_family("FreeSans");
    fonts.set_sans_serif_family("FreeSans");
    fonts.set_monospace_family("FreeSans");
    fonts.set_cursive_family("FreeSans");
    fonts.set_fantasy_family("FreeSans");
    usvg::Options {
        font_family: "FreeSans".into(),
        fontdb: Arc::new(fonts),
        ..usvg::Options::default()
    }
}

/// The page's inline SVGs, their text laid out in [`FONT`].
///
/// Blitz reads an inline `<svg>` (the pages the themes draw, every label of
/// theirs) with the fonts installed on the machine and has no setting for
/// another set, so a picture had the fonts of the machine it was drawn on.
/// Before a picture is drawn, each SVG with text in it is read again here.
#[derive(Default)]
struct SvgText {
    /// [`svg_options`], made for the first SVG with text in it.
    options: Option<usvg::Options<'static>>,
    /// Each SVG as last looked at, by its element: Blitz reads it anew when
    /// it changes, and until then there's nothing to do.
    read: HashMap<NodeId, Arc<usvg::Tree>>,
}

impl SvgText {
    fn in_our_font(&mut self, document: &mut BaseDocument) {
        let mut read = HashMap::with_capacity(self.read.len());
        let mut changed = Vec::new();
        document.visit(|id, node| {
            let Some(tree) = svg_of(node) else { return };
            read.insert(id, tree.clone());
            if !self.read.get(&id).is_some_and(|known| Arc::ptr_eq(known, tree)) {
                let source = node.outer_html();
                if source.contains("<text") {
                    changed.push((id, source));
                }
            }
        });
        for (id, mut source) in changed {
            if source.contains("currentColor") {
                source = source.replace("currentColor", &document.resolved_style_value(id, "color"));
            }
            // One that doesn't read is left as Blitz has it.
            let options = self.options.get_or_insert_with(svg_options);
            let Ok(svg) = SvgImageData::from_data(source.as_bytes(), options) else {
                continue;
            };
            read.insert(id, svg.tree.clone());
            if let Some(element) = document.get_node_mut(id).and_then(Node::element_data_mut) {
                element.special_data = SpecialElementData::Image(Box::new(ImageData::Svg(svg)));
            }
        }
        self.read = read;
    }
}

/// The SVG an `<svg>` element draws.
fn svg_of(node: &Node) -> Option<&Arc<usvg::Tree>> {
    let element = node.element_data().filter(|element| &*element.name.local == "svg")?;
    let SpecialElementData::Image(image) = &element.special_data else {
        return None;
    };
    match &**image {
        ImageData::Svg(svg) => Some(&svg.tree),
        ImageData::Raster(_) | ImageData::None => None,
    }
}

/// A point in the window, in pixels.
pub type At = (f32, f32);

/// The window's only loader: a `data:` URL's bytes (base64 or plain), at
/// once; any other URL is never answered, as with no network.
struct DataUrls;

impl blitz_traits::net::NetProvider for DataUrls {
    fn fetch(&self, _doc_id: usize, request: blitz_traits::net::Request, handler: Box<dyn blitz_traits::net::NetHandler>) {
        if request.url.scheme() != "data" {
            return;
        }
        let Some(bytes) = data_url_bytes(request.url.as_str()) else {
            return;
        };
        handler.bytes(request.url.to_string(), blitz_traits::net::Bytes::from(bytes));
    }
}

/// What a `data:` URL holds: its base64 decoded, or its text as it is.
fn data_url_bytes(url: &str) -> Option<Vec<u8>> {
    let (head, body) = url.strip_prefix("data:")?.split_once(',')?;
    if !head.ends_with(";base64") {
        return Some(body.as_bytes().to_vec());
    }
    let value = |c: u8| match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' | b'-' => Some(62),
        b'/' | b'_' => Some(63),
        _ => None,
    };
    let digits: Vec<u8> = body
        .bytes()
        .filter(|c| !c.is_ascii_whitespace() && *c != b'=')
        .map(value)
        .collect::<Option<_>>()?;
    let mut out = Vec::with_capacity(digits.len() * 3 / 4);
    for chunk in digits.chunks(4) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, d)| n | (u32::from(*d) << (18 - 6 * i)));
        out.extend_from_slice(&n.to_be_bytes()[1..chunk.len()]);
    }
    Some(out)
}

/// RGBA pixels, `width × height`.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({}x{})", self.width, self.height)
    }
}

/// One window, headless.
pub struct Headless {
    document: DioxusDocument,
    svg_text: SvgText,
    size: (u32, u32),
    /// Device pixels per layout pixel: the picture is `size` × this.
    scale: f32,
    held: Modifiers,
    /// Where the pointer is now, so a key or a release goes where it was.
    pub pointer: Option<At>,
    /// The last press: where, and when on the runner's clock.
    pressed: Option<(At, f64)>,
    /// When it was on the wall's clock, and how many presses in a row it
    /// made: what Blitz counts a double click by.
    row: Option<(std::time::Instant, u32)>,
    /// How far this press was moved off the spot asked for (see `down`).
    nudged: (f32, f32),
    /// The runner's clock when the window last settled.
    now_ms: f64,
    /// An event sent since [`Headless::take_ran`] made something run.
    ran: bool,
    /// The key being sent is one held ([`Headless::key_repeat`]).
    repeating: bool,
    /// Presses are a finger's ([`Headless::by_finger`]).
    finger: bool,
    /// The fingers on the screen, in the order they came down
    /// ([`Headless::finger_down`]).
    fingers: Vec<(u64, At)>,
    /// They are another finger's, the first still down.
    second: bool,
}

/// How far, in pixels, Blitz lets two presses be apart and still count as
/// one double click (`blitz-dom`'s `handle_mousedown`).
const SAME_SPOT_PX: f32 = 2.0;

/// How soon after a press the next one makes a double click of them, by the
/// wall's clock (`blitz-dom`'s `handle_pointerdown`).
const DOUBLE_CLICK: std::time::Duration = std::time::Duration::from_millis(500);

impl Headless {
    /// `vdom` (its root and contexts already given) in a window `size` pixels, built once.
    pub fn new(vdom: VirtualDom, size: (u32, u32), now_ms: f64) -> Headless {
        Headless::scaled(vdom, size, 1.0, now_ms)
    }

    /// As [`Headless::new`], drawn at `scale` device pixels a layout pixel
    /// (2: a Retina screen's): laid out at `size`, the picture `size` ×
    /// `scale`. Presses and [`Headless::find`] stay in layout pixels.
    pub fn scaled(vdom: VirtualDom, size: (u32, u32), scale: f32, now_ms: f64) -> Headless {
        let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
        let device = device_size(size, scale);
        let mut document = DioxusDocument::new(
            vdom,
            DocumentConfig {
                viewport: Some(Viewport::new(device.0, device.1, scale, ColorScheme::Dark)),
                font_ctx: Some(blitz_dom::build_single_font_ctx(FONT)),
                // Inner HTML parsed as the window parses it: the pages a
                // view hosts are SVG markup.
                html_parser_provider: Some(std::sync::Arc::new(blitz_html::HtmlProvider)),
                // `data:` URLs read as the window's loader reads them (an
                // icon bundled in the app); nothing else is fetched.
                net_provider: Some(std::sync::Arc::new(DataUrls)),
                ..Default::default()
            },
        );
        document.initial_build();
        let mut headless = Headless {
            document,
            svg_text: SvgText::default(),
            size,
            scale,
            held: Modifiers::empty(),
            pointer: None,
            pressed: None,
            row: None,
            nudged: (0.0, 0.0),
            now_ms,
            ran: false,
            repeating: false,
            finger: false,
            fingers: Vec::new(),
            second: false,
        };
        headless.settle(now_ms);
        headless
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// The presses after are a finger's on a touch screen, or (false) the mouse's.
    pub fn by_finger(&mut self, finger: bool) {
        self.finger = finger;
    }

    /// The presses after are a second finger's, the first one's still down,
    /// or (false) the first's again.
    pub fn by_second_finger(&mut self, second: bool) {
        self.second = second;
    }

    /// The window made `size` layout pixels, and laid out again.
    pub fn resize(&mut self, size: (u32, u32), now_ms: f64) {
        self.size = size;
        let device = device_size(size, self.scale);
        let viewport = Viewport::new(device.0, device.1, self.scale, ColorScheme::Dark);
        self.document.inner_mut().set_viewport(viewport);
        self.settle(now_ms);
    }

    /// Run what's due (handlers, spawned tasks, re-renders) and lay out
    /// again, until nothing changes. Whether anything ran.
    pub fn settle(&mut self, now_ms: f64) -> bool {
        self.now_ms = now_ms;
        let mut any = false;
        for _ in 0..8 {
            let mut worked = self.document.poll(None);
            self.document.inner_mut().resolve(now_ms);
            // Elements told the size they got, and what that changes run
            // and laid out in the next round, as the window does it.
            worked |= self.document.layout_done();
            any |= worked;
            if !worked {
                break;
            }
        }
        any
    }

    /// Settled again and again in real time until nothing has run for
    /// `quiet`, or `most` has passed: what a page finishes on a thread of
    /// its own (a chart's engraving) arrives before the picture.
    pub fn settle_until_quiet(&mut self, now_ms: f64, quiet: std::time::Duration, most: std::time::Duration) {
        let began = std::time::Instant::now();
        let mut last_work = began;
        while began.elapsed() < most {
            if self.settle(now_ms) {
                last_work = std::time::Instant::now();
            } else if last_work.elapsed() >= quiet {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    /// `f` inside the window's runtime, where its signals may be read and set.
    pub fn in_runtime<R>(&mut self, f: impl FnOnce() -> R) -> R {
        self.document.vdom.in_runtime(f)
    }

    // ── what a person does ───────────────────────────────────────────────

    /// Hold `held` (Ctrl, Alt, Shift, Meta) for the events after.
    pub fn hold(&mut self, held: Modifiers) {
        self.held = held;
    }

    /// A key pressed with modifiers held, as a person writes it (`ctrl+2`,
    /// `cmd+shift+z`, `alt+3`, `space`): the modifiers let go after.
    /// False when a modifier's name isn't one.
    pub fn press(&mut self, combo: &str, now_ms: f64) -> bool {
        let mut parts: Vec<&str> = combo.split('+').map(str::trim).collect();
        let Some(key) = parts.pop().filter(|key| !key.is_empty()) else {
            return false;
        };
        let mut held = Modifiers::empty();
        for part in parts {
            held |= match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => Modifiers::CONTROL,
                "alt" | "option" => Modifiers::ALT,
                "shift" => Modifiers::SHIFT,
                "cmd" | "meta" | "super" => Modifiers::META,
                _ => return false,
            };
        }
        let key = if key.eq_ignore_ascii_case("space") { " " } else { key };
        self.hold(held);
        self.key(key, now_ms);
        self.hold(Modifiers::empty());
        true
    }

    fn pointer_event(&self, at: At, buttons: MouseEventButtons) -> BlitzPointerEvent {
        self.pointer_event_of(at, MouseEventButton::Main, buttons)
    }

    fn pointer_event_of(&self, at: At, button: MouseEventButton, buttons: MouseEventButtons) -> BlitzPointerEvent {
        BlitzPointerEvent {
            id: if self.finger {
                BlitzPointerId::Finger(if self.second { 2 } else { 1 })
            } else {
                BlitzPointerId::Mouse
            },
            is_primary: !self.second,
            coords: PointerCoords {
                page_x: at.0,
                page_y: at.1,
                screen_x: at.0,
                screen_y: at.1,
                client_x: at.0,
                client_y: at.1,
            },
            button,
            buttons,
            mods: self.held,
            details: PointerDetails::default(),
            element: Default::default(),
            active_pointers: Arc::default(),
        }
    }

    fn send(&mut self, event: UiEvent, now_ms: f64) {
        self.document.handle_ui_event(event);
        self.ran |= self.settle(now_ms);
    }

    /// Whether anything ran (a render, a task) for the events sent since
    /// this was last asked: a window draws another frame when something
    /// did. After an event for which nothing did, it goes on showing the
    /// last one.
    pub fn take_ran(&mut self) -> bool {
        std::mem::take(&mut self.ran)
    }

    /// A press at `at`. Blitz makes a second press a double click by the
    /// wall clock (within 500 ms of the last, on the same spot), which a run
    /// doesn't keep: so a double click is two presses at one moment of the
    /// runner's clock, and a press on the spot of one from an earlier moment
    /// is moved a few pixels, so separate steps never make one however long
    /// the frames between them took to draw.
    pub fn down(&mut self, at: At, now_ms: f64) {
        let again = self
            .pressed
            .is_some_and(|(was, when)| when != now_ms && (was.0 - at.0).abs() <= SAME_SPOT_PX && (was.1 - at.1).abs() <= SAME_SPOT_PX);
        self.nudged = if again { (SAME_SPOT_PX + 1.0, 0.0) } else { (0.0, 0.0) };
        let at = self.moved(at);
        let same = self
            .pressed
            .is_some_and(|(was, _)| (was.0 - at.0).abs() <= SAME_SPOT_PX && (was.1 - at.1).abs() <= SAME_SPOT_PX);
        let before = self.row.filter(|(when, _)| same && when.elapsed() < DOUBLE_CLICK);
        self.row = Some((std::time::Instant::now(), before.map_or(1, |(_, presses)| presses + 1)));
        self.pressed = Some((at, now_ms));
        self.pointer = Some(at);
        self.send(UiEvent::PointerDown(self.pointer_event(at, MouseEventButtons::Primary)), now_ms);
    }

    /// A double click at `at` as a hand makes one: pressed, let go and
    /// pressed again, the pointer a pixel on. On a computer too busy to draw
    /// between the two within half a second Blitz counts two clicks: it's
    /// pressed until two counted as one, and never once more.
    ///
    /// # Panics
    ///
    /// If no two presses in a row were ever that quick.
    pub fn double_click(&mut self, (x, y): At, now_ms: f64) {
        for press in 0..40 {
            let on = (press % 2) as f32;
            self.move_to((x + on, y), false, now_ms);
            self.down((x + on, y), now_ms);
            self.move_to((x + on, y + on), true, now_ms);
            self.up((x + on, y + on), now_ms);
            if self.row.is_some_and(|(_, presses)| presses == 2) {
                return;
            }
        }
        panic!("never two presses within half a second: this computer is too busy");
    }

    /// `at` moved as this press was.
    fn moved(&self, at: At) -> At {
        (at.0 + self.nudged.0, at.1 + self.nudged.1)
    }

    pub fn move_to(&mut self, at: At, pressed: bool, now_ms: f64) {
        let at = if pressed { self.moved(at) } else { at };
        self.pointer = Some(at);
        let buttons = if pressed {
            MouseEventButtons::Primary
        } else {
            MouseEventButtons::None
        };
        self.send(UiEvent::PointerMove(self.pointer_event(at, buttons)), now_ms);
    }

    pub fn up(&mut self, at: At, now_ms: f64) {
        let at = self.moved(at);
        self.nudged = (0.0, 0.0);
        self.pointer = Some(at);
        self.send(UiEvent::PointerUp(self.pointer_event(at, MouseEventButtons::None)), now_ms);
    }

    /// Finger `id` put on the screen at `at`, beside those already there:
    /// the page is told of them all, as a real screen's window tells it
    /// (a pinch is two of these).
    pub fn finger_down(&mut self, id: u64, at: At, now_ms: f64) {
        self.fingers.retain(|(other, _)| *other != id);
        self.fingers.push((id, at));
        let event = self.finger_event(id, at, MouseEventButtons::Primary);
        self.send(UiEvent::PointerDown(event), now_ms);
    }

    /// Finger `id`, on the screen, moved to `at`.
    pub fn finger_moved(&mut self, id: u64, at: At, now_ms: f64) {
        if let Some(finger) = self.fingers.iter_mut().find(|(other, _)| *other == id) {
            finger.1 = at;
            let event = self.finger_event(id, at, MouseEventButtons::Primary);
            self.send(UiEvent::PointerMove(event), now_ms);
        }
    }

    /// Finger `id` lifted where it was: the page is told of those left.
    pub fn finger_up(&mut self, id: u64, now_ms: f64) {
        if let Some(at) = self.lifted(id) {
            let event = self.finger_event(id, at, MouseEventButtons::None);
            self.send(UiEvent::PointerUp(event), now_ms);
        }
    }

    /// Finger `id` taken by the system (a call, a swipe home): cancelled.
    pub fn finger_cancelled(&mut self, id: u64, now_ms: f64) {
        if let Some(at) = self.lifted(id) {
            let event = self.finger_event(id, at, MouseEventButtons::None);
            self.send(UiEvent::PointerCancel(event), now_ms);
        }
    }

    /// Finger `id` off the screen: where it was, if it was there.
    fn lifted(&mut self, id: u64) -> Option<At> {
        let index = self.fingers.iter().position(|(other, _)| *other == id)?;
        Some(self.fingers.remove(index).1)
    }

    /// What finger `id` did at `at`, with every finger on the screen.
    fn finger_event(&self, id: u64, at: At, buttons: MouseEventButtons) -> BlitzPointerEvent {
        let one = |id: u64, at: At, buttons| BlitzPointerEvent {
            id: BlitzPointerId::Finger(id),
            is_primary: self.fingers.first().is_none_or(|(first, _)| *first == id),
            ..self.pointer_event(at, buttons)
        };
        let event = one(id, at, buttons);
        let down = self.fingers.iter().map(|(id, at)| one(*id, *at, MouseEventButtons::Primary));
        event.active_pointers.borrow_mut().extend(down);
        event
    }

    /// The middle button pressed at `at` (a pan, as a person drags one).
    pub fn middle_down(&mut self, at: At, now_ms: f64) {
        self.pointer = Some(at);
        let event = self.pointer_event_of(at, MouseEventButton::Auxiliary, MouseEventButtons::Auxiliary);
        self.send(UiEvent::PointerDown(event), now_ms);
    }

    /// The pointer moved to `at` with the middle button held.
    pub fn middle_move(&mut self, at: At, now_ms: f64) {
        self.pointer = Some(at);
        let event = self.pointer_event_of(at, MouseEventButton::Auxiliary, MouseEventButtons::Auxiliary);
        self.send(UiEvent::PointerMove(event), now_ms);
    }

    /// The middle button let go at `at`.
    pub fn middle_up(&mut self, at: At, now_ms: f64) {
        self.pointer = Some(at);
        let event = self.pointer_event_of(at, MouseEventButton::Auxiliary, MouseEventButtons::None);
        self.send(UiEvent::PointerUp(event), now_ms);
    }

    /// The wheel turned at `at`: `lines` down (negative: up).
    pub fn wheel(&mut self, at: At, lines: f64, now_ms: f64) {
        self.move_to(at, false, now_ms);
        // As a real window sends it (winit's): positive is up, so a wheel
        // turned `lines` down is sent negative.
        let event = BlitzWheelEvent {
            delta: BlitzWheelDelta::Lines(0.0, -lines),
            coords: self.pointer_event(at, MouseEventButtons::None).coords,
            buttons: MouseEventButtons::None,
            mods: self.held,
            element: Default::default(),
        };
        self.send(UiEvent::Wheel(event), now_ms);
    }

    /// The wheel turned at `at` as [`Headless::wheel`], and the frame that
    /// follows, timed ([`Headless::frame_cost`]): the event handled, the
    /// frame not laid out first.
    pub fn wheel_frame(&mut self, at: At, lines: f64, now_ms: f64) -> FrameCost {
        self.move_to(at, false, now_ms);
        let event = BlitzWheelEvent {
            delta: BlitzWheelDelta::Lines(0.0, -lines),
            coords: self.pointer_event(at, MouseEventButtons::None).coords,
            buttons: MouseEventButtons::None,
            mods: self.held,
            element: Default::default(),
        };
        let started = std::time::Instant::now();
        self.document.handle_ui_event(UiEvent::Wheel(event));
        let handled = started.elapsed();
        let mut cost = self.frame_cost(now_ms);
        cost.work += handled;
        cost
    }

    /// Send the desktop input method's preedit or commit through the same
    /// focused widget as a key press.
    pub fn ime(&mut self, event: blitz_traits::events::BlitzImeEvent, now_ms: f64) {
        self.send(UiEvent::Ime(event), now_ms);
    }

    /// A key pressed and let go, by its name (`"s"`, `"Enter"`, `"ArrowLeft"`),
    /// to whatever has the focus.
    pub fn key(&mut self, name: &str, now_ms: f64) {
        self.key_as(name, &[KeyState::Pressed, KeyState::Released], now_ms);
    }

    /// A key pressed and held, by its name (`"Control"`), with the keys
    /// held now ([`Headless::hold`]) as the event's.
    pub fn key_down(&mut self, name: &str, now_ms: f64) {
        self.key_as(name, &[KeyState::Pressed], now_ms);
    }

    /// A key held, repeating as a system repeats it.
    pub fn key_repeat(&mut self, name: &str, now_ms: f64) {
        self.repeating = true;
        self.key_as(name, &[KeyState::Pressed], now_ms);
        self.repeating = false;
    }

    /// A key let go.
    pub fn key_up(&mut self, name: &str, now_ms: f64) {
        self.key_as(name, &[KeyState::Released], now_ms);
    }

    fn key_as(&mut self, name: &str, states: &[KeyState], now_ms: f64) {
        let single = name.chars().count() == 1;
        let key = if single {
            Key::Character(name.into())
        } else {
            name.parse().unwrap_or_else(|_| Key::Character(name.into()))
        };
        for &state in states {
            let event = BlitzKeyEvent {
                key: key.clone(),
                code: Code::Unidentified,
                modifiers: self.held,
                location: Location::Standard,
                is_auto_repeating: self.repeating,
                is_composing: false,
                state,
                text: single.then(|| name.into()),
            };
            self.send(
                if state == KeyState::Pressed {
                    UiEvent::KeyDown(event)
                } else {
                    UiEvent::KeyUp(event)
                },
                now_ms,
            );
            // On macOS a text field edits by AppKit's standard key bindings,
            // which a real window sends beside the key (Blitz leaves
            // Backspace to them there): sent as AppKit would.
            if state == KeyState::Pressed
                && let Some(command) = apple_standard_binding(&key, self.held)
            {
                self.send(UiEvent::AppleStandardKeybinding(command.into()), now_ms);
            }
        }
    }

    // ── what's there ─────────────────────────────────────────────────────

    /// The cursor the window would show where the pointer is now, by name
    /// (`Crosshair`, `Default`): what the element under it asks for.
    #[must_use]
    pub fn cursor(&self) -> String {
        format!("{:?}", self.document.inner().get_cursor().unwrap_or_default())
    }

    /// Every element that carries a `data-` attribute or text of its own,
    /// with its box: what a script points at, and what a structural
    /// snapshot is written from.
    pub fn tree(&self) -> Tree {
        tree_of(&self.document.inner(), self.size)
    }

    /// The window's document itself, shared: what a host that drives the
    /// same document from inside its runtime (an agent's pointer, as the
    /// app's window takes it) is handed.
    #[must_use]
    pub fn document(&self) -> std::rc::Rc<std::cell::RefCell<BaseDocument>> {
        std::rc::Rc::clone(&self.document.inner)
    }

    /// The box of the first element matching `selector` (attribute
    /// selectors, `[data-a=b] [data-c]`) that can be seen: left, top, width,
    /// height in window pixels.
    pub fn find(&self, selector: &str) -> Option<(f32, f32, f32, f32)> {
        crate::tree::find_in(&self.tree(), selector, self.size).map(|element| element.rect)
    }

    /// Every character drawn as text that the window's font has no glyph
    /// for: [`missing_glyphs`] of its tree.
    #[must_use]
    pub fn missing_glyphs(&self) -> Vec<(String, char)> {
        missing_glyphs(&self.tree())
    }

    /// The middle of what [`Headless::find`] finds.
    pub fn middle(&self, selector: &str) -> Option<At> {
        self.find(selector).map(|(x, y, w, h)| (x + w / 2.0, y + h / 2.0))
    }

    /// The window drawn on the CPU, settled: painting tells a widget the
    /// size layout gave it (a page laid out to fit), and what that sets
    /// runs, and is drawn, before the picture is taken.
    /// One frame as the window's shell makes it, without rasterizing:
    /// what's due run first (`work`: handlers, tasks, renders, as the
    /// window runs them before a frame), then laying out (`resolve`) and
    /// building the scene (`scene`: the page's boxes and text, the custom
    /// widgets' scenes), each timed. The window's own split (`LAST_*_MICROS`)
    /// times the same two, the scene encoded for the GPU rather than
    /// recorded.
    pub fn frame_cost(&mut self, now_ms: f64) -> FrameCost {
        self.now_ms = now_ms;
        let started = std::time::Instant::now();
        for _ in 0..8 {
            if !self.document.poll(None) {
                break;
            }
        }
        let work = started.elapsed();
        let started = std::time::Instant::now();
        self.document.inner_mut().resolve(now_ms);
        let resolve = started.elapsed();
        // What the window's shell reads to paint the page rather than keep
        // it and redraw only the composited widgets (blitz-shell's
        // `layers_only`): a restyle or a scroll.
        let page_changed = {
            let mut inner = self.document.inner_mut();
            inner.take_scrolled() | inner.resolve_damaged()
        };
        let (w, h) = self.size;
        let mut scene = anyrender::Scene::new();
        let started = std::time::Instant::now();
        {
            let mut inner = self.document.inner_mut();
            blitz_paint::paint_scene(&mut scene, &mut inner, 1.0, w, h, 0, 0);
        }
        FrameCost {
            work,
            resolve,
            scene: started.elapsed(),
            commands: scene.commands.len() + scene.shared.iter().map(|part| part.commands.len()).sum::<usize>(),
            page_changed,
        }
    }

    /// What's due run and the page laid out, as a frame begins: the time
    /// each took (`work`, `resolve`), for a caller that paints the frame
    /// itself ([`Headless::paint_into`]: on a GPU, as the window does).
    pub fn prepare(&mut self, now_ms: f64) -> (std::time::Duration, std::time::Duration) {
        let (work, resolve, _) = self.prepare_page(now_ms);
        (work, resolve)
    }

    /// [`Headless::prepare`], and whether the page itself changed (an
    /// element changed, a restyle, a scroll): a window paints the page then;
    /// otherwise only the widgets drawn as layers that have something new.
    pub fn prepare_page(&mut self, now_ms: f64) -> (std::time::Duration, std::time::Duration, bool) {
        self.now_ms = now_ms;
        let started = std::time::Instant::now();
        for _ in 0..8 {
            if !self.document.poll(None) {
                break;
            }
        }
        let work = started.elapsed();
        let started = std::time::Instant::now();
        self.document.inner_mut().resolve(now_ms);
        let resolve = started.elapsed();
        let page = {
            let mut inner = self.document.inner_mut();
            inner.take_mutated() | inner.take_scrolled() | inner.resolve_damaged()
        };
        (work, resolve, page)
    }

    /// The page and its custom widgets painted into `painter`, as the
    /// window's shell paints a frame (its `encode`).
    pub fn paint_into(&mut self, painter: &mut impl anyrender::PaintScene) {
        let (w, h) = device_size(self.size, self.scale);
        let mut inner = self.document.inner_mut();
        self.svg_text.in_our_font(&mut inner);
        blitz_paint::paint_scene(painter, &mut inner, f64::from(self.scale), w, h, 0, 0);
    }

    /// How far apart the ground and the words of what `selector` finds are in
    /// brightness, as they're painted: about WCAG's ratio, 1 to 21.
    ///
    /// # Panics
    /// When nothing's there.
    pub fn contrast(&mut self, selector: &str) -> f64 {
        let (left, top, width, height) = self.find(selector).unwrap_or_else(|| panic!("nothing at {selector}"));
        let picture = self.pixels();
        let scale = self.scale;
        let light = |x: usize, y: usize| {
            let at = (y * picture.width as usize + x) * 4;
            let part = |n: usize| (f64::from(picture.rgba[at + n]) / 255.0).powf(2.2);
            0.2126 * part(0) + 0.7152 * part(1) + 0.0722 * part(2)
        };
        // Inside its edge: a border isn't its words.
        let inside = |from: f32, long: f32| ((from + 4.0) * scale) as usize..((from + long - 4.0) * scale) as usize;
        let all = inside(top, height).flat_map(|y| inside(left, width).map(move |x| (x, y)));
        let (dark, bright) = all
            .map(|(x, y)| light(x, y))
            .fold((1.0_f64, 0.0_f64), |(dark, bright), one| (one.min(dark), one.max(bright)));
        (bright + 0.05) / (dark + 0.05)
    }

    pub fn pixels(&mut self) -> Picture {
        let mut picture = self.paint();
        for _ in 0..4 {
            // A widget with more to draw (what a moving view's frame left
            // for the next) is painted again, as a window would on its next
            // frame.
            let widgets = self.document.inner().widgets_need_redraw();
            if !self.document.poll(None) && !widgets {
                break;
            }
            self.settle(self.now_ms);
            picture = self.paint();
        }
        picture
    }

    fn paint(&mut self) -> Picture {
        use anyrender::ImageRenderer as _;
        let (w, h) = device_size(self.size, self.scale);
        let scale = f64::from(self.scale);
        let mut renderer = anyrender_vello_cpu::VelloCpuImageRenderer::new(w, h);
        let mut buffer = Vec::new();
        let document = &mut self.document;
        self.svg_text.in_our_font(&mut document.inner_mut());
        renderer.render_to_vec(
            |painter| {
                let mut inner = document.inner_mut();
                blitz_paint::paint_scene(painter, &mut inner, scale, w, h, 0, 0);
            },
            &mut buffer,
        );
        Picture {
            width: w,
            height: h,
            rgba: buffer,
        }
    }
}

/// A window `size` layout pixels at `scale`, in device pixels.
fn device_size(size: (u32, u32), scale: f32) -> (u32, u32) {
    let device = |n: u32| (n as f32 * scale).round() as u32;
    (device(size.0), device(size.1))
}

/// Every element of `doc` that carries a `data-` attribute or text of its
/// own, with its box, in a window `size` pixels: [`Headless::tree`], and
/// the same for any document (the app's own window, driven live).
pub fn tree_of(doc: &BaseDocument, size: (u32, u32)) -> Tree {
    let mut elements = Vec::new();
    let window = (0.0, 0.0, size.0 as f32, size.1 as f32);
    walk(doc, doc.root_node(), 0, window, None, &mut |node, depth, clip| {
        let Some(element) = node.element_data() else { return };
        if matches!(&*element.name.local, "style" | "script" | "head" | "title") {
            return;
        }
        let attrs: Vec<(String, String)> = element
            .attrs()
            .iter()
            .filter(|attr| attr.name.local.starts_with("data-") && &*attr.name.local != "data-dioxus-id")
            .map(|attr| (attr.name.local.to_string(), attr.value.to_string()))
            .collect();
        let text: String = node
            .children
            .iter()
            .filter_map(|child| doc.get_node(*child))
            .filter_map(|child| child.text_data().map(|text| text.content.trim().to_owned()))
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if attrs.is_empty() && text.is_empty() {
            return;
        }
        let at = node.absolute_position(0.0, 0.0);
        let size = node.final_layout().size;
        let laid_out = (at.x, at.y, size.width, size.height);
        // Where it's drawn (and hit): moved by its own and its ancestors'
        // transforms, a centring `translateX(-50%)` among them. The clip is
        // moved with it, so a box cut by a clip outside a transform is cut
        // where it was laid out.
        let drawn = |rect: Rect| transformed(doc, node, rect);
        elements.push(Element {
            tag: element.name.local.to_string(),
            attrs,
            text,
            depth,
            rect: drawn(laid_out),
            shown: drawn(intersect(laid_out, clip)),
        });
    });
    Tree { elements }
}

/// `rect` (window points, as laid out) where `node` is drawn: each corner
/// moved by the transform of `node` and of every element it's inside, about
/// that element's own corner, as Blitz paints and hit-tests them; the box
/// around the corners. Unmoved with no transform.
fn transformed(doc: &BaseDocument, node: &Node, rect: Rect) -> Rect {
    let scale = f64::from(doc.viewport().scale());
    let (x, y, w, h) = (f64::from(rect.0), f64::from(rect.1), f64::from(rect.2), f64::from(rect.3));
    let mut corners = [(x, y), (x + w, y), (x, y + h), (x + w, y + h)];
    let mut moved = false;
    let mut at = Some(node);
    while let Some(here) = at {
        if let Some(transform) = here.transform().as_deref() {
            // Kurbo's coefficients, device pixels about the element's corner.
            let [a, b, c, d, e, f] = transform.as_coeffs();
            let origin = here.absolute_position(0.0, 0.0);
            let (ox, oy) = (f64::from(origin.x), f64::from(origin.y));
            for corner in &mut corners {
                let (px, py) = ((corner.0 - ox) * scale, (corner.1 - oy) * scale);
                *corner = ((a * px + c * py + e) / scale + ox, (b * px + d * py + f) / scale + oy);
            }
            moved = true;
        }
        at = here.parent.and_then(|parent| doc.get_node(parent));
    }
    if !moved {
        return rect;
    }
    let (left, right) = corners
        .iter()
        .fold((f64::MAX, f64::MIN), |(lo, hi), corner| (lo.min(corner.0), hi.max(corner.0)));
    let (top, bottom) = corners
        .iter()
        .fold((f64::MAX, f64::MIN), |(lo, hi), corner| (lo.min(corner.1), hi.max(corner.1)));
    (left as f32, top as f32, (right - left) as f32, (bottom - top) as f32)
}

/// Every character drawn as text in `tree` that the window's font has no
/// glyph for (drawn as a box), with the text it's in: what a page or view
/// asked of a symbol or icon font the window doesn't have.
#[must_use]
pub fn missing_glyphs(tree: &Tree) -> Vec<(String, char)> {
    use skrifa::MetadataProvider as _;
    let font = skrifa::FontRef::new(FONT).expect("the window's font reads");
    let charmap = font.charmap();
    tree.elements
        .iter()
        .flat_map(|element| {
            element
                .text
                .chars()
                .filter(|c| !c.is_whitespace() && !c.is_control())
                .map(move |c| (element.text.clone(), c))
        })
        .filter(|(_, c)| charmap.map(*c).is_none())
        .collect()
}

type Rect = (f32, f32, f32, f32);

/// Every node under `node`, depth first, with its depth among elements and
/// the box it's clipped to: the window, narrowed by every ancestor that
/// doesn't show what overflows it, and, inside one that scrolls, by the
/// headers stuck to its top (`position: sticky; top: …`, the ruler and the
/// song's bands): what scrolls under them can't be seen or pressed there.
/// `headers` is the clip a header itself is drawn in, inside a scroller.
fn walk(doc: &BaseDocument, node: &Node, depth: usize, clip: Rect, headers: Option<Rect>, visit: &mut dyn FnMut(&Node, usize, Rect)) {
    let clip = match headers {
        Some(uncovered) if stuck_to_top(node) => uncovered,
        _ => clip,
    };
    visit(node, depth, clip);
    let below = depth + usize::from(node.is_element());
    let (inner, headers) = if clips(node) {
        // Its own box: a scrolled node's position counts its own scroll,
        // which moves what's inside it, not the box that clips them.
        let at = node.absolute_position(0.0, 0.0);
        let scrolled = node.scroll_offset();
        let size = node.final_layout().size;
        let own = intersect((at.x + scrolled.x as f32, at.y + scrolled.y as f32, size.width, size.height), clip);
        let under = match headers_bottom(doc, node) {
            Some(bottom) if bottom > own.1 => intersect(own, (own.0, bottom, own.2, (own.1 + own.3 - bottom).max(0.0))),
            _ => own,
        };
        (under, Some(own))
    } else {
        (clip, headers)
    };
    for child in &node.children {
        if let Some(child) = doc.get_node(*child) {
            walk(doc, child, below, inner, headers, visit);
        }
    }
}

/// Whether `node` sticks to the top of what scrolls it.
fn stuck_to_top(node: &Node) -> bool {
    let Some(styles) = node.primary_styles() else { return false };
    format!("{:?}", styles.get_box().position) == "Sticky" && !format!("{:?}", styles.get_position().top).contains("Auto")
}

/// Where the headers stuck to the top of scroller `node` end, down the
/// window: the lowest bottom among them (none when it has none). Not
/// looked for inside another scroller or a header; a panel stuck beside
/// the rows (an inspector) covers none of them.
fn headers_bottom(doc: &BaseDocument, node: &Node) -> Option<f32> {
    let mut bottom: Option<f32> = None;
    let across = node.final_layout().size.width / 2.0;
    let look = |found: &Node, bottom: &mut Option<f32>| {
        if found.final_layout().size.width < across {
            return;
        }
        let at = found.absolute_position(0.0, 0.0);
        let end = at.y + found.final_layout().size.height;
        *bottom = Some(bottom.map_or(end, |b: f32| b.max(end)));
    };
    let mut stack: Vec<&Node> = node.children.iter().filter_map(|child| doc.get_node(*child)).collect();
    while let Some(next) = stack.pop() {
        if stuck_to_top(next) {
            look(next, &mut bottom);
        } else if !clips(next) {
            stack.extend(next.children.iter().filter_map(|child| doc.get_node(*child)));
        }
    }
    bottom
}

/// Whether `node` cuts off what overflows it (any overflow but `visible`).
fn clips(node: &Node) -> bool {
    let Some(styles) = node.primary_styles() else { return false };
    let shown = |overflow: String| overflow == "Visible";
    let box_style = styles.get_box();
    !(shown(format!("{:?}", box_style.overflow_x)) && shown(format!("{:?}", box_style.overflow_y)))
}

/// The part of `a` inside `b`: zero-sized when they don't meet.
fn intersect(a: Rect, b: Rect) -> Rect {
    let (x0, y0) = (a.0.max(b.0), a.1.max(b.1));
    let (x1, y1) = ((a.0 + a.2).min(b.0 + b.2), (a.1 + a.3).min(b.1 + b.3));
    (x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
}

#[cfg(test)]
mod tests {
    use dioxus::prelude::*;

    use super::*;

    #[test]
    fn a_data_url_reads_as_its_bytes() {
        assert_eq!(data_url_bytes("data:image/png;base64,iVBORw==").as_deref(), Some(&b"\x89PNG"[..]));
        assert_eq!(data_url_bytes("data:text/plain;base64,aGk=").as_deref(), Some(&b"hi"[..]));
        assert_eq!(data_url_bytes("data:text/plain,hello").as_deref(), Some(&b"hello"[..]));
        assert_eq!(data_url_bytes("data:;base64,a*b"), None, "not base64");
        assert_eq!(data_url_bytes("https://example.com/x.png"), None);
    }

    /// A scroller with a header stuck to its top, and a row pulled up 20
    /// pixels under it (what scrolling does to the first row).
    #[allow(non_snake_case)]
    fn Page() -> dioxus::prelude::Element {
        rsx! {
            div { style: "height:200px; overflow:scroll;",
                div { "data-header": "", style: "position:sticky; top:0; height:40px; background:#000;" }
                div { "data-row": "", style: "margin-top:-20px; height:30px;" }
            }
        }
    }

    /// Two buttons counting their presses, the second switched off, in a row
    /// that counts what is passed on to it.
    #[allow(non_snake_case)]
    fn Buttons() -> dioxus::prelude::Element {
        let mut on = use_signal(|| 0);
        let mut off = use_signal(|| 0);
        let mut row = use_signal(|| 0);
        rsx! {
            div { "data-row": "{row}", onclick: move |_| row += 1,
                button { "data-on": "{on}", style: "width:120px; height:40px;", onclick: move |_| on += 1,
                    span { "Monitor" }
                }
                button { "data-off": "{off}", disabled: true, style: "width:120px; height:40px;", onclick: move |_| off += 1, "Render" }
            }
        }
    }

    /// A button counting its clicks and double clicks.
    #[allow(non_snake_case)]
    fn Clicks() -> dioxus::prelude::Element {
        let mut clicks = use_signal(|| 0);
        let mut doubles = use_signal(|| 0);
        rsx! {
            div {
                style: "width:100px; height:100px;",
                onclick: move |_| clicks += 1,
                ondoubleclick: move |_| doubles += 1,
                "data-clicks": "{clicks}",
                "data-doubles": "{doubles}",
            }
        }
    }

    /// A bar as wide as its `onresize` says half the window is, over a list
    /// as tall as five windows, or one and a half when the bar is short.
    #[allow(non_snake_case)]
    fn Measured() -> dioxus::prelude::Element {
        let mut width = use_signal(|| 0.0);
        let mut told = use_signal(|| 0);
        let mut at = use_signal(|| 0.0);
        let tall = if width() < 200.0 { 150 } else { 500 };
        rsx! {
            div {
                "data-told": "{told}",
                "data-at": "{at}",
                style: "width:100%; height:100px; overflow:scroll;",
                onresize: move |event: ResizeEvent| {
                    told += 1;
                    width.set(event.get_content_box_size().unwrap().width / 2.0);
                },
                onscroll: move |event: ScrollEvent| at.set(event.scroll_top()),
                div { style: "height:{tall}%;" }
            }
            div { "data-bar": "", style: "width:{width}px; height:20px;" }
        }
    }

    /// Text with a character the window's font lacks (an icon font's
    /// glyph, drawn as a box) is named, with the text it's in.
    #[allow(non_snake_case)]
    fn Glyphs() -> dioxus::prelude::Element {
        rsx! {
            div { "Kick ▾" }
            div { "🎸 Guitars" }
        }
    }

    /// A page drawn as SVG, its label in `family`, in the page's colour.
    fn labelled(family: &'static str) -> Picture {
        let page = move |family: &'static str| {
            rsx! {
                div {
                    style: "width:200px; height:40px; background:#000; color:#fff;",
                    dangerous_inner_html: "<svg xmlns='http://www.w3.org/2000/svg' width='200' height='40'><text x='10' y='28' font-size='20' font-family='{family}' fill='currentColor'>Zoom out</text></svg>",
                }
            }
        };
        Headless::new(VirtualDom::new_with_props(page, family), (200, 40), 0.0).pixels()
    }

    #[test]
    fn text_in_an_svg_is_drawn_in_the_windows_own_font() {
        let own = labelled("FreeSans");
        assert!(own.rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[0] > 200), "the label is drawn");
        // The families the themes' pages name, installed here or not.
        for family in ["Inter, Fira Sans, DejaVu Sans, sans-serif", "Arial", "monospace"] {
            assert!(labelled(family) == own, "{family} is drawn as the window's font");
        }
    }

    #[test]
    fn a_character_the_font_has_no_glyph_for_is_found() {
        let screen = Headless::new(VirtualDom::new(Glyphs), (300, 100), 0.0);
        let missing: Vec<char> = screen.missing_glyphs().into_iter().map(|(_, c)| c).collect();
        assert_eq!(missing, ['🎸'], "FreeSans draws the triangle, not the guitar");
    }

    #[test]
    fn a_double_click_is_two_presses_at_one_moment_and_separate_clicks_never_are_one() {
        let mut screen = Headless::new(VirtualDom::new(Clicks), (300, 300), 0.0);
        let counts = |screen: &Headless| {
            let tree = screen.tree();
            let button = tree
                .elements
                .iter()
                .find(|e| e.attr("data-clicks").is_some())
                .expect("the button")
                .clone();
            (
                button.attr("data-clicks").unwrap().to_owned(),
                button.attr("data-doubles").unwrap().to_owned(),
            )
        };
        let click = |screen: &mut Headless, now_ms: f64| {
            screen.down((50.0, 50.0), now_ms);
            screen.up((50.0, 50.0), now_ms);
        };
        // Two clicks on one spot, a frame apart on the runner's clock (and
        // well within 500 ms of the wall's): two clicks, not a double.
        click(&mut screen, 100.0);
        click(&mut screen, 200.0);
        assert_eq!(counts(&screen), ("2".to_owned(), "0".to_owned()));
        // Two presses at one moment: a double click.
        click(&mut screen, 1000.0);
        click(&mut screen, 1000.0);
        assert_eq!(counts(&screen).1, "1");
    }

    /// The first press on a page that takes longer to draw than a double
    /// click may last: it's pressed again until two count as one.
    #[test]
    fn a_double_click_on_a_slow_page_is_one_double_click() {
        #[allow(non_snake_case)]
        fn Slow() -> dioxus::prelude::Element {
            let mut clicks = use_signal(|| 0);
            let mut doubles = use_signal(|| 0);
            if clicks() == 1 {
                std::thread::sleep(super::DOUBLE_CLICK + std::time::Duration::from_millis(50));
            }
            rsx! {
                div {
                    style: "width:100px; height:100px;",
                    onclick: move |_| clicks += 1,
                    ondoubleclick: move |_| doubles += 1,
                    "data-clicks": "{clicks}",
                    "data-doubles": "{doubles}",
                }
            }
        }
        let mut screen = Headless::new(VirtualDom::new(Slow), (300, 300), 0.0);
        screen.double_click((50.0, 50.0), 100.0);
        assert!(screen.find("[data-doubles=1]").is_some(), "one double click");
        assert!(screen.find("[data-clicks=3]").is_some(), "the slow press, then two quick ones");
    }

    /// Blitz took a press that moved more than 2 px over a button's words for
    /// a selection, and pressed a button that is switched off.
    #[test]
    fn a_button_is_pressed_when_the_hand_slips_and_not_when_it_is_switched_off() {
        let mut screen = Headless::new(VirtualDom::new(Buttons), (400, 100), 0.0);
        let mut press = |button: &str, now_ms: f64| {
            let (x, y) = screen.middle(button).expect("drawn");
            screen.down((x, y), now_ms);
            screen.move_to((x + 6.0, y + 3.0), true, now_ms + 10.0);
            screen.up((x + 6.0, y + 3.0), now_ms + 20.0);
            screen.settle(now_ms + 30.0);
            let tree = screen.tree();
            ["data-on", "data-off", "data-row"].map(|name| {
                let count = tree.elements.iter().find_map(|e| e.attr(name));
                count.expect(name).parse::<u32>().expect("a count")
            })
        };
        assert_eq!(press("[data-on]", 100.0), [1, 0, 1]);
        assert_eq!(press("[data-off]", 1_000.0), [1, 0, 1], "nor what is round it");
        assert_eq!(press("[data-on]", 2_000.0), [2, 0, 2]);
    }

    /// A list of buttons longer than its room.
    #[allow(non_snake_case)]
    fn Rows() -> dioxus::prelude::Element {
        let mut pressed = use_signal(|| 0);
        rsx! {
            div { "data-pressed": "{pressed}", style: "width:200px; height:100px; overflow-y:scroll;",
                for row in 0..12 {
                    button { "data-row": "{row}", style: "display:block; width:180px; height:40px;", onclick: move |_| pressed += 1, "Row" }
                }
            }
        }
    }

    #[test]
    fn a_tap_that_slips_a_little_is_a_tap_and_a_drag_over_a_button_scrolls_its_list() {
        let mut screen = Headless::new(VirtualDom::new(Rows), (300, 200), 0.0);
        screen.by_finger(true);
        let pressed = |screen: &Headless| {
            let tree = screen.tree();
            let count = tree.elements.iter().find_map(|e| e.attr("data-pressed"));
            count.expect("the list").to_owned()
        };
        let swipe = |screen: &mut Headless, by: f32, now_ms: f64| {
            let (x, y) = screen.middle("[data-row=1]").expect("drawn");
            screen.down((x, y), now_ms);
            screen.move_to((x, y - by / 2.0), true, now_ms + 10.0);
            screen.move_to((x, y - by), true, now_ms + 20.0);
            // Where the finger has it: let go, the list runs on by the
            // wall's clock.
            let held = screen.find("[data-row=1]").expect("still visible").1;
            screen.up((x, y - by), now_ms + 30.0);
            screen.settle(now_ms + 40.0);
            held
        };
        let top = screen.find("[data-row=1]").expect("drawn").1;
        swipe(&mut screen, 6.0, 100.0);
        assert_eq!(pressed(&screen), "1", "6 points of slip");
        assert_eq!(screen.find("[data-row=1]").expect("drawn").1, top);
        let held = swipe(&mut screen, 40.0, 1_000.0);
        assert_eq!(pressed(&screen), "1", "a drag is no tap");
        // The first move crosses the tap threshold and starts the pan.
        // The second moves the list by the remaining 20 points.
        assert_eq!(held, top - 20.0);
    }

    #[test]
    fn an_element_hears_its_size_and_a_list_made_shorter_is_scrolled_back_to_its_end() {
        let mut screen = Headless::new(VirtualDom::new(Measured), (600, 300), 0.0);
        let find = |screen: &Headless, name: &str| {
            let tree = screen.tree();
            tree.elements.iter().find(|e| e.attr(name).is_some()).expect(name).clone()
        };
        let view = find(&screen, "data-told");
        assert_eq!(view.attr("data-told"), Some("1"), "told once, with the size it got");
        assert_eq!(find(&screen, "data-bar").rect.2 * 2.0, view.rect.2, "and drawn by it at once");

        screen.wheel((50.0, 50.0), 100.0, 0.0);
        screen.settle(16.0);
        let to = |screen: &Headless| find(screen, "data-at").attr("data-at").unwrap().parse::<f64>().unwrap();
        assert_eq!(to(&screen), 400.0, "at its end");

        screen.resize((300, 300), 32.0);
        let view = find(&screen, "data-told");
        assert_eq!(find(&screen, "data-bar").rect.2 * 2.0, view.rect.2);
        assert_eq!(to(&screen), 50.0, "its end is nearer, and it is told");
    }

    #[test]
    fn what_scrolls_under_a_header_stuck_to_the_top_is_covered() {
        let screen = Headless::new(VirtualDom::new(Page), (300, 300), 0.0);
        let tree = screen.tree();
        let find = |name: &str| tree.elements.iter().find(|e| e.attr(name).is_some()).expect(name).clone();
        let (header, row) = (find("data-header"), find("data-row"));
        assert_eq!(header.shown, header.rect, "the header itself is seen");
        let below = header.rect.1 + header.rect.3;
        assert_eq!(below - row.rect.1, 20.0, "the row starts under the header");
        assert_eq!(
            (row.shown.1, row.shown.3),
            (below, 10.0),
            "only the row's part below the header is seen"
        );
    }
}

/// What one frame cost the window to make ([`Headless::frame_cost`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameCost {
    /// Handling what came in and rendering what it changed (the event's
    /// handlers, tasks, components): the window does it before each frame.
    pub work: std::time::Duration,
    pub resolve: std::time::Duration,
    pub scene: std::time::Duration,
    /// How many drawing commands the scene came to.
    pub commands: usize,
    /// Whether the frame changed the page (an element restyled, or a
    /// scroll): a real window then paints the whole page; otherwise it
    /// keeps the page and repaints only the widgets drawn as layers.
    pub page_changed: bool,
}

impl FrameCost {
    /// The frame's whole time on the CPU: handling and rendering, laying
    /// out and building the scene.
    #[must_use]
    pub fn cpu(&self) -> std::time::Duration {
        self.work + self.resolve + self.scene
    }
}

/// The AppKit standard key binding a key sends on macOS, where Blitz's
/// text field acts on it rather than on the key: Backspace's
/// (`deleteBackward:`, with Option a word, with Command to the line's
/// start). None elsewhere, and for every other key.
fn apple_standard_binding(key: &Key, held: Modifiers) -> Option<&'static str> {
    if !cfg!(target_os = "macos") || key.to_string() != "Backspace" {
        return None;
    }
    Some(if held.contains(Modifiers::META) {
        "deleteToBeginningOfLine:"
    } else if held.contains(Modifiers::ALT) {
        "deleteWordBackward:"
    } else {
        "deleteBackward:"
    })
}
