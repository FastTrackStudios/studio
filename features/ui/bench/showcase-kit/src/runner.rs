//! Runs a script on a room of windows, on a clock it steps itself: frame
//! `k` is at `k / fps` seconds, never wall time. Each step is a person's
//! gesture on their own window, found by name through the window's
//! [`Vocabulary`]; a name that isn't on screen fails the step with what was
//! looked for, and the run goes on. A gesture that lasts (a drag) is spread
//! over the frames it lasts, so the clip shows it moving.
//!
//! The runner knows no view and no app: a window is a [`Window`], the
//! session they share is a [`Room`].

use crate::chrome::Caption;
use crate::film::{self, Arrange};
use crate::point::{Missing, Vocabulary};
use crate::script::{Does, Planned, Script, ScriptError, Target};
use headless_window::{At, Headless, Picture, Tree};

/// One person's window, as the runner drives it.
pub trait Window {
    fn screen(&mut self) -> &mut Headless;
    /// What's on screen, as a script's words find it: the window's
    /// elements, and whatever its painted views publish as anchors
    /// ([`crate::point::with_anchors`]).
    fn tree(&mut self) -> Tree {
        self.screen().tree()
    }
    /// The names the views in this window give what they draw.
    fn vocabulary(&self) -> &Vocabulary;
    /// The named action, through the window's one `execute`.
    fn action(&mut self, name: &str, args: &str, now_ms: f64) -> Result<(), String>;
    /// The screensets this window shows: each name and its number key.
    fn screensets(&self) -> Vec<(String, Option<u8>)>;
    fn screenset(&self) -> String;
    /// Show `caption` in the window's frame.
    fn caption(&mut self, caption: Caption);
    /// The look's accent, for the pointer drawn over the window.
    fn accent(&self) -> [u8; 3];
    /// The document, this person's presence and the window's view, each
    /// as text: a gesture that leaves all three as they were did nothing.
    fn state(&self) -> [String; 3];
    /// What the window last refused (its refusal line), taken.
    fn take_refusal(&mut self) -> Option<String>;
    /// This window's line to the others goes, or is there again.
    fn line(&mut self, _up: bool) -> Result<(), String> {
        Err("this window shares nothing".into())
    }
    /// A chord ("ctrl+shift+z", "s") pressed in the window: to what has the
    /// focus, and on to the window's own keymap where the window has one.
    fn key(&mut self, chord: &str, now_ms: f64) {
        key(self.screen(), chord, now_ms);
    }
}

/// The session the windows share: the network and every frame loop.
pub trait Room {
    fn windows(&mut self) -> Vec<&mut dyn Window>;
    /// `now_ms` has come: hand on what was sent, and run every window's frame.
    fn advance(&mut self, now_ms: f64);
}

/// What became of one step.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Done through the UI, changing what it says ("document", "presence", "view").
    Done(Vec<&'static str>),
    /// Done by naming the action behind the UI's back.
    ViaAction,
    /// The UI couldn't (why), and the script's fallback action did it.
    FellBack(Failure),
    /// The window refused it (why), as the script says it must.
    Refused(String),
    Failed(Failure),
}

impl Outcome {
    /// The UI didn't do it.
    pub fn is_gap(&self) -> bool {
        matches!(self, Outcome::FellBack(_) | Outcome::Failed(_))
    }
}

/// `outcome` of a step the window must refuse: refused is what was wanted,
/// and done isn't.
fn as_wanted(step: &Planned, outcome: Outcome) -> Outcome {
    match outcome {
        Outcome::Failed(Failure::Refused(why)) if step.refused => Outcome::Refused(why),
        Outcome::Done(_) if step.refused => Outcome::Failed(Failure::NoWay("it should have been refused, and wasn't".into())),
        outcome => outcome,
    }
}

/// A failed UI step's fallback, if the script gave one.
fn fall_back(window: &mut dyn Window, step: &Planned, outcome: Outcome, now_ms: f64) -> Outcome {
    match (outcome, &step.fallback) {
        (Outcome::Failed(why), Some((name, args))) => match window.action(name, args, now_ms) {
            Ok(()) => Outcome::FellBack(why),
            Err(refused) => Outcome::Failed(Failure::Refused(format!("{why}; and the fallback {name}: {refused}"))),
        },
        (outcome, _) => outcome,
    }
}

