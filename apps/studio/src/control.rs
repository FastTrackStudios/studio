//! The running app reached from outside (`agent-socket`): what an agent's
//! tools (`studio mcp`, `studio do`) act through, on the session and the
//! windows the owner is looking at.
//!
//! A request from the control socket waits in an [`Inbox`] until the window
//! it's for takes it in, on its next frame ([`Slot::serve`], called from
//! `Screen::tick`). The window runs it as a press would: as the window's own
//! person, so it shows at once, is sent to everyone, and is undone by that
//! person's undo. What no window serves (a render, a listen, the set's
//! songs) goes to the engine, on the socket's thread, never the audio
//! thread. A look ([`look`]) draws what a window shows off screen, with the
//! same state, and gives its anchors and, asked for, a PNG.

use std::{
    cell::RefCell,
    collections::VecDeque,
    rc::Rc,
    sync::{Arc, Mutex, PoisonError, mpsc},
    time::Duration,
};

use actions::{ActionError, Refusal, Request};
use agent_socket::Look;
use base64::Engine as _;
use serde_json::{Value, json};
use dioxus::prelude::ReadableExt as _;
use studio_engine::Engine;

use crate::screen::{Platform, Screen};

/// What a request asks a window for.
enum Ask {
    Run(Request),
    Describe,
    Look(Look),
}

enum Answer {
    Ran(Result<Option<Value>, Refusal>),
    Described(Value),
    Seen(Result<Value, String>),
}

struct Job {
    window: usize,
    ask: Ask,
    reply: mpsc::Sender<Answer>,
}

/// The requests waiting for the windows to take them in.
#[derive(Clone, Default)]
pub struct Inbox(Arc<Mutex<VecDeque<Job>>>);

impl Inbox {
    fn put(&self, window: usize, ask: Ask) -> mpsc::Receiver<Answer> {
        let (reply, answer) = mpsc::channel();
        self.0.lock().unwrap_or_else(PoisonError::into_inner).push_back(Job { window, ask, reply });
        answer
    }

    fn take(&self, window: usize) -> Vec<Job> {
        let mut waiting = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (mine, others): (VecDeque<Job>, VecDeque<Job>) = waiting.drain(..).partition(|job| job.window == window);
        *waiting = others;
        mine.into()
    }
}

/// One window's place in the inbox, on its [`Platform`].
#[derive(Clone)]
pub struct Slot {
    pub inbox: Inbox,
    pub window: usize,
}

impl Slot {
    /// Take in and answer this window's requests: from its frame loop.
    pub fn serve(&self, screen: &Screen, platform: &Platform) {
        for job in self.inbox.take(self.window) {
            let answer = match job.ask {
                Ask::Run(request) => Answer::Ran(screen.run_request(request.action)),
                Ask::Describe => Answer::Described(describe(self.window, screen)),
                Ask::Look(asked) => Answer::Seen(look(platform, screen, asked)),
            };
            // The asker may have stopped waiting: nothing to do then.
            let _ = job.reply.send(answer);
        }
    }
}

/// What a window is and shows, for `windows`.
fn describe(window: usize, screen: &Screen) -> Value {
    let studio = screen.studio().borrow();
    let timeline = studio.timeline();
    json!({
        "window": window,
        "name": studio.who().name,
        "author": studio.who().author,
        "screenset": screen.screenset(),
        "selected_tracks": timeline.presence.tracks,
        "selected_items": timeline.presence.items,
        "edit_cursor": timeline.presence.edit_cursor,
        "time_selection": timeline.presence.time_selection,
        "refused": screen.refused.peek().clone(),
    })
}

/// How long a window may take to answer before it's said not to.
const WINDOW_ANSWERS_WITHIN: Duration = Duration::from_secs(60);

/// The app as the control socket's host: its windows (`windows` of them,
/// each on the inbox) and its engine.
pub struct Host {
    pub inbox: Inbox,
    pub windows: usize,
    pub engine: Arc<Engine>,
}

impl Host {
    fn ask(&self, window: usize, ask: Ask) -> Option<Answer> {
        self.inbox.put(window, ask).recv_timeout(WINDOW_ANSWERS_WITHIN).ok()
    }
}

