//! Who else is in the song, in this window: each to follow, and everyone
//! brought here ([`elsewhere_view::People`]).

use std::time::Duration;

use dioxus::prelude::*;
use elsewhere_view::{Go, People};
use session::SessionAction;
use session_people::Here;

use crate::screen::Screen;

/// The list, looked at four times a second. Nothing while this person is
/// alone.
#[component]
pub(crate) fn PeopleHere() -> Element {
    let screen: Screen = use_context();
    let look = {
        let studio = screen.studio().clone();
        move || {
            let studio = studio.borrow();
            session_people::here(&studio.session(), studio.who().author.person)
        }
    };
    let mut here = use_signal(&look);
    use_future({
        let look = look.clone();
        move || {
            let look = look.clone();
            async move {
                loop {
                    futures_timer::Delay::new(Duration::from_millis(250)).await;
                    let now: Here = look();
                    if *here.peek() != now {
                        here.set(now);
                    }
                }
            }
        }
    });
    let on = use_callback(move |go: Go| {
        let action = match go {
            Go::Follow(whom) => SessionAction::Follow { whom },
            Go::Gather => SessionAction::Gather,
            Go::End(person, what) => SessionAction::BreakClaim { person, what },
        };
        screen.run_action(action.into());
        here.set(look());
    });
    rsx! { People { here: here(), on } }
}
