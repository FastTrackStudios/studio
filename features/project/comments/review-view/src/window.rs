//! The page drawn as the phone app draws it (Blitz), and touched.
//! `REVIEW_SHOTS=<folder>` keeps the pictures.

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use comment::{Comment, CommentAction, Moment, Writer};
use dioxus::prelude::*;
use headless_window::Headless;
use media::{Decoded, MediaId, MediaPeaks};
use mix_wave::Shapes;
use project::ProjectState;

use crate::{Review, ReviewPage};

/// A phone's page, between the bars round it.
const ROOM: (u32, u32) = (402, 646);

/// The phone frame's colours and sizes, so the pictures are as the app's.
const TOKENS: &str = ".st { --bg:#0b0c0f; --tx:#f5f6f8; --t2:#ffffff8f; --t3:#ffffff6b; --hair:#ffffff14; --glass:#ffffff17; --acc:#62b8ff; --glow:#27406e; --s-main:17px; --s-side:15px; --s-small:13px; position:absolute; inset:0; color:var(--tx); background:radial-gradient(120% 46% at 50% 0, var(--glow), transparent 100%), var(--bg); font:400 17px/1.3 system-ui, sans-serif; }";

thread_local! {
    // layout:allow(static) what a test's window made of the presses, read after
    static NOW: RefCell<(ProjectState, Vec<f64>)> = RefCell::default();
    // layout:allow(static) where the song is, seconds
    static AT: Cell<f64> = const { Cell::new(0.0) };
}

fn me() -> Writer {
    Writer::person(1, "Ada")
}

/// The band's song with what was said about it.
fn song() -> ProjectState {
    let agent = Writer::agent("Claude");
    let one = Comment::new(me(), 1, Moment::at(4.0), "Snare gets lost when the guitars come in");
    let answer = one.reply(agent, 2, "Snare up 1.5 dB in the chorus, guitars 1 dB down at 2 kHz. Listen again?");
    let two = Comment::new(
        Writer::person(2, "Cleo"),
        3,
        Moment::at(9.0),
        "Kick is too clicky through this whole part",
    );
    let two = two.through(Moment::at(13.0));
    let three = Comment::new(me(), 4, Moment::at(17.0), "Love this fill, keep it");
    let done = CommentAction::SetCommentDone {
        id: three.id.clone(),
        done: true,
        by: me(),
    };
    let said = [one, answer, two, three].map(|comment| CommentAction::AddComment { comment });
    let band = view_fixtures::named("band").expect("the band").project;
    said.into_iter()
        .chain([done])
        .fold(band, |song, action| song.apply(&action.into()).expect("said"))
}

/// A made-up recording: beats that die away.
fn recorded(media: &MediaId) -> Arc<MediaPeaks> {
    const HZ: u32 = 4_000;
    let beats = 0.5 / (1.0 + (media.0.len() % 3) as f32);
    let heard = (0..HZ * 60)
        .map(|n| {
            let at = n as f32 / HZ as f32 * beats;
            (1.0 - at.fract()).powi(3) * if n % 2 == 0 { 0.8 } else { -0.8 }
        })
        .collect();
    Arc::new(MediaPeaks::of(&Decoded::new(HZ, HZ, vec![heard])))
}

#[component]
fn Held(#[props(default = ROOM.0)] width: u32, #[props(default)] panel: bool) -> Element {
    let mut project = use_signal(|| NOW.with_borrow(|now| now.0.clone()));
    let mut playhead = use_signal(|| AT.get());
    let playing = use_signal(|| true);
    let known = use_signal(|| 0_u64);
    let me = use_signal(me);
    let run = use_callback(move |action: CommentAction| {
        let next = project.peek().apply(&action.into()).expect("applies");
        project.set(next.clone());
        NOW.with_borrow_mut(|now| now.0 = next);
    });
    let go = use_callback(move |to: f64| {
        playhead.set(to);
        NOW.with_borrow_mut(|now| now.1.push(to));
    });
    let of = use_callback(|media: MediaId| Some(recorded(&media)));
    let today = use_callback(|()| 1_000);
    use_context_provider(|| Review {
        project: project.into(),
        playhead: playhead.into(),
        playing: playing.into(),
        me: me.into(),
        run,
        go,
        shapes: Some(Shapes { of, version: known.into() }),
        today,
        rest: None,
    });
    rsx! {
        style { {TOKENS} }
        div { class: "st",
            if panel { crate::ReviewPanel {} } else { ReviewPage { width: f64::from(width) } }
        }
    }
}

/// The page with the song at `at`.
fn opened(at: f64) -> Headless {
    AT.set(at);
    NOW.with_borrow_mut(|now| *now = (song(), Vec::new()));
    let mut window = Headless::new(VirtualDom::new(|| rsx! { Held {} }), ROOM, 0.0);
    window.settle(0.0);
    window.settle(50.0);
    window
}

