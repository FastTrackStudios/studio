//! Who else is in the song, each to follow, and everyone brought here.

use dioxus::prelude::*;
use session::{PersonId, claims::Target};
use session_people::{Here, Other};

/// What a person asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Go {
    /// Look where they look; none: no longer.
    Follow(Option<PersonId>),
    /// Everyone looks where this person does.
    Gather,
    /// What they hold is anyone's again.
    End(PersonId, Target),
}

/// The others, a row each. Nothing while this person is alone.
#[component]
pub fn People(here: Here, on: EventHandler<Go>) -> Element {
    if here.others.is_empty() {
        return rsx! {};
    }
    rsx! {
        style { {crate::computers::STYLE} }
        div { class: "ew-people", "data-people": "", role: "group", aria_label: "Who else is here",
            for other in here.others.clone() {
                Row { key: "{other.id.0}", other, on }
            }
            if here.may_gather {
                button { class: "ew-do", "data-gather": "", title: "Everyone sees the part of the song you're looking at",
                    onclick: move |_| on.call(Go::Gather), "Bring everyone here"
                }
            }
        }
    }
}

#[component]
fn Row(other: Other, on: EventHandler<Go>) -> Element {
    let Other { id, followed, .. } = other;
    rsx! {
        div { class: "ew-line", "data-person": "{id.0}",
            span { class: "ew-dot", style: "background:hsl({other.hue} 70% 60%);" }
            span { class: "ew-mid",
                span { class: "ew-name", "{other.name}" }
                if let Some(claim) = other.claim {
                    span { class: "ew-says", "data-claim": "", "{sentence(claim.doing)}" }
                } else if other.follows_me {
                    span { class: "ew-says", "Follows you" }
                }
            }
            if let Some(claim) = other.claim.filter(|claim| claim.may_end) {
                button { class: "ew-do", "data-end-claim": "", title: "Let others change it again",
                    onclick: move |_| on.call(Go::End(id, claim.what)), "End"
                }
            }
            button { class: if followed { "ew-do on" } else { "ew-do" }, "data-follow": "", aria_pressed: followed, disabled: !followed && !other.looks,
                title: "See the part of the song they're looking at, until you scroll",
                onclick: move |_| on.call(Go::Follow((!followed).then_some(id))),
                if followed { "Following" } else { "Follow" }
            }
        }
    }
}

/// `is changing the tempo` on a line of its own.
fn sentence(doing: &str) -> String {
    let mut letters = doing.chars();
    letters
        .next()
        .map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}
