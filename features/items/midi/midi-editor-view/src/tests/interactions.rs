//! The editor's interaction clips (`apps/showcase/midi-editor.styx`), run
//! through the showcase kit's own runner: each a one-person script on the
//! `midi` fixture, its steps real pointer and modifier events found by the
//! names in `POINTING`, judged done only when it changed something and
//! nothing refused it. What each leaves is a committed snapshot
//! (`tests/snapshots/interactions/`). Every gesture in `GESTURES` has a
//! clip; the ones not done yet are listed.
//!
//! With `UPDATE_CLIPS=1` it also films each clip in the Studio look into
//! `docs/showcase/interactions/midi-editor/` with its page, as the
//! arrangement's are made.

use std::{cell::RefCell, path::PathBuf, rc::Rc};

use dioxus::prelude::*;
use facet::Facet;
use headless_window::Headless;
use showcase_kit::{
    chrome::{self, Caption, Framed, Look},
    film,
    gallery::file_name,
    point::Vocabulary,
    runner::{self, Filming, Outcome, Room, Run, Window},
    script::{Client, Script, Step},
};
use view_fixtures::Desk;
use view_shell::{Bench, Host, Shell, View};

/// The clips, as written.
#[derive(Debug, Clone, PartialEq, Facet)]
struct Clips {
    view: String,
    fixture: String,
    interactions: Vec<Interaction>,
}

#[derive(Debug, Clone, PartialEq, Facet)]
struct Interaction {
    name: String,
    binding: String,
    /// Its own fixture, when not the file's.
    fixture: Option<String>,
    seconds: f64,
    steps: Vec<Step>,
    expect: Option<Vec<String>>,
}

/// The clips of `apps/showcase/<file>.styx`.
fn clips(file: &str) -> Clips {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../../../apps/showcase/{file}.styx"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|why| panic!("{}: {why}", path.display()));
    facet_styx::from_str(&text).unwrap_or_else(|why| panic!("{}: {why}", path.display()))
}

/// Each file of clips, and the gestures it has one of each of: the
/// editor's, and those of an item edited in the arrangement.
const FILES: [(&str, &[(&str, &str)]); 2] = [("midi-editor", crate::GESTURES), ("midi-inline", crate::INLINE_GESTURES)];

/// The gestures not done yet: each a gap in the editor.
const NOT_YET: &[&str] = &[];