/// The caption after a step's outcome.
fn caption_outcome(caption: &mut Caption, step: &Planned, outcome: &Outcome) {
    match outcome {
        Outcome::Failed(why) => caption.failed = Some(format!("step {}: {why}", step.index)),
        Outcome::FellBack(why) => {
            caption.failed = Some(format!("step {}: {why}", step.index));
            caption.via_action = true;
            caption.via_count += 1;
        }
        Outcome::ViaAction => caption.via_count += 1,
        Outcome::Done(_) | Outcome::Refused(_) => {}
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    /// What it names isn't on screen, or no view names it.
    Missing(Missing),
    /// The window's execute refused it.
    Refused(String),
    /// No gesture in this window does it.
    NoWay(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::Missing(missing) => missing.fmt(f),
            Failure::Refused(why) => write!(f, "refused: {why}"),
            Failure::NoWay(why) => f.write_str(why),
        }
    }
}

/// One step and what became of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub step: Planned,
    pub outcome: Outcome,
}

/// How to film a run.
#[derive(Debug, Clone, PartialEq)]
pub struct Filming {
    pub fps: u32,
    /// Each window shrunk by this whole factor in the clip.
    pub shrink: u32,
    pub arrange: Arrange,
    /// Keep the clip's frames (off: only the reports and the stills).
    pub frames: bool,
    /// Full-size pictures to keep: (name, client, seconds, element phrase or the whole window).
    pub stills: Vec<Still>,
}

impl Default for Filming {
    fn default() -> Filming {
        Filming {
            fps: 10,
            shrink: 2,
            arrange: Arrange::SideBySide,
            frames: true,
            stills: Vec::new(),
        }
    }
}

/// A picture of one element (or the whole window) of one client at one moment.
#[derive(Debug, Clone, PartialEq)]
pub struct Still {
    pub name: String,
    pub client: usize,
    pub seconds: f64,
    pub element: Option<String>,
}

/// What a run made.
#[derive(Debug, Default)]
pub struct Run {
    pub reports: Vec<Report>,
    /// The clip, frame by frame.
    pub frames: Vec<Picture>,
    /// Which step group each frame belongs to (the last step started).
    pub groups: Vec<String>,
    pub stills: Vec<(String, Result<Picture, Missing>)>,
    pub fps: u32,
}

impl Run {
    pub fn failed(&self) -> Vec<&Report> {
        self.reports.iter().filter(|r| matches!(r.outcome, Outcome::Failed(_))).collect()
    }

    pub fn via_action(&self) -> usize {
        self.reports
            .iter()
            .filter(|r| matches!(r.outcome, Outcome::ViaAction | Outcome::FellBack(_)))
            .count()
    }
}

/// How many times at most the runner scrolls towards something cut off (it
/// gives up sooner when a scroll stops moving it).
const SCROLLS_TO_FIND: usize = 80;

/// Notches of the wheel a scroll towards it turns.
const NOTCHES_A_SCROLL: f64 = 1.0;

/// How many frames an instant step has to show what it did: this one and the next.
const JUDGED_AFTER_FRAMES: u8 = 2;

/// A gesture under way.
struct Active {
    /// Its report, decided when it ends.
    report: usize,
    client: usize,
    from: At,
    to: At,
    started: f64,
    lasts: f64,
    pressed: bool,
    hold: String,
    then_hold: Option<String>,
    switched: bool,
    before: [String; 3],
    must_change: bool,
}

/// Whether `window` did what a gesture asked: refused, or changed nothing, fails.
fn judged(window: &mut dyn Window, before: &[String; 3], must_change: bool) -> Outcome {
    if let Some(why) = window.take_refusal() {
        return Outcome::Failed(Failure::Refused(why));
    }
    let after = window.state();
    let changed: Vec<&'static str> = ["document", "presence", "view"]
        .into_iter()
        .zip(before.iter().zip(&after))
        .filter(|(_, (a, b))| a != b)
        .map(|(name, _)| name)
        .collect();
    if must_change && changed.is_empty() {
        return Outcome::Failed(Failure::NoWay(
            "the gesture changed nothing (no document, presence or view change)".into(),
        ));
    }
    Outcome::Done(changed)
}

