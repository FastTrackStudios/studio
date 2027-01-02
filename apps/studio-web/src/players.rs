//! What plays the set, as the Session page's mode switch says
//! (`launcher_view::ModeSwitch`, over launcher-model's [`DeviceMode`]):
//! Control reads along with the clock (or another device's player, with
//! `?follow=`); Synced, Follow and Full hear it through the web audio
//! engine. Switching makes the new player and carries the set over (the
//! song, where it was, playing on if it was); the old engine is let go.
//! `?mode=` picks the first.

#![cfg_attr(
    not(all(feature = "session-pages", feature = "signal-pages")),
    allow(
        dead_code,
        reason = "switching modes and forwarding edits are the Session views', the engine's door Signal's: a page without them uses less"
    )
)]

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use launcher_model::device_mode::DeviceMode;
use project::ProjectAction;
use show_position::{ShowAction, ShowError, ShowPlayer, ShowPosition};

use crate::engine::{EnginePlayer, Rests};
use crate::session_view::Forward;
use crate::show::now_ms;

/// A mode's player, and its engine when it hears.
pub type Made = (Rc<dyn ShowPlayer>, Option<EnginePlayer>);

/// The page's player: the current mode's, switched in place.
pub struct Players {
    current: RefCell<Rc<dyn ShowPlayer>>,
    engine: RefCell<Option<EnginePlayer>>,
    mode: Cell<DeviceMode>,
    /// The page's edits still to come to the store, which each engine reads.
    rests: Rests,
    make: Box<dyn Fn(DeviceMode) -> Made>,
}

impl Players {
    /// Starting in `mode`; `make` makes each mode's player.
    pub fn new(mode: DeviceMode, make: impl Fn(DeviceMode) -> Made + 'static) -> Rc<Players> {
        let rests = Rests::default();
        let (current, engine) = make(mode);
        if let Some(engine) = &engine {
            engine.saves_first(rests.clone());
        }
        Rc::new(Players {
            current: RefCell::new(current),
            engine: RefCell::new(engine),
            mode: Cell::new(mode),
            rests,
            make: Box::new(make),
        })
    }

    pub fn mode(&self) -> DeviceMode {
        self.mode.get()
    }

    /// The engine, when the mode hears.
    pub fn engine(&self) -> Option<EnginePlayer> {
        self.engine.borrow().clone()
    }

    pub fn rests(&self) -> Rests {
        self.rests.clone()
    }

    /// Now in `mode`: a setting changed keeps the player; another mode
    /// makes its own and takes the set over.
    pub fn set_mode(&self, mode: DeviceMode) {
        let was = self.mode.replace(mode);
        if was.mode == mode.mode {
            return;
        }
        let here = self.current.borrow().position();
        let old = self.current.borrow().clone();
        // Another device's show plays on: only this one's way to hear it changes.
        if here.playing && !old.is_remote() {
            let _ = old.act(&ShowAction::Pause);
        }
        if let Some(engine) = self.engine.borrow_mut().take() {
            engine.close();
        }
        let (next, engine) = (self.make)(mode);
        if let Some(engine) = &engine {
            engine.saves_first(self.rests.clone());
        }
        if !next.is_remote() {
            carry(&here, next.as_ref());
        }
        *self.current.borrow_mut() = next;
        *self.engine.borrow_mut() = engine;
    }

    /// Where project edits go besides the page's copy: the engine's, whichever plays.
    pub fn forward(self: &Rc<Players>) -> Forward {
        let players = Rc::downgrade(self);
        Rc::new(move |action: &ProjectAction| {
            if let Some(engine) = players.upgrade().and_then(|players| players.engine()) {
                (engine.forward())(action);
            }
        })
    }
}

/// `next` put where `here` was: its song, its place, the guide, playing on.
fn carry(here: &ShowPosition, next: &dyn ShowPlayer) {
    if let Some(song) = here.song.clone() {
        let _ = next.act(&ShowAction::Cue {
            song,
            seconds: here.at(now_ms()).max(0.0),
        });
        if here.guide {
            let _ = next.act(&ShowAction::Guide { on: true });
        }
        if here.playing {
            let _ = next.act(&ShowAction::Play);
        }
    }
}