fn tap(window: &mut Headless, selector: &str, at: f64) {
    let middle = window.middle(selector).unwrap_or_else(|| panic!("{selector} is there"));
    window.down(middle, at);
    window.up(middle, at + 10.0);
    window.settle(at + 20.0);
    window.settle(at + 60.0);
}

fn typed(window: &mut Headless, text: &str, at: f64) {
    for letter in text.chars() {
        window.key(&letter.to_string(), at);
    }
    window.settle(at + 10.0);
}

fn keep(window: &mut Headless, name: &str) {
    if let Some(folder) = std::env::var_os("REVIEW_SHOTS") {
        headless_window::write_png(&std::path::Path::new(&folder).join(name), &window.pixels()).expect("kept");
    }
}

/// What was said last: where, to where, the words, and whether it's a reply.
fn last_said() -> (f64, Option<f64>, String, bool) {
    NOW.with_borrow(|(song, _)| {
        let comments = song.comments.all().iter().filter(|comment| comment.written == 1_000);
        let said = comments.last().expect("something new");
        (
            said.at.seconds,
            said.until.map(|until| until.seconds),
            said.text.clone(),
            said.is_reply(),
        )
    })
}

fn went() -> Option<f64> {
    NOW.with_borrow(|now| now.1.last().copied())
}

fn id_of(text: &str) -> String {
    let find = |song: &ProjectState| {
        song.comments
            .all()
            .iter()
            .find(|comment| comment.text.starts_with(text))
            .map(|comment| comment.id.to_string())
    };
    NOW.with_borrow(|now| find(&now.0)).expect("said")
}

#[test]
fn a_comment_is_written_at_the_moment_heard() {
    let mut window = opened(10.0);
    keep(&mut window, "review.png");
    let playing = format!("[data-review-comment={}]", id_of("Kick"));
    assert!(
        window.find(&format!("{playing}[data-review-playing=true]")).is_some(),
        "the one playing is marked"
    );

    let sends = |window: &Headless| window.find("[data-review-send]").is_some();
    tap(&mut window, "[data-review-write]", 0.0);
    assert!(!sends(&window), "nothing to send yet");
    typed(&mut window, "too dry", 100.0);
    assert!(sends(&window));
    keep(&mut window, "review-typing.png");
    window.key("Enter", 200.0);
    window.settle(210.0);
    assert_eq!(last_said(), (10.0, None, "too dry".to_owned(), false));
}

#[test]
fn a_press_on_a_comment_goes_there_and_it_can_be_answered() {
    let mut window = opened(10.0);
    let first = id_of("Snare gets");
    tap(&mut window, &format!("[data-review-go={first}]"), 0.0);
    assert_eq!(went(), Some(4.0));
    keep(&mut window, "review-open.png");
    let does = |window: &Headless, what: &str| window.find(&format!("[data-review-does={what}]")).is_some();
    assert!(
        does(&window, "reply") && does(&window, "edit") && does(&window, "delete"),
        "it's one's own"
    );

    tap(&mut window, "[data-review-does=reply]", 100.0);
    typed(&mut window, "better", 200.0);
    tap(&mut window, "[data-review-send]", 300.0);
    assert_eq!(last_said(), (4.0, None, "better".to_owned(), true));

    tap(&mut window, &format!("[data-review-go={}]", id_of("Kick")), 1_000.0);
    assert_eq!(went(), Some(9.0));
    assert!(
        does(&window, "reply") && !does(&window, "edit") && !does(&window, "delete"),
        "somebody else's"
    );
}

#[test]
fn a_comment_is_ticked_and_ones_own_taken_back() {
    let mut window = opened(0.0);
    let kick = id_of("Kick");
    tap(&mut window, &format!("[data-review-comment={kick}] [data-review-done]"), 0.0);
    let done = |id: &str| {
        NOW.with_borrow(|now| {
            now.0
                .comments
                .all()
                .iter()
                .find(|comment| comment.id.0 == *id)
                .map(|comment| comment.done)
        })
    };
    assert_eq!(done(&kick), Some(true));
    let own = id_of("Love");
    tap(&mut window, &format!("[data-review-go={own}]"), 1_000.0);
    tap(&mut window, "[data-review-does=delete]", 2_000.0);
    assert_eq!(done(&own), None);
}