/// "ctrl+shift" as a key badge: "Ctrl+Shift". Empty: none.
pub fn badge(chord: &str) -> Option<String> {
    let words: Vec<String> = chord
        .split('+')
        .filter(|w| !w.trim().is_empty())
        .map(|w| {
            let w = w.trim().to_ascii_lowercase();
            match w.as_str() {
                "ctrl" | "control" => "Ctrl".to_owned(),
                "alt" | "option" => "Alt".to_owned(),
                "meta" | "cmd" | "super" => "Cmd".to_owned(),
                other => {
                    let mut c = other.chars();
                    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
                }
            }
        })
        .collect();
    (!words.is_empty()).then(|| words.join("+"))
}

/// The modifiers a chord's leading words name ("ctrl+shift" or "ctrl+shift+z").
pub fn modifiers(chord: &str) -> blitz_traits::events::Modifiers {
    use blitz_traits::events::Modifiers;
    chord.split('+').fold(Modifiers::empty(), |held, m| {
        held | match m.trim().to_ascii_lowercase().as_str() {
            "ctrl" | "control" => Modifiers::CONTROL,
            "shift" => Modifiers::SHIFT,
            "alt" | "option" => Modifiers::ALT,
            "meta" | "cmd" | "super" => Modifiers::META,
            _ => Modifiers::empty(),
        }
    })
}

