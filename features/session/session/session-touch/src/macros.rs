//! The FX page's first side: what a strip's effects come to as macros
//! (`macro-page`'s pages), over [`Touch`].

use dioxus::prelude::*;
use macro_page::{Host, OneMacro};
use mixer::StripId;
use project::ProjectAction;

use crate::Touch;
use crate::effect::{Shown, picture_of};
use crate::frame::FxDepth;
use crate::strip::{Fx, owner, whole};

/// Which side of a strip's effects is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    Macros,
    /// The effects themselves, with the strip's level, pan and sends.
    Effects,
}

/// Goes between the two.
#[component]
pub(crate) fn Sides(side: Signal<Side>) -> Element {
    rsx! {
        div { class: "st-sides",
            for (each, name) in [(Side::Macros, "Macros"), (Side::Effects, "Effects")] {
                button { key: "{name}", "data-touch-side": "{name}", aria_pressed: "{side() == each}", onclick: move |_| side.set(each), "{name}" }
            }
        }
    }
}

/// All of `id`'s macros, or close up the one called `name`.
#[component]
pub(crate) fn MacrosPage(id: StripId, width: f64, name: Option<String>, side: Signal<Side>) -> Element {
    let touch = use_context::<Touch>();
    let fx = use_context::<Fx>();
    let run = use_callback(move |action: ProjectAction| {
        fx.uses();
        touch.run.call(action.into());
    });
    // Beside the cells it has half of it.
    let own = if width >= macro_page::BESIDE {
        (width * 0.48).round()
    } else {
        width
    };
    let mut room = use_signal(|| own);
    if *room.peek() != own {
        room.set(own);
    }
    let faces = try_use_context::<effect_panel::window::Faces>();
    let picture = use_callback(move |(block, band, on_press): macro_page::PictureRequest| {
        let project = touch.project.read();
        let effect = Shown::of(&project, block, touch.effects.parameters)?;
        if crate::face::has_face(faces.as_ref(), Some(&effect)) != Some(false) {
            return Some(rsx! {
                crate::face::BlockPicture { key: "{block.0}", id: block, only: band, on_press }
            });
        }
        picture_of(touch, effect, block, band.map(|band| band as usize), room())
    });
    let works = use_callback(move |id| touch.live.map_or(0.0, |live| live.activity(&touch.project.peek(), id)));
    let title = use_callback(|block: signal::Block| mixer_view_model::inserts::block_name(&block));
    use_context_provider(|| Host {
        project: touch.project,
        run,
        held: touch.held,
        picture: Some(picture),
        title,
        works: name.as_ref().and(touch.live.map(|_| works)),
        on_type: None,
    });
    let shown = use_memo(use_reactive!(|id| whole(&touch.project.read(), id)));
    let Some(strip) = shown() else { return rsx! {} };
    let owner = owner(id);
    // Another song may have a track of this number: a finger lets go of this one's.
    let song = (touch.song)();
    let on_macro = move |name: String| fx.go(FxDepth::Macro(name));
    rsx! {
        div { class: "st-in", "data-touch-whole": "{strip.name}",
            match name {
                None => rsx! {
                    crate::stack::Effects { key: "{song} {id:?}", id, width, side, on_macro }
                },
                Some(name) => {
                    let from = name.clone();
                    rsx! {
                        OneMacro { key: "{song} {id:?} {name}", whose: owner, name, width, on_macro,
                            on_effect: move |block| fx.go(FxDepth::Effect { block, from: Some(from.clone()) }),
                        }
                    }
                }
            }
        }
    }
}
