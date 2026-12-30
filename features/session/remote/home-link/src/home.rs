//! Home's end of a desk's line.

use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use home_machine::{
    desk::{Answer, Ask, House, MOST_ASKED, News, Open, Peaks, Say, hear_said, told},
    effects::MOST_LOOKED_AT,
    machines::Rights,
};
use iroh::{
    EndpointId,
    endpoint::{Connection, RecvStream, SendStream},
};
use mixer::Levels;
use n0_future::{
    task,
    time::{self, Instant, MissedTickBehavior},
};
use tokio::sync::{Semaphore, mpsc, watch};
use track::TrackId;

use crate::{DONE, NOT_LET_IN, PATIENCE, frame};

/// What the device with this key may do.
pub type May = Arc<dyn Fn(EndpointId) -> Rights + Send + Sync>;
/// Told what the device with this key says it's called, once a line. It may
/// take its time.
pub type Called = Arc<dyn Fn(EndpointId, &str) + Send + Sync>;

/// How often the desk is told how the transport and the meters are.
const TELLS: Duration = Duration::from_millis(40);
/// And how often even when nothing has changed: a clock drifts.
const ANYWAY: Duration = Duration::from_secs(1);
/// Asks answered at once, for one desk.
const AT_ONCE: usize = 4;
/// The longest a name is, in bytes.
const MOST_NAME: usize = 1024;

/// Answers every desk. Clone it to share it.
#[derive(Clone)]
pub struct Home {
    house: Arc<dyn House>,
    may: May,
    called: Called,
    /// Asks whose answer hasn't got there yet.
    under_way: watch::Sender<usize>,
}

/// One of them.
struct UnderWay(watch::Sender<usize>);

impl UnderWay {
    fn begins(count: &watch::Sender<usize>) -> UnderWay {
        count.send_modify(|asks| *asks += 1);
        UnderWay(count.clone())
    }
}

impl Drop for UnderWay {
    fn drop(&mut self) {
        self.0.send_modify(|asks| *asks -= 1);
    }
}

impl Home {
    #[must_use]
    pub fn new(house: Arc<dyn House>, may: May, called: Called) -> Home {
        Home {
            house,
            may,
            called,
            under_way: watch::Sender::new(0),
        }
    }

    /// Until every answer has got there: a line that's closed sooner takes
    /// the last ones with it.
    pub async fn answered_all(&self) {
        // `self` has the sender, so it's never gone.
        _ = self.under_way.subscribe().wait_for(|asks| *asks == 0).await;
    }

    /// See to `connection`, which asked for [`crate::DESK`], until it ends.
    /// False when the device isn't let in.
    pub async fn answer(&self, connection: Connection) -> bool {
        let who = connection.remote_id();
        if !(self.may)(who).listen {
            connection.close(NOT_LET_IN.into(), b"not let in");
            return false;
        }
        if let Ok(Ok((sending, receiving))) = time::timeout(PATIENCE, connection.accept_bi()).await {
            let done = AtomicU32::new(0);
            let mut touched = false;
            let (refused, refusals) = mpsc::unbounded_channel();
            tokio::select! {
                () = self.tell(sending, &done, refusals) => {}
                () = self.hear(who, receiving, &done, &refused, &mut touched) => {}
                () = self.asked(who, &connection) => {}
                () = self.named(who, &connection) => {}
            }
            // Closing a library refresh must not release a fader held on another line.
            if touched {
                self.house.hands_off();
            }
        }
        connection.close(DONE.into(), b"");
        true
    }

    /// The desk's moves, one after the other as they were made.
    async fn hear(
        &self,
        who: EndpointId,
        mut receiving: RecvStream,
        done: &AtomicU32,
        refused: &mpsc::UnboundedSender<News>,
        touched: &mut bool,
    ) {
        let kits = self.house.kits();
        while let Some(bytes) = frame::read(&mut receiving, MOST_ASKED).await {
            // The first message only opens the stream.
            if bytes.is_empty() {
                continue;
            }
            // A word from after an update there: the ones known are done.
            let Ok(say) = hear_said::<Say>(&bytes) else { continue };
            let may = (self.may)(who).edit;
            *touched |= may && matches!(say, Say::Hand { .. });
            let house = Arc::clone(&self.house);
            let to_caller = refused.clone();
            let kits = kits.clone();
            let said = tokio::task::spawn_blocking(move || match say {
                Say::Kit { number, request } => {
                    let answer = if !may {
                        Err("This device may only listen.".into())
                    } else if let Some(line) = kits {
                        line.ask(request)
                    } else {
                        Err("Update Session on the computer playing the song.".into())
                    };
                    if number != 0 {
                        let _ = to_caller.send(News::Kit { number, answer });
                    }
                    None
                }
                Say::Review { project, title, consent } => {
                    if may {
                        let report = house.review(&who.to_string(), project, title, consent);
                        let _ = to_caller.send(News::Review { project, report });
                    }
                    None
                }
                Say::Move { number, action } => {
                    let made = if may {
                        house.make_move(action).map_err(|why| why.to_string())
                    } else {
                        Err("this computer may only listen".into())
                    };
                    Some((number, made))
                }
                Say::MeasureAfresh => {
                    house.measure_afresh();
                    None
                }
                Say::Save => {
                    if may {
                        house.save();
                    }
                    None
                }
                Say::Hand { on, does } => {
                    if may {
                        house.hand(on, does);
                    }
                    None
                }
            });
            match said.await {
                Ok(Some((number, Ok(())))) => done.store(number, Ordering::Release),
                Ok(Some((number, Err(why)))) => {
                    // The other end of it is in the same `select!`.
                    let _: Result<(), _> = refused.send(News::Refused { number, why });
                }
                Ok(None) => {}
                Err(_) => return,
            }
        }
    }