/// Run `script` on `room` (its windows in the script's client order).
pub fn run(script: &Script, room: &mut dyn Room, filming: &Filming) -> Result<Run, ScriptError> {
    let plan = script.plan()?;
    let fps = f64::from(filming.fps.max(1));
    let frames = (script.seconds * fps).ceil() as usize;
    let mut out = Run {
        fps: filming.fps,
        ..Run::default()
    };
    let mut next = 0;
    let mut active: Vec<Active> = Vec::new();
    // Instant steps under way, judged at the end of the frame after the one
    // they started in (a window may take a frame to act on one: a transport
    // command after another): (report, client, state before, frames to go).
    let mut to_judge: Vec<(usize, usize, [String; 3], u8)> = Vec::new();
    let mut captions: Vec<Caption> = Vec::new();
    let mut stills_due: Vec<&Still> = filming.stills.iter().collect();
    let mut group = String::from("start");
    let mut revealing: Option<Reveal> = None;
    {
        let mut windows = room.windows();
        for (n, window) in windows.iter_mut().enumerate() {
            let client = script.clients.get(n);
            captions.push(Caption {
                who: client.map(|c| c.name.clone()).unwrap_or_default(),
                theme: client.map(|c| c.theme.clone()).unwrap_or_default(),
                screenset: window.screenset(),
                ..Caption::default()
            });
        }
    }
    for k in 0..frames {
        let seconds = k as f64 / fps;
        let now_ms = seconds * 1_000.0;
        // Steps due start now (one whose target is scrolled out of sight
        // waits while it's scrolled to).
        while next < plan.len() && plan[next].at <= seconds + 1e-9 {
            if let Some(window) = room.windows().into_iter().nth(plan[next].client)
                && scrolled_towards(window, &plan[next], &mut revealing, now_ms)
            {
                break;
            }
            revealing = None;
            let step = plan[next].clone();
            next += 1;
            group = step.group.clone();
            let mut windows = room.windows();
            let Some(window) = windows.get_mut(step.client) else {
                out.reports.push(Report {
                    outcome: Outcome::Failed(Failure::NoWay(format!("no window {}", step.client + 1))),
                    step,
                });
                continue;
            };
            let caption = &mut captions[step.client];
            caption.doing = Some(step.says.clone());
            caption.via_action = step.via_action();
            // A failure is shown until this person's next step.
            caption.failed = None;
            caption.held = badge(&step.hold);
            let (outcome, before) = begin(&mut **window, &step, out.reports.len(), seconds, now_ms, &mut active);
            // An instant gesture is judged at the end of its frame, once the
            // window has taken in what it did (the transport's state, say).
            if matches!(outcome, Outcome::Done(_)) && !matches!(step.does, Does::Drag { .. } | Does::Wait | Does::Line { .. }) {
                to_judge.push((out.reports.len(), step.client, before, JUDGED_AFTER_FRAMES));
                out.reports.push(Report { step, outcome });
                continue;
            }
            let outcome = fall_back(&mut **window, &step, outcome, now_ms);
            caption_outcome(caption, &step, &outcome);
            out.reports.push(Report { step, outcome });
        }
        // Gestures under way move on; one ending is judged.
        {
            let mut windows = room.windows();
            let mut ended = Vec::new();
            active.retain_mut(|gesture| {
                let screen = windows[gesture.client].screen();
                screen.hold(modifiers(&gesture.hold));
                // Within a millionth of its end is its end (0.3 s from 8.4 is 8.7,
                // whatever the floating point says).
                let p = if gesture.lasts <= 0.0 {
                    1.0
                } else {
                    ((seconds - gesture.started) / gesture.lasts + 1e-6).clamp(0.0, 1.0)
                };
                let at = (
                    gesture.from.0 + (gesture.to.0 - gesture.from.0) * p as f32,
                    gesture.from.1 + (gesture.to.1 - gesture.from.1) * p as f32,
                );
                if !gesture.pressed {
                    screen.move_to(gesture.from, false, now_ms);
                    screen.down(gesture.from, now_ms);
                    gesture.pressed = true;
                    return true;
                }
                if p >= 0.5
                    && !gesture.switched
                    && let Some(then) = &gesture.then_hold
                {
                    gesture.hold = then.clone();
                    gesture.switched = true;
                    captions[gesture.client].held = badge(then);
                    screen.hold(modifiers(then));
                }
                screen.move_to(at, true, now_ms);
                if p >= 1.0 {
                    screen.up(at, now_ms);
                    screen.hold(blitz_traits::events::Modifiers::empty());
                    ended.push((gesture.report, gesture.client, gesture.before.clone(), gesture.must_change));
                    return false;
                }
                true
            });
            for (report, client, before, must_change) in ended {
                let step = out.reports[report].step.clone();
                let outcome = as_wanted(&step, judged(&mut *windows[client], &before, must_change));
                let outcome = fall_back(&mut *windows[client], &step, outcome, now_ms);
                caption_outcome(&mut captions[client], &step, &outcome);
                captions[client].held = None;
                out.reports[report].outcome = outcome;
            }
        }
        room.advance(now_ms);
        {
            let mut windows = room.windows();
            for entry in &mut to_judge {
                entry.3 = entry.3.saturating_sub(1);
            }
            let due: Vec<_> = to_judge.iter().filter(|entry| entry.3 == 0).cloned().collect();
            to_judge.retain(|entry| entry.3 > 0);
            for (report, client, before, _) in due {
                let step = out.reports[report].step.clone();
                let outcome = as_wanted(&step, judged(&mut *windows[client], &before, step.must_change));
                let outcome = fall_back(&mut *windows[client], &step, outcome, now_ms);
                caption_outcome(&mut captions[client], &step, &outcome);
                out.reports[report].outcome = outcome;
            }
        }
        // Draw.
        let want_frame = filming.frames;
        let mut pictures = Vec::new();
        let mut windows = room.windows();
        for (n, window) in windows.iter_mut().enumerate() {
            captions[n].screenset = window.screenset();
            if !active.iter().any(|g| g.client == n) {
                captions[n].held = None;
            }
            if !active.iter().any(|g| g.client == n)
                && captions[n].doing.is_some()
                && !plan[..next].iter().any(|s| s.client == n && s.at + s.lasts + 0.6 > seconds)
            {
                captions[n].doing = None;
                captions[n].via_action = false;
            }
            window.caption(captions[n].clone());
            let due: Vec<&Still> = stills_due
                .iter()
                .copied()
                .filter(|s| s.client == n && s.seconds <= seconds + 1e-9)
                .collect();
            if !want_frame && due.is_empty() {
                continue;
            }
            let accent = window.accent();
            let size = window.screen().size();
            let pressed = active.iter().any(|g| g.client == n && g.pressed);
            let pointer = window.screen().pointer;
            let mut picture = window.screen().pixels();
            for still in due {
                let cropped = match &still.element {
                    None => Ok(picture.clone()),
                    Some(phrase) => {
                        let tree = window.tree();
                        window
                            .vocabulary()
                            .element(phrase, &tree, size)
                            .map(|e| film::crop(&picture, e.rect))
                    }
                };
                out.stills.push((still.name.clone(), cropped));
            }
            if let Some(at) = pointer {
                film::draw_pointer(&mut picture, at, accent, pressed);
            }
            if want_frame {
                pictures.push(film::shrink(&picture, filming.shrink));
            }
        }
        stills_due.retain(|s| s.seconds > seconds + 1e-9);
        if want_frame {
            out.frames.push(film::compose(&pictures, filming.arrange));
            out.groups.push(group.clone());
        }
    }
    // Steps after the end never ran.
    for step in &plan[next..] {
        out.reports.push(Report {
            step: step.clone(),
            outcome: Outcome::Failed(Failure::NoWay(format!("starts at {} s, after the clip ends", step.at))),
        });
    }
    unedit(&plan);
    Ok(out)
}

