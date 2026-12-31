//! Standing by for another computer's show (`standby`): while this one is
//! asked to, a thread of its own hears that one over the show link
//! ([`crate::show_follow`]), keeps the engine on its song, its place and its
//! next move, and says how it's heard. The engine takes over by itself or
//! when it's told to; from then on nobody leads here, and the other one is
//! only listened to, till the show is given back.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use follower::{Follower, SyncStatus};
use standby::{Link, Role};
use studio_engine::Engine;

use crate::show_follow::{Following, TICK, clock, follower_peer, link_pass_of, with_port};

/// How often it's looked whether this computer is asked to stand by.
const LOOK: Duration = Duration::from_millis(100);
/// The other computer unheard for this long is said to be quiet: it's heard
/// four times a second.
const QUIET_MS: f64 = 500.0;
/// How long till a computer that couldn't be dialled is again, ms.
const DIAL_AGAIN_MS: f64 = 2_000.0;
/// How often its songs are compared with those here, and sooner while it
/// hasn't answered, ms.
const COMPARE_MS: f64 = 120_000.0;
const ASK_AGAIN_MS: f64 = 5_000.0;

/// Where the pass of the computer stood by for is kept, once it's typed:
/// `<data>/studio/standby.pass`.
#[must_use]
pub fn pass_file(data_dir: Option<PathBuf>) -> Option<PathBuf> {
    data_dir.map(|data| data.join("studio").join("standby.pass"))
}

/// `typed` kept as the pass of the computer stood by for.
///
/// # Errors
/// It isn't one, or can't be kept: in words for the page.
pub(crate) fn keep_pass(typed: &str) -> Result<(), String> {
    let file = pass_file(crate::library::platform().data_dir).ok_or("There's nowhere to keep the pass")?;
    studio_assembly::keep_lights_pass(typed, &file)
}

/// Whoever `follows` leads, or led till this computer took over.
enum Heard {
    Leads(Box<Following>),
    Led(Follower),
}

/// One standing by, a step at a time.
struct Standing {
    heard: Heard,
    /// The set last compared, and when it was asked.
    asked: Option<(Option<String>, f64)>,
    answered: bool,
}

impl Standing {
    fn by(engine: &Engine, link: Follower) -> Standing {
        Standing {
            heard: Heard::Leads(Box::new(Following::in_step(engine, link))),
            asked: None,
            answered: false,
        }
    }

    /// Nobody is stood by for any more: what plays, plays on.
    fn over(self, engine: &Engine) {
        if let Heard::Leads(following) = self.heard {
            following.let_go(engine);
        }
    }

    /// The other computer heard, and this one kept with it while it leads.
    /// `trouble`: why it isn't joined.
    fn step(mut self, engine: &Arc<Engine>, trouble: Option<String>, now: f64) -> Standing {
        self.heard = match (self.heard, engine.standby_role().0) {
            (Heard::Leads(following), Role::TookOver { .. }) => Heard::Led(following.let_go(engine)),
            (Heard::Led(link), Role::Standby) => Heard::Leads(Box::new(Following::in_step(engine, link))),
            (heard, _) => heard,
        };
        let status = match &mut self.heard {
            Heard::Leads(following) => following.step(engine, now),
            Heard::Led(link) => {
                link.poll(now);
                link.sync(now, None)
            }
        };
        let is_up = matches!(status, SyncStatus::Up { .. });
        let link = match &mut self.heard {
            Heard::Leads(following) => &mut following.link,
            Heard::Led(link) => link,
        };
        let said = match (link.quiet(now), trouble) {
            (None, Some(why)) => Link::Trouble { why },
            (None, None) => Link::Waiting,
            (Some(quiet), _) if quiet >= QUIET_MS || !is_up => Link::Quiet { ms: quiet as u32 },
            _ => Link::Heard {
                behind_ms: behind(engine, link, now),
            },
        };
        if is_up {
            let set = link.followed(now).and_then(|followed| followed.setlist);
            let again = if self.answered { COMPARE_MS } else { ASK_AGAIN_MS };
            let is_known = self.asked.as_ref().is_some_and(|(asked, at)| *asked == set && now - at < again);
            if set.is_some() && !is_known && link.ask_files() {
                self.answered = false;
                self.asked = Some((set, now));
            }
        }
        if let Some(theirs) = link.take_files() {
            self.answered = true;
            let comparing = engine.clone();
            // It reads some of every recording here.
            let work = move || comparing.standby_compares(&theirs);
            if let Err(why) = std::thread::Builder::new().name("standby files".into()).spawn(work) {
                tracing::warn!(%why, "whether the two computers have the same songs isn't known");
            }
        }
        engine.standby_hears(said);
        self
    }
}

/// How far `engine` is behind what `link` follows, ms, both playing one song.
fn behind(engine: &Engine, link: &Follower, now: f64) -> Option<f64> {
    let there = link.followed(now)?;
    let here = engine.heard_now();
    let entry = here.performance.map(|performance| performance.current.0);
    let together = there.playing && here.playing && there.entry == entry;
    together.then_some((there.seconds - here.seconds) * 1_000.0)
}

/// `engine` stands by whenever it's asked to, for as long as the app runs;
/// `pass`: the other computer's, given for this run.
///
/// # Errors
/// There's no thread to do it on.
pub(crate) fn watch(engine: Arc<Engine>, pass: Option<String>) -> Result<(), String> {
    let dial = move |main: &str| {
        let data = crate::library::platform().data_dir;
        let pass = link_pass_of(pass.clone(), pass_file(data.clone()), crate::show_follow::pass_file(data))?;
        studio_assembly::dial_lights(&with_port(main), follower_peer().0, &pass)
    };
    std::thread::Builder::new()
        .name("standby".into())
        .spawn(move || {
            let mut standing = None;
            // Which standing by was last dialled for, and when it failed.
            let mut dialled = (0, None::<f64>);
            // The keep-alive tone, as this computer's settings have it.
            engine.standby();
            loop {
                let (role, turn) = engine.standby_role();
                let now = clock();
                if role == Role::Alone || dialled.0 != turn {
                    if let Some((_, standing)) = standing.take() {
                        Standing::over(standing, &engine);
                    }
                    dialled = (turn, None);
                }
                if role == Role::Alone {
                    std::thread::sleep(LOOK);
                    continue;
                }
                if standing.is_none() && dialled.1.is_none_or(|at| now - at >= DIAL_AGAIN_MS) {
                    let main = engine.standby().settings.main;
                    match dial(&main) {
                        Ok(dial) => {
                            let link = Follower::studio(main, dial.carrier());
                            standing = Some((dial, Standing::by(&engine, link)));
                        }
                        Err(why) => {
                            dialled.1 = Some(now);
                            engine.standby_hears(Link::Trouble { why });
                        }
                    }
                }
                standing = standing.map(|(dial, standing)| {
                    let trouble = dial.trouble();
                    (dial, standing.step(&engine, trouble, now))
                });
                std::thread::sleep(TICK);
            }
        })
        .map(drop)
        .map_err(|why| format!("the thread that stands by: {why}"))
}

#[cfg(test)]
mod tests;
