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

// The same phone can leave one computer and join another without
// rebuilding its window. Resolve the playing machine for each request.
fn away() -> Option<KitHost> {
    let machines = crate::machines::machines().filter(|m| m.is_away())?;
    Some(
        machines
            .kits()
            .unwrap_or_else(|| sound_layers_view::Replies::default().host(|_| false)),
    )
}

impl Host for Here {
    fn sounds(&self) -> Later<Result<Vec<Sound>, String>> {
        if let Some(host) = away() {
            return host.0.sounds();
        }
        apart(|| Ok(studio_assembly::drums::sounds()), Err("Could not list the sounds.".into()))
    }

    fn articulations(&self, pack: String) -> Later<Result<Vec<Articulation>, String>> {
        if let Some(host) = away() {
            return host.0.articulations(pack);
        }
        let otherwise = Err("This sound couldn't be read.".to_owned());
        apart(move || studio_assembly::drums::articulations(&pack), otherwise)
    }

    fn strike(&self, block: &str, key: u8, velocity: u8, expected: Option<&str>) {
        if let Some(host) = away() {
            return host.0.strike(block, key, velocity, expected);
        }
        if let Ok(block) = block.parse() {
            self.ask(Ask::Strike { block, key, velocity });
        }
    }

    fn hear(&self, block: &str, state: String, action: &sound_layers::Action) {
        if let Some(host) = away() {
            return host.0.hear(block, state, action);
        }
        if let Ok(block) = block.parse() {
            self.ask(Ask::Hear { block, state });
        }
    }

    fn release(&self, block: &str) {
        if let Some(host) = away() {
            host.0.release(block);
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

use home_machine::desk::{Kit, KitLine, kit_version};
use sound_layers_view::preview;
use std::sync::Mutex;

pub(crate) fn line(engine: Arc<Engine>) -> Arc<dyn KitLine> {
    Arc::new(Playing {
        engine,
        held: Mutex::default(),
    })
}

struct Playing {
    engine: Arc<Engine>,
    held: Mutex<std::collections::BTreeSet<u64>>,
}

impl Playing {
    fn current(&self, block: u64) -> Result<String, String> {
        use project::Project as _;
        let song = self.engine.project.state();
        song.effects
            .block(block)
            .filter(|(_, _, b)| b.kind.processor().to_string() == "fts:layers")
            .and_then(|(_, _, b)| b.state.clone())
            .ok_or_else(|| "This kit is no longer there.".into())
    }
    fn release(&self, block: u64) {
        if self.held.lock().unwrap().remove(&block)
            && let Ok(state) = self.current(block)
        {
            self.engine.hear_state(block, &state);
        }
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        let held = self.held.lock().unwrap().clone();
        for block in held {
            self.release(block);
        }
    }
}

impl KitLine for Playing {
    fn ask(&self, request: Kit) -> Result<String, String> {
        match request {
            Kit::Sounds => return serde_json::to_string(&studio_assembly::drums::sounds()).map_err(|why| why.to_string()),
            Kit::Articulations(pack) => {
                if !studio_assembly::drums::sounds().iter().any(|sound| sound.pack == pack) {
                    return Err("This sound is no longer available.".into());
                }
                return serde_json::to_string(&studio_assembly::drums::articulations(&pack)?).map_err(|why| why.to_string());
            }
            Kit::Strike {
                block,
                key,
                velocity,
                expected,
            } => {
                let limit = std::time::Instant::now() + Duration::from_secs(1);
                loop {
                    let state = self.current(block)?;
                    if expected.is_none_or(|version| kit_version(&state) == version) {
                        if key <= 127 && (1..=127).contains(&velocity) {
                            self.engine.strike(block, key, velocity);
                        }
                        break;
                    }
                    if std::time::Instant::now() >= limit {
                        return Err("The new sound hasn't arrived.".into());
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
            Kit::Turn { block, action } => {
                let next = preview(&self.current(block)?, &action)?;
                if self.engine.hear_state(block, &next) {
                    self.held.lock().unwrap().insert(block);
                }
            }
            Kit::Release { block } => self.release(block),
        }
        Ok(String::new())
    }
}