/// A step's target being scrolled into sight, frame by frame.
struct Reveal {
    /// Where the target's middle was (down the window) before the last turn.
    was: f32,
    /// The notches of that turn.
    turned: f64,
    /// Turns so far.
    turns: usize,
}

/// The most turns of the wheel the runner gives a step's target to come
/// into sight (it measures the first and aims the rest).
const TURNS_TO_REVEAL: usize = 6;

/// Whether `step` waits this frame for its target to be scrolled to: when
/// it's in the window but cut off, the wheel over what it's in turns
/// towards it, as a person would. A view scrolls on the frame after the
/// wheel (its scroll is its state), so the first turn is a notch, and how
/// far that moved the target sets how many notches the next turn needs.
fn scrolled_towards(window: &mut dyn Window, step: &Planned, revealing: &mut Option<Reveal>, now_ms: f64) -> bool {
    let (Does::Click { on, .. } | Does::Drag { on, .. } | Does::Wheel { on, .. }) = &step.does else {
        return false;
    };
    let size = window.screen().size();
    let tree = window.tree();
    if !matches!(window.vocabulary().point(on, &tree, size), Err(Missing::NotShown { .. })) {
        return false;
    }
    let Some((target, around)) = window.vocabulary().hidden(on, &tree, size) else {
        return false;
    };
    let Some(around) = around.first() else { return false };
    let (x, y, w, h) = around.shown;
    let middle = (x + w / 2.0, y + h / 2.0);
    let now = target.rect.1 + target.rect.3 / 2.0;
    let away = f64::from(now - middle.1);
    let notches = match revealing {
        None => away.signum() * NOTCHES_A_SCROLL,
        Some(reveal) => {
            let per_notch = f64::from(reveal.was - now) / reveal.turned;
            if reveal.turns >= TURNS_TO_REVEAL || per_notch.abs() < 1.0 {
                return false; // it doesn't scroll (any further): the step says so
            }
            let notches = away / per_notch;
            if notches.abs() < 1.0 { notches.signum() } else { notches.round() }
        }
    };
    window.screen().wheel(middle, notches, now_ms);
    let turns = revealing.as_ref().map_or(0, |reveal| reveal.turns) + 1;
    *revealing = Some(Reveal {
        was: now,
        turned: notches,
        turns,
    });
    true
}

/// Start `step` on `window`: an instant gesture is done now, one that lasts goes on `active`.
/// Start `step`: what became of it so far, and the window's state before
/// it (what it's judged against when it's done).
fn begin(
    window: &mut dyn Window,
    step: &Planned,
    report: usize,
    seconds: f64,
    now_ms: f64,
    active: &mut Vec<Active>,
) -> (Outcome, [String; 3]) {
    let before = window.state();
    let _ = window.take_refusal(); // a refusal from before this step isn't this step's
    let outcome = start(window, step, report, seconds, now_ms, active, &before);
    window.screen().hold(blitz_traits::events::Modifiers::empty());
    (outcome, before)
}

