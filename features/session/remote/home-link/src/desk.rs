//! A desk's line to home, which comes back by itself.

use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use home_machine::desk::{Answer, Ask, MOST_TOLD, News, Say, hear_told, said};
use iroh::{
    Endpoint, EndpointAddr,
    endpoint::{Connection, ConnectionError},
};
use n0_future::{
    task,
    time::{self, MissedTickBehavior},
};
use tokio::sync::{Notify, mpsc};

use crate::{DESK, DONE, NOT_LET_IN, frame};

/// How long between one try and the next: at first, at most, and when home
/// said no.
const AT_FIRST: Duration = Duration::from_millis(250);
const AT_MOST: Duration = Duration::from_secs(1);
const REFUSED: Duration = Duration::from_secs(5);

/// The line is dead when nothing at all has come over it at this many looks
/// in a row, half a second apart: the endpoint has home say something every
/// second (`sound_link::device`). Looks, not time: a page that stood still
/// itself has yet to read what came.
const LOOKS: u32 = 10;
const LOOK: Duration = Duration::from_millis(500);

/// What the line brings, to whoever listens for it.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// It's up, for the first time or again: nothing said on the last one
    /// counts.
    Up,
    News(News),
    /// Home said something this one doesn't know: it's from before an update
    /// there.
    Unknown,
    Down,
}

pub type Hear = Arc<dyn Fn(Heard) + Send + Sync>;

/// How the line is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Way {
    #[default]
    Trying,
    Up,
    /// Home is there and doesn't know this machine, or is turned off.
    NotLetIn,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AskError {
    #[error("that computer can't be reached just now")]
    NotThere,
    /// It heard, and doesn't know what was asked.
    #[error("Session on that computer is older than this one and doesn't do that: update it there")]
    Older,
    #[error("{0}")]
    Refused(String),
}

struct State {
    now: Mutex<Now>,
    left: Notify,
}

#[derive(Default)]
struct Now {
    way: Way,
    line: Option<(Connection, mpsc::UnboundedSender<Say>)>,
    left: bool,
}

impl State {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Dropping it is leaving.
pub struct Desk(Arc<State>);

impl Desk {
    /// A line to the machine at `home`, over `endpoint`, from one called
    /// `name`. Made where its tasks are to run. `hear` is told what comes, on
    /// one of them: it doesn't wait.
    #[must_use]
    pub fn open(endpoint: Endpoint, home: impl Into<EndpointAddr>, name: String, hear: Hear) -> Desk {
        let state = Arc::new(State {
            now: Mutex::default(),
            left: Notify::new(),
        });
        task::spawn(keep(endpoint, home.into(), name, hear, Arc::clone(&state)));
        Desk(state)
    }

    #[must_use]
    pub fn way(&self) -> Way {
        self.0.now().way
    }

    /// The connection it has now, for what a line is like.
    #[must_use]
    pub fn connection(&self) -> Option<Connection> {
        self.0.now().line.as_ref().map(|(connection, _)| connection.clone())
    }

    /// In its turn. False while there's no line: it isn't kept for later, for
    /// a move made then isn't one anybody wants now.
    pub fn say(&self, say: Say) -> bool {
        self.0.now().line.as_ref().is_some_and(|(_, saying)| saying.send(say).is_ok())
    }