thread_local! {
    // layout:allow(static) the clip's clock: the runner's frame, read by the view through `Host::now_ms`
    static NOW_MS: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

fn now_ms() -> f64 {
    NOW_MS.with(std::cell::Cell::get)
}

#[derive(Clone, Default)]
struct Slot(Rc<RefCell<Option<Signal<Caption>>>>);

/// The editor in a showcase frame, as `apps/showcase`'s clips are drawn.
#[component]
fn Clip() -> Element {
    let look: Look = use_context();
    let slot: Slot = use_context();
    let caption = use_context_provider(|| Signal::new(Caption::default()));
    slot.0.borrow_mut().replace(caption);
    rsx! {
        style { "html, body {{ margin: 0; padding: 0; width: 100%; height: 100%; }}" }
        // The window's size in pixels: a percentage of the document's
        // body (which has no height of its own) would leave the shell 0 px
        // tall, as `apps/showcase`'s clip frame does today.
        div { style: "position:relative; width:{SIZE.0}px; height:{SIZE.1}px;", Framed { look, Shell {} } }
    }
}

/// One editor on a desk: a room of one.
struct Editor {
    screen: Headless,
    bench: Bench,
    desk: Rc<RefCell<Desk>>,
    caption: Signal<Caption>,
    look: Look,
    words: Vocabulary,
    refused: Option<String>,
}

const SIZE: (u32, u32) = (1280, 800);

impl Editor {
    /// The screen's tree with what the editor publishes of its canvas
    /// (notes, rows, keys, the lane's points) as elements.
    fn shown(&self) -> headless_window::Tree {
        let tree = self.screen.tree();
        // In the arrangement, what that draws too.
        let tree = match self.bench.geometry.borrow().clone() {
            Some(geometry) => headless_window::with_anchors(tree, &geometry, SIZE),
            None => tree,
        };
        match self.bench.midi_geometry.borrow().clone() {
            Some(geometry) => headless_window::with_anchors(tree, &geometry, SIZE),
            None => tree,
        }
    }

    fn open(view: &str, fixture: &str, theme: &str) -> Editor {
        NOW_MS.with(|now| now.set(0.0));
        let fixture = view_fixtures::named(fixture).expect("a fixture");
        let look = chrome::look(theme).expect("a look");
        let desk = Rc::new(RefCell::new(Desk::new(fixture)));
        let host = Host::new(desk.clone(), View::parse(view).expect("a view"), now_ms, view_shell::never);
        let bench_slot = host.bench.clone();
        let slot = Slot::default();
        let vdom = VirtualDom::new(Clip)
            .with_root_context(host)
            .with_root_context(look)
            .with_root_context(slot.clone());
        let screen = Headless::new(vdom, SIZE, 0.0);
        let bench = bench_slot.borrow().clone().expect("the shell made its bench");
        let caption = (*slot.0.borrow()).expect("the clip made its caption");
        let words = Vocabulary::new()
            .with_pairs("midi editor", crate::POINTING)
            .with_pairs("arrangement", timeline_view::POINTING);
        Editor {
            screen,
            bench,
            desk,
            caption,
            look,
            words,
            refused: None,
        }
    }

    /// What the gestures left: every note and controller point, and which
    /// notes are drawn selected.
    fn outcome(&self) -> String {
        let mut out = String::new();
        let desk = self.desk.borrow();
        for item in &desk.timeline().presence.items {
            if self.bench.view() == View::Arrangement {
                let at = desk.project().items.get(*item).map(|item| (item.position, item.length));
                out.push_str(&format!("item {} at {at:?}\n", item.0));
            } else if *item != view_fixtures::midi::ids::ITEM {
                out.push_str(&format!("item {}\n", item.0));
            }
            out.push_str(&self.item_outcome(*item));
        }
        let tree = self.shown();
        let selected: Vec<&str> = tree
            .elements
            .iter()
            .filter(|e| e.attr("data-note").is_some() && e.attr("data-selected") == Some("true"))
            .filter_map(|e| e.attr("data-note"))
            .collect();
        out.push_str(&format!("selected: {selected:?}\n"));
        if self.bench.view() == View::Arrangement {
            let inline = self.bench.midi_opened.borrow();
            out.push_str(&format!(
                "open in the arrangement: {}\n",
                tree.elements.iter().any(|e| e.attr("data-midi-editor").is_some())
            ));
            out.push_str(&format!("opened in the editor: {inline:?}\n"));
        }
        out
    }

    /// Every note and controller point `item` has.
    fn item_outcome(&self, item: item::ItemId) -> String {
        let desk = self.desk.borrow();
        let item = desk.project().items.get(item).cloned().expect("the item");
        let content = midi_item::MidiItem::of(&item).expect("a MIDI item");
        let mut out = String::new();
        // A long item's by how many and what they add up to.
        if content.notes.len() > 1_000 {
            let sum = |of: fn(&midi_item::Note) -> i64| content.notes.values().map(of).sum::<i64>();
            let (starts, pitches) = (sum(|note| note.start), sum(|note| i64::from(note.pitch)));
            return format!("{} notes, starts {starts}, pitches {pitches}\n", content.notes.len());
        }
        for (id, note) in &content.notes {
            let spelt = note.spelling.map(|s| format!(" spelt {s}")).unwrap_or_default();
            let muted = if note.muted { " muted" } else { "" };
            out.push_str(&format!(
                "note {}: {} +{} pitch {} velocity {}{spelt}{muted}\n",
                id.0, note.start, note.length, note.pitch, note.velocity
            ));
        }
        for (id, event) in &content.events {
            out.push_str(&format!("event {}: {}\n", id.0, event.encode()));
        }
        out
    }
}

impl Room for Editor {
    fn windows(&mut self) -> Vec<&mut dyn Window> {
        vec![self as &mut dyn Window]
    }

    fn advance(&mut self, now: f64) {
        NOW_MS.with(|clock| clock.set(now));
        let bench = self.bench.clone();
        self.screen.in_runtime(|| bench.tick());
        self.screen.settle(now);
    }
}

impl Window for Editor {
    fn screen(&mut self) -> &mut Headless {
        &mut self.screen
    }

    fn tree(&mut self) -> headless_window::Tree {
        self.shown()
    }

    fn vocabulary(&self) -> &Vocabulary {
        &self.words
    }

    fn action(&mut self, name: &str, _args: &str, _now: f64) -> Result<(), String> {
        Err(format!("an interaction clip runs no named actions ({name}): gestures only"))
    }

    fn screensets(&self) -> Vec<(String, Option<u8>)> {
        Vec::new()
    }

    fn screenset(&self) -> String {
        "MIDI editor".into()
    }

    fn caption(&mut self, caption: Caption) {
        let mut signal = self.caption;
        if *signal.peek() != caption {
            self.screen.in_runtime(|| signal.set(caption));
        }
    }

    fn accent(&self) -> [u8; 3] {
        let (r, g, b) = self.look.accent;
        [r, g, b]
    }

    /// The document, the presence with what's heard, and what the editor draws (its view
    /// state is its own: the camera, the selection, the grid).
    fn state(&self) -> [String; 3] {
        let desk = self.desk.borrow();
        [
            format!("{:?}", desk.project()),
            format!("{:?} {:?}", desk.timeline().presence, self.bench.midi_heard.borrow()),
            self.shown().snapshot(),
        ]
    }

    fn take_refusal(&mut self) -> Option<String> {
        let sent = self.desk.borrow_mut().take_sent();
        let refused = sent.into_iter().rev().find_map(|sent| sent.refused.map(|why| format!("{why:?}")));
        let bench = self.bench.clone();
        let shown = self.screen.in_runtime(|| bench.refused.peek().clone());
        let fresh = shown.filter(|why| self.refused.as_ref() != Some(why));
        if let Some(why) = &fresh {
            self.refused = Some(why.clone());
        }
        refused.or(fresh)
    }
}

/// `interaction` filmed in `theme`: the run, what it left, and what it
/// expected on screen that isn't there.
fn film_one(clips: &Clips, interaction: &Interaction, theme: &str, filming: &Filming) -> (Run, String, Vec<String>) {
    let fixture = interaction.fixture.as_ref().unwrap_or(&clips.fixture);
    let script = Script {
        name: interaction.name.clone(),
        seconds: interaction.seconds,
        opens: Some(fixture.clone()),
        clients: vec![Client::new("You", theme, "MIDI editor")],
        steps: interaction.steps.clone(),
    };
    let mut room = Editor::open(&clips.view, fixture, theme);
    let run = runner::run(&script, &mut room, filming).expect("the clip runs");
    let tree = room.shown();
    let mut unmet = Vec::new();
    for want in interaction.expect.iter().flatten() {
        let (count, phrase) = match want.split_once(" of ") {
            Some((n, rest)) if n.trim().parse::<usize>().is_ok() => (n.trim().parse::<usize>().ok(), rest),
            _ => (None, want.as_str()),
        };
        let met = match count {
            Some(n) => room
                .words
                .count(phrase, &tree, SIZE)
                .map(|have| (have == n, format!("{have} on screen"))),
            None => room.words.element(phrase, &tree, SIZE).map(|_| (true, String::new())),
        };
        match met {
            Ok((true, _)) => {}
            Ok((false, have)) => unmet.push(format!("expected {want}, {have}")),
            Err(why) => unmet.push(format!("expected {want}: {why}")),
        }
    }
    (run, room.outcome(), unmet)
}

/// Done, or why not: a step the UI didn't do, or something expected missing.
fn done(run: &Run, unmet: &[String]) -> Result<(), String> {
    if let Some(report) = run.reports.iter().find(|report| report.outcome.is_gap()) {
        return Err(match &report.outcome {
            Outcome::Failed(why) | Outcome::FellBack(why) => format!("step {} ({}): {why}", report.step.index, report.step.says),
            _ => unreachable!("a gap is a failure or a fallback"),
        });
    }
    unmet.first().map_or(Ok(()), |why| Err(why.clone()))
}

#[test]
fn every_clip_leaves_what_its_snapshot_says() {
    leave_their_snapshots(&clips("midi-editor"));
}

#[test]
fn every_clip_in_the_arrangement_leaves_what_its_snapshot_says() {
    leave_their_snapshots(&clips("midi-inline"));
}

fn leave_their_snapshots(clips: &Clips) {
    let filming = Filming {
        frames: false,
        ..Filming::default()
    };
    // Each clip is an editor of its own: as many at once as there are cores.
    let next = std::sync::atomic::AtomicUsize::new(0);
    let film = || {
        let mut found = Vec::new();
        while let Some(interaction) = clips.interactions.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
            let (run, outcome, unmet) = film_one(clips, interaction, "studio", &filming);
            headless_window::assert_snapshot(&format!("interactions/{}", file_name(&interaction.name)), &outcome);
            if let Err(why) = done(&run, &unmet) {
                eprintln!("not yet: {}: {why}", interaction.name);
                found.push(interaction.name.as_str());
            }
        }
        found
    };
    let not_yet: Vec<&str> = std::thread::scope(|scope| {
        let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get).min(8);
        let workers: Vec<_> = (0..cores).map(|_| scope.spawn(film)).collect();
        let done = workers
            .into_iter()
            .flat_map(|worker| worker.join().unwrap_or_else(|why| std::panic::resume_unwind(why)));
        done.collect()
    });
    assert_eq!(
        not_yet, NOT_YET,
        "the gestures not done yet changed: update NOT_YET (and the report)"
    );
}