#[test]
fn a_press_on_the_wave_goes_to_a_pin_or_a_place() {
    let mut window = opened(10.0);
    let (left, top, width, _) = window.find("[data-mix-wave]").expect("the wave");
    // `seconds` from the line in the middle.
    let x_of = |seconds: f64| left + width / 2.0 + (seconds * crate::page::SCALE) as f32;
    let press = |window: &mut Headless, x: f32, at: f64| {
        window.down((x, top + 60.0), at);
        window.up((x, top + 60.0), at + 30.0);
        window.settle(at + 40.0);
        went().expect("somewhere")
    };
    assert_eq!(press(&mut window, x_of(-1.0) + 20.0, 0.0), 9.0, "as good as on the pin");
    let between = press(&mut window, x_of(5.0), 1_000.0);
    assert!((between - 14.0).abs() < 0.1, "{between}");
}

#[test]
fn a_range_is_lit_from_its_start_to_where_the_song_is() {
    let mut window = opened(20.0);
    assert_eq!(window.find("[data-mix-wave-lit=20]"), None);
    tap(&mut window, "[data-review-range]", 0.0);
    let (left, _, width, _) = window.find("[data-mix-wave]").expect("the wave");
    window.down((left + width / 2.0 + 65.0, 60.0), 100.0);
    window.up((left + width / 2.0 + 65.0, 60.0), 130.0);
    window.settle(140.0);
    let (_, _, wide, _) = window.find("[data-mix-wave-lit=20]").expect("lit");
    assert!((wide - 65.0).abs() < 1.0, "{wide}");
    keep(&mut window, "review-range.png");
    tap(&mut window, "[data-review-range]", 200.0);
    tap(&mut window, "[data-review-write]", 400.0);
    typed(&mut window, "muddy", 500.0);
    tap(&mut window, "[data-review-send]", 600.0);
    let (from, to, words, _) = last_said();
    assert_eq!((from, words.as_str()), (20.0, "muddy"));
    assert!((to.expect("a range") - 25.0).abs() < 0.1);
}

#[test]
fn leaving_the_field_keeps_the_words_and_original_time() {
    let mut window = opened(10.);
    tap(&mut window, "[data-review-write]", 0.);
    typed(&mut window, "keep this", 100.);
    tap(&mut window, "[data-review-go]", 200.);
    assert!(window.find("[data-review-send]").is_some());
    tap(&mut window, "[data-review-send]", 300.);
    assert_eq!(last_said(), (10., None, "keep this".to_owned(), false));
}

#[test]
fn long_threads_at_360_keep_the_field_and_last_reply_in_reach() {
    let author = Writer::person(8, "An author with a very long display name that should not cover the timestamp");
    let mut project = song();
    let words = "At the very end please turn this phrase down. ".repeat(12);
    let mut comments = Vec::new();
    for n in 0..60 {
        let root = Comment::new(author.clone(), 10 + n * 2, Moment::at(n as f64), &format!("{n} {words}"));
        let answer = root.reply(me(), 11 + n * 2, "Listen again near the end of this phrase.");
        comments.extend([root, answer]);
    }
    let last = comments.last().unwrap().id.clone();
    project.comments = comment::Comments::from_parts(comments);
    NOW.with_borrow_mut(|now| *now = (project, vec![]));
    AT.set(0.);
    let app = VirtualDom::new(|| rsx! { Held { width: 360 } });
    let mut window = Headless::new(app, (360, 600), 0.);
    window.settle(50.);
    window.settle(120.);
    keep(&mut window, "long-360.png");
    window.wheel((160., 330.), 3000., 200.);
    window.settle(700.);
    window.settle(1200.);
    let selector = format!("[data-review-reply={last}]");
    let (x, y, w, h) = window.find(&selector).expect("last reply visible");
    assert!(x >= 0. && x + w <= 360. && y >= 0. && y + h <= 550., "{x} {y} {w} {h}");
    tap(&mut window, "[data-review-write]", 1300.);
    typed(&mut window, "Noted", 1400.);
    let (x, _, w, _) = window.find("[data-review-send]").expect("send");
    assert!(x + w <= 360.);
    keep(&mut window, "last-360.png");
}

#[test]
fn desktop_panel_and_phone_share_the_section_wave() {
    NOW.with_borrow_mut(|now| *now = (song(), vec![]));
    AT.set(0.);
    for panel in [false, true] {
        let app = VirtualDom::new_with_props(Held, HeldProps { width: 360, panel });
        let mut window = Headless::new(app, (360, 640), 0.);
        window.settle(0.);
        window.settle(80.);
        window.settle(150.);
        let (x, _, width, _) = window.find("[data-wave-section=0]").expect("opening section");
        assert!((x - 180.).abs() < 1. && width > 30., "section at the playhead: {x} {width}");
        assert!(window.find("[data-review-pin]").is_some());
        keep(&mut window, if panel { "panel-360.png" } else { "review-360.png" });
    }
}