impl ShowPlayer for Players {
    fn act(&self, action: &ShowAction) -> Result<(), ShowError> {
        let current = self.current.borrow().clone();
        current.act(action)
    }

    fn position(&self) -> ShowPosition {
        self.current.borrow().position()
    }

    fn renumbered(&self, to: usize) {
        self.current.borrow().renumbered(to);
    }
}

/// The players as a prop: compared by reference.
#[derive(Clone)]
pub struct Door(pub Rc<Players>);

impl PartialEq for Door {
    fn eq(&self, other: &Door) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[cfg(test)]
mod tests {
    use launcher_model::device_mode::Mode;
    use show_position::SongOf;

    use super::*;
    use crate::show::ClockPlayer;

    /// Another device's show, and what it was told.
    #[derive(Default)]
    struct Elsewhere {
        clock: ClockPlayer,
        told: Rc<RefCell<Vec<ShowAction>>>,
    }

    impl ShowPlayer for Elsewhere {
        fn act(&self, action: &ShowAction) -> Result<(), ShowError> {
            self.told.borrow_mut().push(action.clone());
            self.clock.act(action)
        }

        fn position(&self) -> ShowPosition {
            self.clock.position()
        }

        fn is_remote(&self) -> bool {
            true
        }
    }

    /// A phone that controls a show, set to hear it too and back, stopped
    /// the band.
    #[test]
    fn a_device_changing_modes_leaves_the_show_it_controls_playing() {
        let told = Rc::new(RefCell::new(Vec::new()));
        let telling = told.clone();
        let mode = |mode| DeviceMode {
            mode,
            ..DeviceMode::default()
        };
        let players = Players::new(mode(Mode::Control), move |mode| {
            let player: Rc<dyn ShowPlayer> = if mode.mode == Mode::Control {
                Rc::new(Elsewhere {
                    told: telling.clone(),
                    ..Elsewhere::default()
                })
            } else {
                Rc::new(ClockPlayer::default())
            };
            (player, None)
        });
        let song = SongOf {
            setlist: "s".into(),
            song: 1,
        };
        players.act(&ShowAction::PlayFrom { song, seconds: 30.0 }).unwrap();
        told.borrow_mut().clear();
        players.set_mode(mode(Mode::Follow));
        assert!(players.position().playing, "heard here from where it is");
        players.set_mode(mode(Mode::Control));
        assert!(told.borrow().is_empty(), "{:?}", told.borrow());
    }

    #[test]
    fn switching_modes_carries_the_set_over_and_settings_keep_the_player() {
        let made = Rc::new(Cell::new(0));
        let counting = made.clone();
        let players = Players::new(
            DeviceMode {
                mode: Mode::Control,
                ..DeviceMode::default()
            },
            move |_| {
                counting.set(counting.get() + 1);
                (Rc::new(ClockPlayer::default()) as Rc<dyn ShowPlayer>, None)
            },
        );
        let song = SongOf {
            setlist: "s".into(),
            song: 1,
        };
        players
            .act(&ShowAction::Cue {
                song: song.clone(),
                seconds: 30.0,
            })
            .unwrap();
        players.act(&ShowAction::Guide { on: true }).unwrap();
        players.set_mode(DeviceMode {
            mode: Mode::Full,
            ..DeviceMode::default()
        });
        assert_eq!(made.get(), 2, "a new mode, a new player");
        let now = players.position();
        assert_eq!(
            (now.song, now.seconds.round(), now.guide, now.playing),
            (Some(song), 30.0, true, false)
        );
        players.set_mode(DeviceMode {
            mode: Mode::Full,
            reference: true,
            ..DeviceMode::default()
        });
        assert_eq!(made.get(), 2, "a setting keeps the player");
        assert!(players.mode().reference);
    }
}