    /// Its name, which may not be the one it was paired by. The line goes on
    /// without one: a device from before this says none.
    async fn named(&self, who: EndpointId, connection: &Connection) {
        if let Ok(mut receiving) = connection.accept_uni().await
            && let Some(name) = frame::read(&mut receiving, MOST_NAME).await
            && let Ok(name) = String::from_utf8(name)
        {
            let called = Arc::clone(&self.called);
            tokio::task::spawn_blocking(move || called(who, &name));
        }
        std::future::pending::<()>().await;
    }

    async fn asked(&self, who: EndpointId, connection: &Connection) {
        let room = Arc::new(Semaphore::new(AT_ONCE));
        while let Ok((mut sending, mut receiving)) = connection.accept_bi().await {
            let Ok(place) = Arc::clone(&room).acquire_owned().await else {
                return;
            };
            let home = self.clone();
            let under_way = UnderWay::begins(&self.under_way);
            task::spawn(async move {
                let _under_way = under_way;
                let ask = time::timeout(PATIENCE, frame::read(&mut receiving, MOST_ASKED)).await;
                let Some(ask) = ask.ok().flatten().and_then(|bytes| hear_said::<Ask>(&bytes).ok()) else {
                    return;
                };
                let answer = tokio::task::spawn_blocking(move || told(&home.answered(who, ask))).await;
                if let Ok(answer) = answer {
                    frame::write(&mut sending, &answer).await;
                    drop(place);
                    if sending.finish().is_ok() {
                        // Until it's there, or nobody is.
                        _ = time::timeout(PATIENCE, sending.stopped()).await;
                    }
                }
            });
        }
    }

    fn answered(&self, who: EndpointId, ask: Ask) -> Answer {
        let may = (self.may)(who);
        match ask {
            _ if !may.edit => Answer::Refused("this computer may only listen".into()),
            Ask::Library => Answer::Library(self.house.library().into_iter().map(Into::into).collect()),
            Ask::Folders => Answer::Folders(self.house.library()),
            Ask::Projects => Answer::Projects(self.house.projects()),
            Ask::Open { project, copy } => match self.house.open(project, copy) {
                Ok(open) => Answer::Opened(open),
                Err(why) => Answer::Refused(why),
            },
            Ask::New { name, bpm } => match self.house.new_song(&name, bpm) {
                Ok(open) => Answer::Opened(open),
                Err(why) => Answer::Refused(why),
            },
            Ask::Peaks { media, fine } => Answer::Peaks(self.house.peaks(&media, fine).map(|peaks| Peaks::of(&peaks, fine))),
            Ask::Effects { slots } => Answer::Effects(self.house.effects(&slots[..slots.len().min(MOST_LOOKED_AT)])),
        }
    }

    /// How things are, as they change.
    async fn tell(&self, mut sending: SendStream, done: &AtomicU32, mut refusals: mpsc::UnboundedReceiver<News>) {
        let mut look = time::interval(TELLS);
        look.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut before = Before::default();
        loop {
            look.tick().await;
            let anyway = before.at.is_none_or(|at| at.elapsed() >= ANYWAY);
            if anyway {
                before.at = Some(Instant::now());
            }
            let mut news: Vec<News> = std::iter::from_fn(|| refusals.try_recv().ok()).collect();
            // Read before the transport is: what's told as done is in it.
            let done = done.load(Ordering::Acquire);
            let (clock, state) = self.house.transport();
            if before.transport != Some((done, state)) || anyway {
                before.transport = Some((done, state));
                news.push(News::Transport { clock, done, state });
            }
            let open = self.house.open_now();
            if before.open.as_ref() != Some(&open) {
                before.open = Some(open.clone());
                news.push(News::Open(open));
            }
            news.extend(before.levels(self.house.levels(), anyway));
            for news in news {
                if !frame::write(&mut sending, &told(&news)).await {
                    return;
                }
            }
        }
    }
}

/// What the desk knows already.
#[derive(Default)]
struct Before {
    at: Option<Instant>,
    transport: Option<(u32, transport::TransportState)>,
    open: Option<Open>,
    master: Levels,
    tracks: BTreeMap<TrackId, Levels>,
}

impl Before {
    /// Those levels that have changed, if any have.
    fn levels(&mut self, now: (u64, Levels, Vec<(TrackId, Levels)>), anyway: bool) -> Option<News> {
        let (clock, master, tracks) = now;
        let gone: Vec<TrackId> = self
            .tracks
            .keys()
            .filter(|track| !tracks.iter().any(|(there, _)| there == *track))
            .copied()
            .collect();
        gone.iter().for_each(|track| _ = self.tracks.remove(track));
        let changed: Vec<_> = tracks
            .into_iter()
            .filter(|(track, levels)| self.tracks.insert(*track, *levels) != Some(*levels))
            .collect();
        let same = std::mem::replace(&mut self.master, master) == master;
        (anyway || !same || !changed.is_empty() || !gone.is_empty()).then_some(News::Levels {
            clock,
            master,
            tracks: changed,
            gone,
        })
    }
}
