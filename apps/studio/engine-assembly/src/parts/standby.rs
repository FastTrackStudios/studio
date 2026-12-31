//! Standing by for the computer a show runs on: whose turn it is
//! ([`standby`]), and what that means here. While Main has the show nothing
//! of the song leaves for the gear (its MIDI, its clock, the lights'
//! universes); taking over, it does from the next block, the synths put on
//! the song's patches first.
//!
//! Hearing Main, and playing where it plays, is the app's (`show_follow`):
//! it says how Main is heard ([`Engine::standby_hears`]).

use crate::*;

use std::sync::atomic::{AtomicU16, Ordering};

use ::standby::{Files, Link, Role, Standby, StandbyAction, StandbyError};
use show_follow::SetFiles;

#[derive(Default)]
pub(crate) struct StandbyHere {
    now: Mutex<Standby>,
    /// The output the keep-alive tone is on, from 1; 0: none.
    tone: Arc<AtomicU16>,
}

impl StandbyHere {
    pub(crate) fn over(tone: Arc<AtomicU16>) -> StandbyHere {
        StandbyHere {
            now: Mutex::default(),
            tone,
        }
    }

    fn now(&self) -> std::sync::MutexGuard<'_, Standby> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The keep-alive tone, in the audio callback: it stops when that does,
/// whatever the reason, and a switcher that listens for it goes to the
/// other computer.
pub(crate) struct Tone {
    pub(crate) output: Arc<AtomicU16>,
    /// How far round it is, 0 to 1.
    pub(crate) turn: f64,
    pub(crate) rate: f64,
}

impl Tone {
    /// The tone alone on its output, for this block. Never allocates, locks
    /// or waits.
    pub(crate) fn block(&mut self, out: &mut AudioBuffer, frames: usize) {
        let output = usize::from(self.output.load(Ordering::Relaxed));
        if output == 0 || output > out.channels() {
            return;
        }
        let level = 10_f64.powf(::standby::TONE_DB / 20.0);
        for sample in &mut out.channel_mut(output - 1)[..frames] {
            *sample = (level * (self.turn * std::f64::consts::TAU).sin()) as f32;
            self.turn = (self.turn + ::standby::TONE_HZ / self.rate).fract();
        }
    }
}

impl Engine {
    pub(crate) fn run_standby(&self, action: &actions::Action) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::{Action, read::ReadAction};
        match action {
            Action::Standby(action) => self.do_standby(action).map(|()| None).map_err(actions::Refusal::Standby),
            Action::Read(ReadAction::GetStandby) => {
                let now = serde_json::to_value(self.standby());
                Ok(Some(now.expect("our own values serialize")))
            }
            _ => unreachable!("routed here by `run`"),
        }
    }

    /// Whose turn it is here, and what's known of the other computer.
    pub fn standby(&self) -> Standby {
        let settings = self.device_settings().standby;
        let mut now = self.standby.now();
        now.settings = settings;
        self.standby.tone.store(now.tone().unwrap_or(0), Ordering::Relaxed);
        now.clone()
    }

    /// Whose turn it is here, and which standing by this is
    /// ([`Standby::turn`]): asked many times a second.
    pub fn standby_role(&self) -> (Role, u32) {
        let now = self.standby.now();
        (now.role, now.turn)
    }

    /// `action`, by a person or a script.
    ///
    /// # Errors
    /// It isn't done now: why.
    pub fn do_standby(&self, action: &StandbyAction) -> Result<(), StandbyError> {
        // As they are in their file.
        let was = self.standby();
        let next = was.apply(action, self.heard_now().playing)?;
        if next.settings != was.settings
            && let Err(why) = self.change_settings(device_settings::DeviceAction::Standby(next.settings.clone()))
        {
            tracing::warn!(%why, "how this computer stands by isn't kept");
        }
        self.stands(was.is_held(), next);
        Ok(())
    }

