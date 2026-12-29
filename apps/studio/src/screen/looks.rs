//! How this window looks with its song, and looking as it was left
//! (`crate::kept_view` says when).

use std::rc::Rc;

use dock::host::Dock;
use dock_model::dockspace::{Dockspace, Float, FloatId, InstanceId, Panel, Rect};
use dock_model::screenset::FormClass;
use song_view::{ByHand, Panels, SongView};

use super::{
    EFFECT, EFFECT_MADE, EffectPlace, EffectWindow, OpenedOver, SHELL_TOP_BAR, STATUS_LINE, Screen, Viewport, WindowSize, catalog,
    fit_effect, holds, own_size,
};
use crate::keys::zoom::Framed;
use dioxus::prelude::*;

/// Whether the screen `name` shows a song being worked on: its arrangement
/// or its mixer, and no stage beside it.
fn shows_a_song(name: &str) -> bool {
    holds(name).is_some_and(|holds| matches!(holds.centre, "arrangement" | "mixer") && holds.beside.is_none())
}

/// Panels put back, and how they fitted the window as wide as it was then: a
/// window opens small and is made big a moment later.
pub(super) struct Fitted {
    left: Rc<Panels>,
    layout: Dockspace,
    pinned: Vec<u64>,
    size: (f32, f32),
}

/// The panels in `layout` that are an effect's window, each with its effect.
fn effects_in(layout: &Dockspace) -> Vec<(InstanceId, u64)> {
    let effects = layout.panels.iter().filter(|panel| panel.kind.as_str() == EFFECT);
    effects.filter_map(|panel| Some((panel.id, panel.state.parse().ok()?))).collect()
}

/// The floating window `panel` is in.
fn float_of(layout: &mut Dockspace, panel: InstanceId) -> Option<&mut Float> {
    let holds_it = |float: &&mut Float| float.root.stacks().iter().any(|stack| stack.tabs.contains(&panel));
    layout.floats.iter_mut().find(holds_it)
}

impl Screen {
    /// Whether the song shown is one of a set's.
    pub(crate) fn in_a_set(&self) -> bool {
        self.set.peek().current.is_some()
    }

    /// Whether the song shown has no tracks: nothing done in it, or not
    /// here yet.
    pub(crate) fn is_empty(&self) -> bool {
        self.project.peek().tracks.is_empty()
    }

    /// Whether a hand moved the arrangement from the whole song's fit.
    pub(crate) fn left_by_hand(&self) -> bool {
        self.song_views.borrow().by_hand()
    }

    /// The desk screen `name` as this app makes it.
    pub(crate) fn made(&self, name: &str) -> Option<Dockspace> {
        let dock = self.dock.get()?;
        let (sets, class) = (dock.sets.peek(), *dock.class.peek());
        let set = sets.sets.iter().find(|set| set.name == name)?;
        set.for_class(class).cloned()
    }

    /// `look` at the screen shown, its layout and the effects pinned; none
    /// when it isn't the song's, or no desk's.
    pub(crate) fn with_layout<R>(&self, look: impl FnOnce(&str, &Dockspace, &[u64]) -> R) -> Option<R> {
        let dock = self.dock.get()?;
        let (sets, class) = (dock.sets.peek(), *dock.class.peek());
        let set = sets.active_set().filter(|set| shows_a_song(&set.name))?;
        let desk = matches!(class, FormClass::Desk | FormClass::Wide);
        let layout = sets.shown(class).filter(|_| desk)?;
        Some(look(&set.name, layout, &self.pinned_effects.peek()))
    }

    /// Look as `view` says, its arrangement put back already
    /// ([`Studio::arrange_as`](crate::studio::Studio::arrange_as)): not
    /// yet (`false`) while the panels aren't built.
    pub(crate) fn look_as(&self, view: &SongView) -> bool {
        let Some(dock) = self.dock.get() else { return false };
        let arranged = &view.arrangement;
        self.song_views.borrow_mut().put_back(arranged.across.map(|across| Framed {
            zoom: across.zoom,
            scroll: across.scroll,
            top: arranged.top,
            rows: arranged.rows,
        }));
        if let Some(panels) = &view.panels {
            self.put_panels(dock, panels);
        }
        self.redraw();
        true
    }

