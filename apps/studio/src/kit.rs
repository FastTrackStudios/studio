//! What a drum kit's window asks of this app: the sounds on this computer,
//! and to be heard while the song stands still or a knob is being turned.
//!
//! None of it is done on the window's thread: a drive may be slow, and the
//! engine keeps whoever strikes a drum waiting while its mix changes.

use std::{
    cell::OnceCell,
    rc::Rc,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender, TryRecvError},
    },
    time::Duration,
};

use dioxus::prelude::try_consume_context;
use sound_layers::{Articulation, Sound};
use sound_layers_view::{Host, KitHost, Later};
use studio_engine::Engine;

use crate::screen::Screen;

/// How often a window looks whether what it asked for is there.
const LOOK: Duration = Duration::from_millis(40);

/// The kit windows' host in this app; without an engine a kit is silent.
pub(crate) fn host(screen: &Screen) -> KitHost {
    let engine = screen.platform.hub.as_ref().map(|hub| Arc::clone(hub.borrow().engine()));
    KitHost(Rc::new(Here {
        engine,
        keys: try_consume_context(),
        asks: OnceCell::new(),
    }))
}

struct Here {
    engine: Option<Arc<Engine>>,
    keys: Option<components::WindowKeys>,
    /// To the thread that asks the engine, started by the first ask; it ends
    /// with this.
    asks: OnceCell<Sender<Ask>>,
}

/// What the engine is asked, in the order it was.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Ask {
    Strike { block: u64, key: u8, velocity: u8 },
    Hear { block: u64, state: String },
}

impl Here {
    fn ask(&self, ask: Ask) {
        let Some(engine) = &self.engine else { return };
        let asks = self.asks.get_or_init(|| {
            let (asks, asked) = mpsc::channel();
            let engine = Arc::clone(engine);
            let started = std::thread::Builder::new()
                .name("drum-kit".into())
                .spawn(move || answer(&engine, &asked));
            if let Err(error) = started {
                tracing::warn!(%error, "drum kit: no thread to play it from");
            }
            asks
        });
        // Its thread couldn't start: said above.
        let _ = asks.send(ask);
    }
}

/// Do what is asked till nobody can ask any more.
fn answer(engine: &Engine, asked: &Receiver<Ask>) {
    while let Ok(first) = asked.recv() {
        for ask in newest(std::iter::once(first).chain(asked.try_iter())) {
            // False where the block has no kit now: it was taken out since.
            match ask {
                Ask::Strike { block, key, velocity } => engine.strike(block, key, velocity),
                Ask::Hear { block, state } => engine.hear_state(block, &state),
            };
        }
    }
}

/// `asks` without the settings another one follows at once: a knob is only
/// heard where it is by now.
fn newest(asks: impl Iterator<Item = Ask>) -> Vec<Ask> {
    let mut kept: Vec<Ask> = Vec::new();
    for ask in asks {
        if let (Some(Ask::Hear { block: before, .. }), Ask::Hear { block, .. }) = (kept.last(), &ask)
            && before == block
        {
            kept.pop();
        }
        kept.push(ask);
    }
    kept
}

/// What `work` finds, on a thread of its own; `otherwise` when that can't
/// tell.
fn apart<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, otherwise: T) -> Later<T> {
    let (tell, told) = mpsc::channel();
    let started = std::thread::Builder::new().name("drum-sounds".into()).spawn(move || {
        // Nobody waits for it when the window was closed.
        let _ = tell.send(work());
    });
    if let Err(error) = started {
        tracing::warn!(%error, "drum kit: no thread to look for sounds with");
    }
    Box::pin(async move {
        loop {
            match told.try_recv() {
                Ok(found) => return found,
                Err(TryRecvError::Empty) => futures_timer::Delay::new(LOOK).await,
                Err(TryRecvError::Disconnected) => return otherwise,
            }
        }
    })
}

impl Host for Here {
    fn sounds(&self) -> Later<Vec<Sound>> {
        apart(studio_assembly::drums::sounds, Vec::new())
    }

    fn articulations(&self, pack: String) -> Later<Result<Vec<Articulation>, String>> {
        let otherwise = Err("This sound couldn't be read.".to_owned());
        apart(move || studio_assembly::drums::articulations(&pack), otherwise)
    }

    fn strike(&self, block: &str, key: u8, velocity: u8) {
        if let Ok(block) = block.parse() {
            self.ask(Ask::Strike { block, key, velocity });
        }
    }

    fn hear(&self, block: &str, state: String) {
        if let Ok(block) = block.parse() {
            self.ask(Ask::Hear { block, state });
        }
    }

    fn give_keys_back(&self) {
        if let Some(components::WindowKeys(home)) = self.keys {
            home.call(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Ask, newest};

    #[test]
    fn only_the_newest_settings_are_heard_and_every_strike() {
        let hear = |block: u64, state: &str| Ask::Hear {
            block,
            state: state.into(),
        };
        let strike = |key: u8| Ask::Strike {
            block: 1,
            key,
            velocity: 100,
        };
        let asked = [
            hear(1, "a"),
            hear(1, "b"),
            strike(36),
            hear(1, "c"),
            hear(2, "d"),
            hear(2, "e"),
            strike(36),
            strike(38),
        ];
        let kept = newest(asked.into_iter());
        assert_eq!(kept, [hear(1, "b"), strike(36), hear(1, "c"), hear(2, "e"), strike(36), strike(38)]);
    }
}