impl agent_socket::Host for Host {
    fn run(&self, window: Option<usize>, request: Request) -> Result<Option<Value>, Refusal> {
        if self.windows == 0 {
            return self.engine.run(request);
        }
        let window = window.unwrap_or(0).min(self.windows - 1);
        let ran = match self.ask(window, Ask::Run(request.clone())) {
            Some(Answer::Ran(ran)) => ran,
            _ => {
                return Err(Refusal::Action(ActionError::BadArguments {
                    name: request.action.name().to_string(),
                    why: format!("window {window} didn't take it in within {WINDOW_ANSWERS_WITHIN:?}"),
                }));
            }
        };
        match ran {
            // Not the window's: the engine's (renders, listens, the set).
            Err(Refusal::Action(ActionError::NotServed { .. })) => self.engine.run(request),
            ran => ran,
        }
    }

    fn windows(&self) -> Value {
        let described: Vec<Value> = (0..self.windows)
            .filter_map(|window| match self.ask(window, Ask::Describe) {
                Some(Answer::Described(value)) => Some(value),
                _ => None,
            })
            .collect();
        Value::Array(described)
    }

    fn look(&self, window: Option<usize>, look: Look) -> Result<Value, String> {
        if self.windows == 0 {
            return Err("no window is open: there's nothing to look at".into());
        }
        let window = window.unwrap_or(0).min(self.windows - 1);
        match self.ask(window, Ask::Look(look)) {
            Some(Answer::Seen(seen)) => seen,
            _ => Err(format!("window {window} didn't answer within {WINDOW_ANSWERS_WITHIN:?}")),
        }
    }
}

/// What a window shows: drawn off screen from the same state (its
/// person's Studio, its screenset), its elements and the anchors its
/// canvases publish, and a PNG when asked for. The window itself is left
/// as it is.
pub fn look(platform: &Platform, screen: &Screen, asked: Look) -> Result<Value, String> {
    use dioxus::prelude::*;
    let width = asked.width.clamp(320, 3840);
    let height = asked.height.clamp(240, 2160);
    let shown = Platform {
        // Drawn, not run: no engine work, no control, a slot of its own.
        hub: None,
        control: None,
        screen: Rc::new(RefCell::new(None)),
        screenset: screen.screenset().unwrap_or_else(|| platform.screenset.clone()),
        next_frame: platform.next_frame,
        ..platform.clone()
    };
    let slot = shown.screen.clone();
    let vdom = VirtualDom::new(crate::screen::App).with_root_context(shown).with_root_context(crate::screen::WindowSize(width, height));
    let mut drawn = headless_window::Headless::new(vdom, (width, height), 0.0);
    drawn.frame_cost(0.0);
    drawn.settle(0.0);
    let handles = slot.borrow().clone().ok_or("the window didn't build")?;
    let tree = [handles.geometry.borrow().clone(), handles.mixer_geometry.borrow().clone(), handles.midi_geometry.borrow().clone()]
        .into_iter()
        .flatten()
        .fold(drawn.tree(), |tree, geometry| headless_window::with_anchors(tree, &geometry, (width, height)));
    let elements: Vec<Value> = tree
        .elements
        .iter()
        .filter(|element| element.shown.2 > 0.0 && element.shown.3 > 0.0)
        .map(|element| {
            let attrs: serde_json::Map<String, Value> = element.attrs.iter().map(|(name, value)| (name.clone(), json!(value))).collect();
            let (x, y, w, h) = element.shown;
            json!({ "attrs": attrs, "text": element.text, "rect": [x.round(), y.round(), w.round(), h.round()] })
        })
        .collect();
    let mut seen = json!({
        "width": width,
        "height": height,
        "screenset": handles.screenset(),
        "elements": elements,
    });
    if asked.picture {
        let picture = drawn.pixels();
        seen["png_base64"] = json!(base64::engine::general_purpose::STANDARD.encode(png(&picture)));
    }
    Ok(seen)
}

fn png(picture: &headless_window::Picture) -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, picture.width, picture.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        // Writing to memory: only a wrong size could fail, and it's the picture's own.
        if let Ok(mut writer) = encoder.write_header() {
            let _ = writer.write_image_data(&picture.rgba);
        }
    }
    bytes
}
