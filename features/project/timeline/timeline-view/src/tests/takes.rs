//! Take lanes drawn and pressed: their stars, the filter by them, the page a
//! best comp is asked for on, and why it chose each phrase's take.

use comping::{Marks, NextBest, PhraseReason, Stretch, Take, Why};
use dioxus::prelude::*;
use item::{ItemAction, Rating};
use project::{HistoryAction, ProjectAction};
use timeline::TimelineAction;
use timeline_view_model::{Edit, takes};
use view_fixtures::song::{COMP, DRUMS, GUITARS, LANE_1, LANE_2, VOCAL, VOCAL_TAKE_1, VOCAL_TAKE_2};

use crate::{ArrangementView, Reasons};

const DESK: (u32, u32) = (1080, 740);
const PHONE: (u32, u32) = (402, 874);

/// The song with the vocal's lanes in sight.
fn vocal() -> view_fixtures::Fixture {
    let mut fixture = view_fixtures::song();
    fixture.timeline.view.folded = vec![DRUMS, GUITARS];
    fixture.timeline.view.lanes_shown = vec![VOCAL];
    // Its takes begin at 8 s.
    (fixture.timeline.view.zoom, fixture.timeline.view.scroll) = (40.0, 7.0);
    fixture
}

fn picture(name: &str, picture: &headless_window::Picture) {
    if let Some(folder) = std::env::var_os("TAKE_PICTURES") {
        headless_window::write_png(&std::path::Path::new(&folder).join(name), picture).unwrap();
    }
}

fn drawn(name: &str, view: &mut view_test::Mounted) {
    let (width, height, rgba) = view.pixels();
    picture(name, &headless_window::Picture { width, height, rgba });
}

fn stars(view: &view_test::Mounted, lane: comping::LaneId) -> Option<Rating> {
    takes::rating(&view.project(), &view.timeline().view, VOCAL, lane, None)
}

#[test]
fn a_star_pressed_rates_the_take_and_undo_takes_it_back() {
    let mut view = view_test::Mounted::sized(view_shell::View::Arrangement, vocal(), DESK);
    let star = view.middle("data-star", "4").expect("the lanes have stars");
    view.click(star);
    view.settle();
    let rated = [LANE_1, LANE_2].map(|lane| stars(&view, lane));
    assert_eq!(
        rated.iter().flatten().collect::<Vec<_>>(),
        [&Rating::Up(4)],
        "one lane, and its four stars"
    );
    assert!(view.find("data-stars", "4").is_some());
    drawn("a60-2781-stars-desktop.png", &mut view);
    view.run(Edit::Project(ProjectAction::History(HistoryAction::Undo))).unwrap();
    assert_eq!([LANE_1, LANE_2].map(|lane| stars(&view, lane)), [None, None]);
    assert!(view.find("data-stars", "4").is_none());
}

#[test]
fn only_the_takes_with_so_many_stars_show_until_the_filter_is_cleared() {
    let mut fixture = vocal();
    for (id, lane, many) in [(VOCAL_TAKE_1, LANE_1, 2), (VOCAL_TAKE_2, LANE_2, 4)] {
        let rating = Some(Rating::Up(many));
        fixture.project = fixture.project.apply(&ItemAction::RateTake { id, lane, rating }.into()).unwrap();
    }
    let mut view = view_test::Mounted::sized(view_shell::View::Arrangement, fixture, DESK);
    let plays = view.project().comping(project::lanes::Owner::Track(VOCAL)).active();
    assert_eq!(plays, Some(comping::Choice::Comp(COMP)));
    assert!(view.find("data-stars", "2").is_some() && view.find("data-stars", "4").is_some());
    view.run(TimelineAction::ShowTakesFrom { stars: 3 }.into()).unwrap();
    assert!(view.find("data-stars", "2").is_none() && view.find("data-stars", "4").is_some());
    view.settle();
    drawn("a60-2781-filter-desktop.png", &mut view);
    // The one row left is the second take's; the first, which plays, is over
    // it in the track's own height.
    let shown = view.timeline().view;
    let mut lanes = vec![LANE_1, LANE_2];
    takes::that_show(&view.project(), &shown, VOCAL, &mut lanes);
    assert_eq!(lanes, [LANE_2]);
    let clear = view.middle("data-clear-takes-from", "yes").expect("a way back");
    view.click(clear);
    view.settle();
    assert_eq!(view.timeline().view.takes_from, 0);
    assert!(view.find("data-stars", "2").is_some());
    assert_eq!(
        view.project().comping(project::lanes::Owner::Track(VOCAL)).active(),
        plays,
        "what plays is as it was"
    );
}

