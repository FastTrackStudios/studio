//! The fixture tester as a pane of the window (`fixture test`, the
//! Fixture Test screenset): the rig's fixtures on the left, the 3D stage
//! close on the one picked, and its channels (`launcher_view::FixtureTester`)
//! on the right. Every change holds it above the show on the wire and so on
//! the stage, which hears the same sACN; picking another, or closing the
//! pane, gives it back.

use dioxus::prelude::*;

use crate::screen::Screen;

/// The fixture tester pane.
#[component]
pub fn FixtureTestPanel() -> Element {
    let screen: Screen = use_context();
    let fixtures = crate::launcher::tested_rig(&screen);
    let mut picked = use_signal(|| None::<u32>);
    let chosen = picked()
        .and_then(|chan| fixtures.iter().find(|fixture| fixture.chan == chan).cloned())
        .or_else(|| fixtures.first().cloned());
    let stage = crate::stage_pane::wanted(&screen.project.read());
    let close_up = chosen.as_ref().and_then(fixture_test::TestedFixture::close_up);
    let testing = screen.clone();
    let on_test = move |press: playback::PlaybackAction| testing.run_action(actions::Action::Playback(press));
    let chan = chosen.as_ref().map(|fixture| fixture.chan);
    rsx! {
        div { "data-fixture-test-pane": "", style: "width:100%; height:100%; display:flex; gap:12px; padding:12px; box-sizing:border-box; background:#0b0b0d; color:#ededf0;",
            div { style: "flex:none; width:260px; overflow-y:auto;",
                launcher_view::FixturePicker { fixtures: fixtures.clone(), picked: chan, on_pick: move |chan| picked.set(Some(chan)) }
            }
            div { style: "flex:1 1 0px; min-width:0; position:relative; border-radius:14px; overflow:hidden; background:#000;",
                match (stage, chosen.as_ref()) {
                    (Some((venue, universes)), Some(_)) => rsx! {
                        crate::stage_pane::StageLive { key: "{close_up:?}", instance: "fixture test".to_owned(), venue, universes, close_up }
                    },
                    (None, _) => rsx! { div { style: "padding:12px; font-size:13px; color:#8b8b94;", "No venue paired with this session: the close-up shows a venue's stage. The lights still follow the tester." } },
                    (_, None) => rsx! {},
                }
            }
            div { style: "flex:none; width:380px; overflow-y:auto;",
                if let Some(fixture) = chosen {
                    launcher_view::FixtureTester { key: "{fixture.chan}", fixture, on_test }
                }
            }
        }
    }
}