    fn put_panels(&self, dock: Dock, panels: &Panels) {
        let shown = self.with_layout(|name, _, _| name.to_owned());
        // Elsewhere (Home, the stage): whoever is there stays there.
        let (Some(shown), true) = (shown, shows_a_song(&panels.screen)) else {
            return;
        };
        // A window started on a screen of its own shows that one.
        if shown != panels.screen && self.platform.screenset != crate::launcher::PROJECT {
            return;
        }
        let project = self.platform.studio.borrow().project();
        let own_window = |block: u64| {
            let block = project.effects.block(block).map(|(_, _, block)| block.kind.processor().format);
            block == Some(plugin_host::Format::BuiltIn)
        };
        let catalog = catalog();
        let keeps = |panel: &Panel| match panel.kind.as_str() {
            EFFECT => panel.state.parse().is_ok_and(own_window),
            kind => catalog.get(kind).is_some(),
        };
        let Some(made) = self.made(&panels.screen) else { return };
        let Some(mut layout) = panels.layout(&made, keeps, self.size.get()) else {
            return;
        };
        if shown != panels.screen {
            crate::launcher::recall(self, &panels.screen);
        }
        let (mut places, mut windows) = (self.effect_places.borrow_mut(), self.effect_windows.borrow_mut());
        for (panel, block) in effects_in(&layout) {
            let Some(float) = float_of(&mut layout, panel) else { continue };
            let by_hand = |which: fn(&ByHand) -> &Vec<u64>| panels.by_hand.as_ref().is_none_or(|did| which(did).contains(&block));
            let place = by_hand(|did| &did.placed).then(|| EffectPlace {
                at: float.bounds,
                is_sized: by_hand(|did| &did.sized),
            });
            let kind = project.effects.block(block).map(|(_, _, block)| &block.kind);
            let over = OpenedOver {
                made: Rect {
                    x: float.bounds.x,
                    y: float.bounds.y,
                    ..EFFECT_MADE
                },
                window: self.main_window(),
                // It was no wider, beside its strip: one of a size of its
                // own says nothing of that.
                room: kind.and_then(own_size).is_none().then_some(float.bounds.w),
            };
            let mut window = EffectWindow::opened(over, place, kind);
            window.applied = fit_effect(window.applied, self.size.get());
            (window.desired.x, window.desired.y) = (window.applied.x, window.applied.y);
            float.bounds = window.applied;
            if let Some(place) = place {
                places.insert(block, place);
            }
            windows.insert(panel, window);
        }
        drop((places, windows));
        let mut pinned = self.pinned_effects;
        let stay: Vec<u64> = panels.pinned.iter().copied().filter(|block| own_window(*block)).collect();
        *self.fitted.borrow_mut() = Some(Fitted {
            left: Rc::new(panels.clone()),
            layout: layout.clone(),
            pinned: stay.clone(),
            size: self.size.get(),
        });
        pinned.set(stay);
        dock.edit(|space| *space = layout);
    }

    /// The panels as they were left, while they are what's shown: fitted
    /// again when the window has another size. None once somebody moved
    /// one, whose panels they are then.
    pub(crate) fn fit_again(&self) -> Option<Rc<Panels>> {
        let (left, size) = {
            let fitted = self.fitted.borrow();
            let fitted = fitted.as_ref()?;
            let is_as_put = |name: &str, layout: &Dockspace, pinned: &[u64]| {
                name == fitted.left.screen && *layout == fitted.layout && pinned == fitted.pinned
            };
            // Elsewhere (Home): they are there still.
            let is_as_put = self.with_layout(is_as_put).unwrap_or(true);
            (is_as_put.then(|| fitted.left.clone()), fitted.size)
        };
        if left.is_none() {
            self.leave_panels();
        } else if size != self.size.get()
            && let (Some(dock), Some(left)) = (self.dock.get(), &left)
        {
            self.put_panels(dock, left);
        }
        left
    }

    /// An effect's window fitted itself, from `was` to `now`: what was put
    /// back is still as it was left.
    pub(super) fn fitted_itself(&self, window: FloatId, was: Rect, now: Rect) {
        let mut fitted = self.fitted.borrow_mut();
        let floats = fitted.iter_mut().flat_map(|fitted| &mut fitted.layout.floats);
        for float in floats.filter(|float| float.id == window && float.bounds == was) {
            float.bounds = now;
        }
    }

    /// `layout` is shown again as it was a while ago: its effects' windows
    /// have been elsewhere since, and no hand put them back.
    pub(super) fn shown_again(&self, layout: &Dockspace) {
        let mut windows = self.effect_windows.borrow_mut();
        for float in &layout.floats {
            for panel in float.root.stacks().iter().flat_map(|stack| &stack.tabs) {
                if let Some(window) = windows.get_mut(panel) {
                    window.applied = float.bounds;
                }
            }
        }
    }

    /// What a hand did to the effects' windows in `layout`.
    pub(crate) fn by_hand(&self, layout: &Dockspace) -> ByHand {
        let places = self.effect_places.borrow();
        let mut by_hand = ByHand::default();
        for (_, block) in effects_in(layout) {
            if let Some(place) = places.get(&block) {
                by_hand.placed.push(block);
                if place.is_sized {
                    by_hand.sized.push(block);
                }
            }
        }
        by_hand
    }

    /// The panels shown are nobody's from before: another song's window.
    pub(crate) fn leave_panels(&self) {
        *self.fitted.borrow_mut() = None;
    }

    /// The window's body is this big, px.
    pub(crate) fn measured(&self, size: (f32, f32)) {
        self.size.set(size);
    }
}

/// The window's body measured, for a layout put back to fit in: again as
/// the window is resized, and nothing is drawn again for it.
pub(super) fn use_measured(screen: &Screen) {
    let viewport: Option<Viewport> = try_use_context();
    let given: Option<WindowSize> = try_use_context();
    let body = move |(width, height): (f64, f64)| (width as f32, (height as f32 - SHELL_TOP_BAR - STATUS_LINE).max(0.0));
    let first = screen.clone();
    use_hook(move || match (viewport, given) {
        (Some(Viewport(size)), _) => first.measured(body(*size.peek())),
        (None, Some(WindowSize(width, height))) => first.measured((width as f32, (height as f32 - STATUS_LINE).max(0.0))),
        (None, None) => {}
    });
    let resized = screen.clone();
    use_effect(move || {
        if let Some(Viewport(size)) = viewport {
            resized.measured(body(size()));
        }
    });
}