/// The arrangement at `size` with a best comp's reasons on the vocal.
fn window(size: (u32, u32)) -> headless_window::Headless {
    #[derive(Clone, PartialEq, Props)]
    struct Sized {
        size: (u32, u32),
    }
    fn app(Sized { size: (width, height) }: Sized) -> Element {
        let play = use_signal(|| 1.5f32);
        let mut song = use_signal(vocal);
        let mut reasons = use_signal(|| Some((VOCAL, chosen())) as Reasons);
        let execute = Callback::new(move |edit: Edit| {
            let mut now = song.write();
            match edit {
                Edit::Project(action) => now.project = now.project.apply(&action).unwrap(),
                Edit::Together(actions) => now.project = now.project.apply_all(&actions).unwrap(),
                Edit::Timeline(action) => now.timeline = now.timeline.apply(&action).unwrap(),
                _ => {}
            }
            Ok(())
        });
        let phone = width < 600;
        rsx! {
            div { style: "width:{width}px;height:{height}px;display:flex;position:relative;",
                ArrangementView {
                    project: song().project,
                    timeline: song().timeline,
                    play_position: play,
                    execute,
                    track_panel_width: if phone { 0. } else { 260. },
                    toolbar: false,
                    rows_for: if phone { crate::tcp::RowsFor::Fingers { arm: false } } else { crate::tcp::RowsFor::Mouse },
                    reasons: ReadSignal::from(reasons),
                    on_reasons_shut: move |()| reasons.set(None),
                }
            }
        }
    }
    let mut window = headless_window::Headless::new(VirtualDom::new_with_props(app, Sized { size }), size, 0.);
    window.frame_cost(0.);
    window.settle(100.);
    window
}

fn chosen() -> Vec<PhraseReason> {
    let marks = |timing, pitch| Marks {
        timing: Some(timing),
        pitch: Some(pitch),
        ..Marks::default()
    };
    vec![
        PhraseReason {
            stretch: Stretch { start: 8., end: 16. },
            take: Take("Take 1".into()),
            why: Why::Best,
            score: 0.91,
            marks: marks(0.94, 0.86),
            next: Some(NextBest {
                take: Take("Take 2".into()),
                score: 0.7,
                marks: marks(0.62, 0.84),
            }),
        },
        PhraseReason {
            stretch: Stretch { start: 16., end: 24. },
            take: Take("Take 2".into()),
            why: Why::OnlyTake,
            score: 0.8,
            marks: marks(0.8, 0.8),
            next: None,
        },
    ]
}

fn press(window: &mut headless_window::Headless, selector: &str) {
    let at = window.middle(selector).unwrap_or_else(|| panic!("nothing is {selector}"));
    window.move_to(at, false, 200.);
    window.down(at, 200.);
    window.up(at, 220.);
    window.settle(300.);
}

#[test]
fn a_phrase_says_why_it_has_its_take_and_the_reasons_can_be_put_away() {
    for (size, name) in [(DESK, "desktop"), (PHONE, "phone")] {
        let mut window = window(size);
        picture(&format!("a60-2783-chips-{name}.png"), &window.pixels());
        press(&mut window, "[data-comp-reason=8]");
        assert!(window.find("[data-comp-reason-card]").is_some());
        picture(&format!("a60-2783-card-{name}.png"), &window.pixels());
        press(&mut window, "[data-comp-reasons-shut]");
        assert!(window.find("[data-comp-reasons]").is_none());
    }
}