#[test]
fn every_gesture_the_editor_has_has_a_clip() {
    for (file, gestures) in FILES {
        let clips = clips(file);
        let clipped = |name: &str| clips.interactions.iter().any(|clip| clip.name == name);
        let missing: Vec<&str> = gestures.iter().map(|(name, _)| *name).filter(|name| !clipped(name)).collect();
        assert!(missing.is_empty(), "gestures with no clip in {file}: {missing:?}");
    }
}

/// With `UPDATE_CLIPS=1`: each clip in the Studio look (one look keeps
/// `docs/showcase` small; the gallery shows the others), and the page.
#[test]
fn the_clips_and_their_page_are_made_on_request() {
    if std::env::var_os("UPDATE_CLIPS").is_none() {
        return;
    }
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../../docs/showcase/interactions/midi-editor");
    let filming = Filming {
        shrink: 2,
        ..Filming::default()
    };
    let theme = "studio";
    let mut rows = Vec::new();
    for clips in FILES.map(|(file, _)| clips(file)) {
        for interaction in &clips.interactions {
            let (run, _, unmet) = film_one(&clips, interaction, theme, &filming);
            let bytes = film::gif(&run.frames, (100 / filming.fps) as u16);
            film::write(&out.join(theme).join(format!("{}.gif", file_name(&interaction.name))), &bytes).expect("written");
            rows.push((interaction.name.clone(), interaction.binding.clone(), done(&run, &unmet)));
        }
    }
    let done_count = rows.iter().filter(|(_, _, state)| state.is_ok()).count();
    let mut page = format!(
        "# The MIDI editor, gesture by gesture\n\nOne clip per gesture, made by `UPDATE_CLIPS=1 cargo test -p midi-editor-view --lib tests::interactions` from `apps/showcase/midi-editor.styx` and `midi-inline.styx` (in the arrangement): real pointer and modifier events through the editor on the `midi` fixture, the held keys in the key badge. *Not yet* is a gesture the editor can't do yet (the run says why).\n\n{done_count} of {} gestures done.\n\n| clip | gesture | binding | |\n|---|---|---|---|\n",
        rows.len()
    );
    for (name, binding, state) in &rows {
        let file = file_name(name);
        let state = state
            .as_ref()
            .map_or_else(|why| format!("**not yet**: {}", why.replace('|', "\\|")), |()| "done".to_owned());
        page.push_str(&format!("| ![{name}]({theme}/{file}.gif) | {name} | {binding} | {state} |\n"));
    }
    film::write(&out.join("README.md"), page.as_bytes()).expect("written");
}
