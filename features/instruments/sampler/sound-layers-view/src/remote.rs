//! Each request for a sound list has a single reader, even with several
//! open kits. Playing and turning need no reply.
use crate::{Host, KitHost, Later};
use home_machine::desk::{Kit, Say, kit_version};
use sound_layers::{Articulation, Sound};
use std::{
    collections::BTreeMap,
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};

type Answer = Result<String, String>;
#[derive(Default)]
struct Waiting {
    next: u64,
    entries: BTreeMap<u64, Option<Answer>>,
}

#[derive(Clone, Default)]
pub struct Replies(Arc<Mutex<Waiting>>);

impl Replies {
    pub fn receive(&self, number: u64, answer: Answer) {
        if let Some(entry) = self.0.lock().unwrap().entries.get_mut(&number) {
            *entry = Some(answer);
        }
    }
    pub fn host(&self, send: impl Fn(Say) -> bool + 'static) -> KitHost {
        KitHost(Rc::new(Remote {
            replies: self.clone(),
            send: Rc::new(send),
        }))
    }
}

struct Pending(Replies, u64);
impl Drop for Pending {
    fn drop(&mut self) {
        self.0.0.lock().unwrap().entries.remove(&self.1);
    }
}

struct Remote {
    replies: Replies,
    send: Rc<dyn Fn(Say) -> bool>,
}

impl Remote {
    fn list<T: serde::de::DeserializeOwned + 'static>(&self, request: Kit) -> Later<Result<T, String>> {
        let number = {
            let mut waiting = self.replies.0.lock().unwrap();
            waiting.next += 1;
            let n = waiting.next;
            waiting.entries.insert(n, None);
            n
        };
        let pending = Pending(self.replies.clone(), number);
        let sent = (self.send)(Say::Kit { number, request });
        Box::pin(async move {
            if !sent {
                return Err("The computer playing this song is disconnected.".into());
            }
            for _ in 0..150 {
                let answer = pending.0.0.lock().unwrap().entries.get_mut(&number).and_then(Option::take);
                if let Some(answer) = answer {
                    return serde_json::from_str(&answer?).map_err(|_| "Could not read the sounds.".into());
                }
                futures_timer::Delay::new(Duration::from_millis(20)).await;
            }
            Err("No reply. Check the connection and update Session on the computer playing the song.".into())
        })
    }
    fn tell(&self, request: Kit) {
        (self.send)(Say::Kit { number: 0, request });
    }
}

impl Host for Remote {
    fn sounds(&self) -> Later<Result<Vec<Sound>, String>> {
        self.list(Kit::Sounds)
    }
    fn articulations(&self, pack: String) -> Later<Result<Vec<Articulation>, String>> {
        self.list(Kit::Articulations(pack))
    }
    fn strike(&self, block: &str, key: u8, velocity: u8, expected: Option<&str>) {
        if let Ok(block) = block.parse() {
            self.tell(Kit::Strike {
                block,
                key,
                velocity,
                expected: expected.map(kit_version),
            });
        }
    }
    fn hear(&self, block: &str, _state: String, action: &sound_layers::Action) {
        if let (Ok(block), Ok(action)) = (block.parse(), serde_json::to_string(action)) {
            self.tell(Kit::Turn { block, action });
        }
    }
    fn release(&self, block: &str) {
        if let Ok(block) = block.parse() {
            self.tell(Kit::Release { block });
        }
    }
    fn give_keys_back(&self) {}
}

use sound_layers::{Action, LayerChange, PartChange};
/// Apply just the live control to the kit on the playing computer. Only
/// the saved edit may swap sources or make structural changes.
pub fn preview(state: &str, action: &str) -> Result<String, String> {
    let action: Action = serde_json::from_str(action).map_err(|error| error.to_string())?;
    match action {
        Action::SetPart {
            change: PartChange::LevelDb(_),
            ..
        }
        | Action::SetLayer {
            change:
                LayerChange::LevelDb(_)
                | LayerChange::Pan(_)
                | LayerChange::StartMs(_)
                | LayerChange::TuneSemitones(_)
                | LayerChange::Strengths(_),
            ..
        } => {}
        _ => return Err("Only a kit control can be previewed.".into()),
    }
    let kit = crate::read(Some(state))?;
    Ok(crate::write(&kit.apply(&action).map_err(|why| why.to_string())?))
}