#[allow(clippy::too_many_arguments)]
fn start(
    window: &mut dyn Window,
    step: &Planned,
    report: usize,
    seconds: f64,
    now_ms: f64,
    active: &mut Vec<Active>,
    before: &[String; 3],
) -> Outcome {
    window.screen().hold(modifiers(&step.hold));
    let size = window.screen().size();
    // What a step names, found; scrolled into view first when it's there
    // but cut off, as a person would: the wheel over what it's in, towards
    // it, a few notches at a time.
    let find = |window: &mut dyn Window, phrase: &str| -> Result<At, Failure> {
        let mut was: Option<(f32, f32)> = None;
        let mut stuck = 0;
        for _ in 0..SCROLLS_TO_FIND {
            let tree = window.tree();
            let found = window.vocabulary().point(phrase, &tree, size);
            match found {
                Err(Missing::NotShown { .. }) => {
                    let Some((target, around)) = window.vocabulary().hidden(phrase, &tree, size) else {
                        return found.map_err(Failure::Missing);
                    };
                    let now = (target.rect.0, target.rect.1);
                    stuck = if was == Some(now) { stuck + 1 } else { 0 };
                    if stuck > 2 {
                        return found.map_err(Failure::Missing);
                    }
                    was = Some(now);
                    // The wheel over the nearest thing around it, towards it.
                    let Some(around) = around.first() else {
                        return found.map_err(Failure::Missing);
                    };
                    let (x, y, w, h) = around.shown;
                    let middle = (x + w / 2.0, y + h / 2.0);
                    let below = target.rect.1 + target.rect.3 / 2.0 > middle.1;
                    window
                        .screen()
                        .wheel(middle, if below { NOTCHES_A_SCROLL } else { -NOTCHES_A_SCROLL }, now_ms);
                }
                other => return other.map_err(Failure::Missing),
            }
        }
        let tree = window.tree();
        window.vocabulary().point(phrase, &tree, size).map_err(Failure::Missing)
    };
    let done = |result: Result<(), Failure>| match result {
        Ok(()) => Outcome::Done(Vec::new()),
        Err(why) => Outcome::Failed(why),
    };
    match &step.does {
        Does::Click { on, double } => done(find(window, on).map(|at| {
            let screen = window.screen();
            for _ in 0..if *double { 2 } else { 1 } {
                screen.move_to(at, false, now_ms);
                screen.down(at, now_ms);
                screen.up(at, now_ms);
            }
        })),
        Does::Drag { on, to } => done(find(window, on).and_then(|from| {
            let to = match to {
                Target::Named(name) => find(window, name)?,
                Target::By(dx, dy) => (from.0 + dx, from.1 + dy),
            };
            active.push(Active {
                report,
                client: step.client,
                from,
                to,
                started: seconds,
                lasts: step.lasts,
                pressed: false,
                hold: step.hold.clone(),
                then_hold: step.then_hold.clone(),
                switched: false,
                before: before.clone(),
                must_change: step.must_change,
            });
            Ok(())
        })),
        Does::Wheel { on, lines } => done(find(window, on).map(|at| window.screen().wheel(at, *lines, now_ms))),
        Does::Key { chord } => {
            window.key(chord, now_ms);
            Outcome::Done(Vec::new())
        }
        Does::Type { text } => {
            for c in text.chars() {
                window.screen().key(&c.to_string(), now_ms);
            }
            Outcome::Done(Vec::new())
        }
        Does::Screenset { name } => match window.screensets().into_iter().find(|(set, _)| set.eq_ignore_ascii_case(name)) {
            Some((_, Some(slot))) => {
                // Judged like any key: the workspace's shown set is the view's.
                key(window.screen(), &format!("ctrl+{slot}"), now_ms);
                Outcome::Done(Vec::new())
            }
            Some((_, None)) => Outcome::Failed(Failure::NoWay(format!(
                "the {name} screenset has no number key, and nothing on screen switches to it"
            ))),
            None => Outcome::Failed(Failure::NoWay(format!("this window has no {name} screenset"))),
        },
        Does::Panel { name, open } => Outcome::Failed(Failure::NoWay(format!(
            "nothing on screen {} a {name} panel: switch screenset instead",
            if *open { "opens" } else { "closes" }
        ))),
        Does::Action { name, args } => match window.action(name, args, now_ms) {
            Ok(()) => Outcome::ViaAction,
            Err(why) => Outcome::Failed(Failure::Refused(why)),
        },
        Does::Edit { file, text } => match edit(file, text) {
            Ok(()) => Outcome::Done(Vec::new()),
            Err(why) => Outcome::Failed(Failure::NoWay(why)),
        },
        Does::Line { up } => match window.line(*up) {
            Ok(()) => Outcome::Done(Vec::new()),
            Err(why) => Outcome::Failed(Failure::NoWay(why)),
        },
        Does::Wait => Outcome::Done(Vec::new()),
    }
}