    /// Main is heard as `link` says, by whoever listens to it. Whether this
    /// computer took the show over for that.
    pub fn standby_hears(&self, link: Link) -> bool {
        let (role, turn) = self.standby_role();
        if role == Role::Alone {
            return false;
        }
        let was = if matches!(link, Link::Quiet { .. }) {
            self.standby()
        } else {
            self.standby.now().clone()
        };
        let next = was.hears(link);
        let took_over = next.role != was.role;
        {
            let mut now = self.standby.now();
            // Somebody's press since then stands.
            if (now.role, now.turn) != (role, turn) {
                return false;
            }
            now.link = next.link.clone();
        }
        if took_over {
            tracing::warn!(role = ?next.role, "the computer with the show went quiet: it's played from here now");
            self.say_in_log(show_log::Kind::Action {
                name: "standby.take_over".into(),
                by: "nobody: the other computer went quiet".into(),
                refused: None,
            });
            self.stands(was.is_held(), next);
        }
        took_over
    }

    fn stands(&self, was_held: bool, next: Standby) {
        let held = next.is_held();
        self.standby.tone.store(next.tone().unwrap_or(0), Ordering::Relaxed);
        *self.standby.now() = next;
        if held == was_held {
            return;
        }
        self.dmx.hold(held);
        self.hold_midi();
        if !held {
            self.patches_now();
            self.mix.lock().unwrap_or_else(PoisonError::into_inner).lead.start_again();
        }
    }

    /// The MIDI ports, held or not as whose turn it is says.
    pub(crate) fn hold_midi(&self) {
        let held = self.standby.now().is_held();
        if let Some(ports) = self.midi_ports() {
            ports.hold(held);
        }
    }

    /// `queued`, the move Main has coming within its song, made here too.
    ///
    /// # Errors
    /// It couldn't be.
    pub fn mirror_move(&self, queued: Option<setlist::QueuedMove>) -> Result<(), setlist::PerformError> {
        self.set().map_or(Ok(()), |set| set.performer.mirror(queued))
    }

    /// What the songs of the set open are made of, and what each is called.
    fn songs_made_of(&self) -> Option<(SetFiles, BTreeMap<u64, String>)> {
        let set = self.resolved_setlist(None, "standby").ok()?;
        let mut titles = BTreeMap::new();
        let mut songs = Vec::new();
        for (entry, availability) in set.setlist.entries.iter().zip(&set.availability) {
            let setlist::Piece::Song { song, title, .. } = &entry.piece else {
                continue;
            };
            titles.insert(entry.id.0, if title.is_empty() { song.0.clone() } else { title.clone() });
            let made = match availability {
                setlist::Availability::Here { folder, .. } => package_files::made_of(&session_history::song_file(Path::new(folder))).ok(),
                _ => None,
            };
            songs.push((entry.id.0, made));
        }
        let setlist = set.setlist.id.0;
        Some((SetFiles { setlist, songs }, titles))
    }

    /// What the songs of the set open are made of, for the computer that
    /// stands by for this one. It reads some of every recording: never on a
    /// thread that keeps time.
    pub fn set_files(&self) -> Option<SetFiles> {
        self.songs_made_of().map(|(files, _)| files)
    }

    /// Main's songs are made of `theirs`: whether those here are the same.
    /// As slow as [`set_files`](Self::set_files).
    pub fn standby_compares(&self, theirs: &SetFiles) {
        let turn = self.standby_role().1;
        let files = match self.songs_made_of() {
            Some((ours, titles)) if ours.setlist == theirs.setlist => {
                let named = |entry: u64| titles.get(&entry).cloned().unwrap_or_else(|| format!("Song {entry}"));
                let songs: Vec<_> = theirs.unlike(&ours).into_iter().map(named).collect();
                if songs.is_empty() { Files::Same } else { Files::Differ { songs } }
            }
            _ => Files::Unknown,
        };
        let mut now = self.standby.now();
        if now.turn == turn {
            now.files = files;
        }
    }
}