#[test]
fn a_finger_on_a_lanes_stars_opens_its_page_and_rates_there() {
    let mut window = window(PHONE);
    picture("a60-2781-stars-phone.png", &window.pixels());
    press(&mut window, "[data-lane-stars=1]");
    picture("a60-2781-page-phone.png", &window.pixels());
    press(&mut window, "[data-rate=5]");
    assert!(window.find("[data-lane-stars=1][data-stars=5]").is_some());
    press(&mut window, "[data-lane-stars=1]");
    press(&mut window, "[data-takes-from=5]");
    assert!(window.find("[data-lane-stars=1]").is_some());
    assert!(window.find("[data-lane-stars=2]").is_none());
}

/// The page a best comp is asked for on, alone at `size`; what it asked.
fn best_comp_page(size: (u32, u32), asked: std::rc::Rc<std::cell::RefCell<Vec<Edit>>>) -> headless_window::Headless {
    #[derive(Clone, Props)]
    struct Page {
        size: (u32, u32),
        asked: std::rc::Rc<std::cell::RefCell<Vec<Edit>>>,
    }
    impl PartialEq for Page {
        fn eq(&self, _: &Self) -> bool {
            true
        }
    }
    fn app(
        Page {
            size: (width, height),
            asked,
        }: Page,
    ) -> Element {
        let finger = width < 600;
        let menu = use_signal(|| {
            Some(crate::arrangement_menu::Menu {
                target: timeline_view_model::tools::Target::BestComp(VOCAL, comping::Listening::default()),
                at: ::tool::Point { x: 60., y: 120. },
                rename: false,
                finger,
            })
        });
        let curve = use_signal(crate::arrangement_menu::CurveMenu::default);
        let asked = use_signal(|| asked);
        let song = use_hook(vocal);
        let rows = if finger {
            crate::tcp::RowsFor::Fingers { arm: false }
        } else {
            crate::tcp::RowsFor::Mouse
        };
        let (width, height) = (width as f32, height as f32);
        rsx! {
            div { style: "width:{width}px;height:{height}px;position:relative;background:#101114;color:#e8e9ec;font-family:Inter;",
                {crate::arrangement_menu::show(menu, curve, rows, (&song.project, &song.timeline), |_, _| Vec::new(),
                    ((0., 0.), (width, height), false), move |edit| asked.peek().borrow_mut().extend(edit))}
            }
        }
    }
    let mut window = headless_window::Headless::new(VirtualDom::new_with_props(app, Page { size, asked }), size, 0.);
    window.frame_cost(0.);
    window.settle(100.);
    window
}

#[test]
fn a_best_comp_is_asked_for_with_what_was_chosen_to_listen_for() {
    use timeline_view_model::editing_ui::EngineAsk;
    for (size, name) in [(DESK, "desktop"), (PHONE, "phone")] {
        let asked = std::rc::Rc::default();
        let mut window = best_comp_page(size, std::rc::Rc::clone(&asked));
        let picks: Vec<String> = ["Timing\u{a0}Off", "Rating\u{a0}Full"]
            .map(|pick| format!("[data-listen={pick}]"))
            .into();
        for pick in &picks {
            press(&mut window, pick);
        }
        picture(&format!("a60-2782-listens-{name}.png"), &window.pixels());
        press(&mut window, "[data-best-comp=make]");
        let asked = asked.borrow();
        let [Edit::Engine(asks)] = asked.as_slice() else {
            panic!("{asked:?}")
        };
        let [EngineAsk::CompAnalysis { group, action }] = asks.as_slice() else {
            panic!("{asks:?}")
        };
        let comping::CompAnalysisAction::ProposeBestComp { listen, .. } = action else {
            panic!("{action:?}")
        };
        assert_eq!(*group, VOCAL);
        let chosen = comping::Listening {
            timing: 0.0,
            rating: 1.0,
            ..comping::Listening::default()
        };
        assert_eq!(*listen, chosen);
    }
}