/// A theme pack's file in the themes folder written (`text` empty: taken
/// away), as a person saving it in an editor would.
fn edit(file: &str, text: &str) -> Result<(), String> {
    let folder = crate::chrome::themes_folder().ok_or("no themes folder to edit in")?;
    let path = folder.join(file);
    if text.is_empty() {
        return match std::fs::remove_file(&path) {
            Err(why) if why.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {why}", path.display())),
            _ => Ok(()),
        };
    }
    std::fs::write(&path, text).map_err(|why| format!("{}: {why}", path.display()))
}

/// Every file a script's `edit` steps wrote, taken away: a run leaves the
/// themes folder as it found it.
fn unedit(plan: &[Planned]) {
    for step in plan {
        if let Does::Edit { file, .. } = &step.does {
            // Already gone, or never written: nothing to take away.
            let _ = edit(file, "");
        }
    }
}

/// A chord ("ctrl+shift+z", "Enter", "t") pressed on `screen`.
pub fn key(screen: &mut Headless, chord: &str, now_ms: f64) {
    let parts: Vec<&str> = chord.split('+').collect();
    let (name, mods) = parts.split_last().expect("split gives one at least");
    screen.hold(modifiers(&mods.join("+")));
    screen.key(name, now_ms);
    screen.hold(blitz_traits::events::Modifiers::empty());
}

/// The frames of each group, in order of first appearance: one small clip each (`--steps`).
pub fn by_group(run: &Run) -> Vec<(String, Vec<Picture>)> {
    let mut out: Vec<(String, Vec<Picture>)> = Vec::new();
    for (frame, group) in run.frames.iter().zip(&run.groups) {
        match out.iter_mut().find(|(name, _)| name == group) {
            Some((_, frames)) => frames.push(frame.clone()),
            None => out.push((group.clone(), vec![frame.clone()])),
        }
    }
    out
}

/// A table of every step and what became of it, as Markdown.
pub fn table(run: &Run, script: &Script) -> String {
    let mut out = String::from("| # | at | who | step | outcome |\n|---|---|---|---|---|\n");
    for report in &run.reports {
        let who = script.clients.get(report.step.client).map_or("?", |c| c.name.as_str());
        let outcome = match &report.outcome {
            Outcome::Done(changed) if changed.is_empty() => "done through the UI".to_owned(),
            Outcome::Done(changed) => format!("done through the UI (changed the {})", changed.join(" and the ")),
            Outcome::Refused(why) => format!("refused, as it should be: {}", why.replace('|', "\\|")),
            Outcome::ViaAction => "**via action**".to_owned(),
            Outcome::FellBack(why) => format!("not yet through the UI ({}); **via action**", why.to_string().replace('|', "\\|")),
            Outcome::Failed(why) => format!("FAILED: {}", why.to_string().replace('|', "\\|")),
        };
        out.push_str(&format!(
            "| {} | {:.1} | {who} | {} | {outcome} |\n",
            report.step.index,
            report.step.at,
            report.step.says.replace('|', "\\|")
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_to_be_refused_is_as_wanted_only_when_it_is() {
        let steps = |refused: &str| {
            let script = format!(
                "name guest\nseconds 1\nclients ({{name Ana, theme studio, screenset Mix}})\nsteps ({{at 0.1, does click, on \"the mute button of track Bass\"{refused}}})"
            );
            Script::parse(&script).expect("it reads").plan().expect("it plans")
        };
        let refused = || Outcome::Failed(Failure::Refused("a guest".into()));
        let (guest, member) = (&steps(", refused true")[0], &steps("")[0]);
        assert!(matches!(as_wanted(guest, refused()), Outcome::Refused(why) if why == "a guest"));
        assert!(matches!(as_wanted(guest, Outcome::Done(Vec::new())), Outcome::Failed(_)));
        assert!(matches!(as_wanted(member, refused()), Outcome::Failed(Failure::Refused(_))));
        assert!(matches!(as_wanted(member, Outcome::Done(Vec::new())), Outcome::Done(_)));
    }
}