    /// # Errors
    ///
    /// [`AskError`], in words for whoever asked.
    pub fn ask(&self, ask: Ask) -> impl Future<Output = Result<Answer, AskError>> + Send + use<> {
        let connection = self.connection();
        async move {
            let line = connection.clone();
            let answer = async {
                let (mut sending, mut receiving) = connection?.open_bi().await.ok()?;
                frame::write(&mut sending, &said(&ask)).await.then_some(())?;
                hear_told::<Answer>(&frame::read(&mut receiving, MOST_TOLD).await?).ok()
            };
            match answer.await {
                Some(Answer::Refused(why)) => Err(AskError::Refused(why)),
                Some(answer) => Ok(answer),
                None if line.is_some_and(|line| line.close_reason().is_none()) => Err(AskError::Older),
                None => Err(AskError::NotThere),
            }
        }
    }
}

/// Read the rows on a separate desk line. No song or audio stream is joined.
/// Older homes can still list their projects, without matching copies by id.
pub async fn library(endpoint: Endpoint, home: EndpointAddr, name: String) -> Result<Vec<home_machine::desk::Listing>, AskError> {
    let read = async {
        let desk = Desk::open(endpoint, home, name, Arc::new(|_| {}));
        while desk.way() == Way::Trying {
            time::sleep(Duration::from_millis(50)).await;
        }
        if desk.way() == Way::NotLetIn {
            return Err(AskError::Refused("this device is no longer paired".into()));
        }
        match desk.ask(Ask::Folders).await {
            Ok(Answer::Folders(rows)) => return Ok(rows),
            Err(AskError::Older) => {}
            Err(why) => return Err(why),
            _ => return Err(AskError::Older),
        }
        match desk.ask(Ask::Library).await {
            Ok(Answer::Library(rows)) => Ok(rows.into_iter().map(Into::into).collect()),
            Err(AskError::Older) => match desk.ask(Ask::Projects).await? {
                Answer::Projects(rows) => Ok(rows.into_iter().map(Into::into).collect()),
                _ => Err(AskError::Older),
            },
            Err(why) => Err(why),
            _ => Err(AskError::Older),
        }
    };
    time::timeout(Duration::from_secs(10), read)
        .await
        .unwrap_or(Err(AskError::NotThere))
}

impl Drop for Desk {
    fn drop(&mut self) {
        let mut now = self.0.now();
        now.left = true;
        let line = now.line.take();
        drop(now);
        // Cancellation can win the select in keep before it closes the connection.
        if let Some((connection, _)) = line {
            connection.close(DONE.into(), b"left");
        }
        self.0.left.notify_one();
    }
}

async fn keep(endpoint: Endpoint, home: EndpointAddr, name: String, hear: Hear, state: Arc<State>) {
    let mut wait = AT_FIRST;
    while !state.now().left {
        let line = async {
            let connection = endpoint.connect(home.clone(), DESK).await.ok()?;
            let up = hold(&connection, &name, &hear, &state).await;
            let refused = matches!(
                connection.close_reason(),
                Some(ConnectionError::ApplicationClosed(close)) if close.error_code == NOT_LET_IN.into()
            );
            connection.close(DONE.into(), b"left");
            {
                let mut now = state.now();
                now.line = None;
                now.way = if refused { Way::NotLetIn } else { Way::Trying };
            }
            // After that: whoever hears it may ask at once.
            if up {
                hear(Heard::Down);
            }
            Some(up)
        };
        let up = tokio::select! {
            up = line => up.unwrap_or(false),
            () = state.left.notified() => return,
        };
        if up {
            wait = AT_FIRST;
        }
        let refused = state.now().way == Way::NotLetIn;
        tokio::select! {
            () = time::sleep(if refused { REFUSED } else { wait }) => wait = (wait * 2).min(AT_MOST),
            () = state.left.notified() => return,
        }
    }
}

/// Until the line ends: whether it was ever up.
async fn hold(connection: &Connection, name: &str, hear: &Hear, state: &State) -> bool {
    let Ok((mut sending, mut receiving)) = connection.open_bi().await else {
        return false;
    };
    // Home hears of a stream once something is on it.
    if !frame::write(&mut sending, &[]).await {
        return false;
    }
    // It's up when home first speaks: one that won't have us never does.
    let Some(first) = frame::read(&mut receiving, MOST_TOLD).await else {
        return false;
    };
    let (saying, mut said_here) = mpsc::unbounded_channel();
    {
        let mut now = state.now();
        now.line = Some((connection.clone(), saying));
        now.way = Way::Up;
    }
    hear(Heard::Up);
    let news = |bytes: &[u8]| hear(hear_told::<News>(bytes).map_or(Heard::Unknown, Heard::News));
    let hearing = async {
        let mut next = Some(first);
        while let Some(bytes) = next {
            news(&bytes);
            next = frame::read(&mut receiving, MOST_TOLD).await;
        }
    };
    let saying = async {
        while let Some(say) = said_here.recv().await {
            if !frame::write(&mut sending, &said(&say)).await {
                break;
            }
        }
    };
    // One way: a home from before it was said never looks at such a stream.
    let naming = async {
        if let Ok(mut telling) = connection.open_uni().await {
            frame::write(&mut telling, name.as_bytes()).await;
            let _: Result<(), _> = telling.finish();
        }
        std::future::pending::<()>().await;
    };
    tokio::select! {
        () = naming => {}
        () = hearing => {}
        () = saying => {}
        () = silence(connection, LOOK) => tracing::info!("nothing comes from that computer: it's called again"),
    }
    true
}

/// Until nothing has come for [`LOOKS`], one `every` so often.
pub(crate) async fn silence(connection: &Connection, every: Duration) {
    let mut look = time::interval(every);
    look.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let (mut came, mut nothing) = (0, 0);
    while nothing < LOOKS {
        look.tick().await;
        let now = connection.stats().udp_rx.datagrams;
        nothing = if now == came { nothing + 1 } else { 0 };
        came = now;
    }
}
