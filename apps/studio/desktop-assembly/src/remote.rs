//! This device and a person's other machines: a song on one, played there,
//! and opened from another (`home-machine` says what each part is).
//!
//! One endpoint and one lasting key a device (`sound-link`'s `device`), and
//! on it four protocols, each let in by what [`Machines::may`] says of the
//! key that calls: the sound (`sound-link`), the session itself
//! (`iroh-carrier`), its recordings (`media-link`) and the desk
//! (`home-link`). There is no endpoint, and nothing listens, until a person
//! turns [`Remote::turn_on`] on here or opens something elsewhere
//! ([`journey`]). They're known by a code, or by the account a person is
//! signed in with ([`account`]).
//!
//! The app gives what a home needs ([`Offer`]) and draws what [`Status`] has.

pub mod account;
mod around;
pub mod journey;

use std::{
    collections::BTreeMap,
    fs::File,
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
    time::{Duration, Instant, SystemTime},
};

use carrier::{CarrierError, CarrierRef, PeerId};
pub use home_link::desk::AskError;
use home_link::{DESK, HELLO, PAIRING, hello, pair};
use home_machine::{
    code::{Code, LASTS},
    desk::House,
    machines::{Machine, Machines, Rights},
};
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayUrl, SecretKey, endpoint::Connection};
use iroh_carrier::{Gate, SESSION};
use media_link::{MEDIA, home as media_home};
pub use media_link::{away as recordings, home::Song};
pub use setlist_files::text::song_from_text;
use sound_link::{
    SOUND,
    device::{self, OUR_RELAY, Reach},
    home as sound_home,
};
use sound_stream::{Packet, Place};
use tokio::{runtime::Runtime, task::JoinHandle};

/// What this machine gives the others when it's a home.
pub struct Offer {
    pub house: Arc<dyn House>,
    /// The finished mix, and its frames a second.
    pub sound: live_tap::Outgoing,
    pub rate: u32,
    /// A carrier into its session, as the peer it's given.
    pub inside: Arc<dyn Fn(PeerId) -> Result<CarrierRef, CarrierError> + Send + Sync>,
    /// The song open just now, whose recordings go to whoever may edit it.
    pub song: media_home::Shelf,
}

/// The most of a recording a second to a device that's listening meanwhile:
/// what it hears and changes goes first.
const BESIDE_THE_SOUND: u64 = 1 << 20;

/// This device among the others. Clone it to share it.
#[derive(Clone)]
pub struct Remote(Arc<Inner>);

struct Inner {
    folder: PathBuf,
    name: String,
    relay: String,
    /// What everything here runs on, made when first needed.
    runtime: OnceLock<Arc<Runtime>>,
    account: OnceLock<account::Account>,
    around: around::Around,
    now: Mutex<Now>,
}

#[derive(Default)]
struct Now {
    machines: Machines,
    /// The file they're kept in, as it was last read or written here.
    file: Option<Stamp>,
    /// A writer may see another program's change before the next poll.
    reconcile: bool,
    unreadable: bool,
    /// Another program on this computer answers by its key.
    waits: bool,
    offer: Option<Arc<Offer>>,
    /// Made when first needed.
    endpoint: Option<Endpoint>,
    /// Being a home: the task that answers, and who listens.
    answering: Option<Answering>,
    code: Option<Shown>,
    /// Lines from others, by the connection's own number.
    lines: BTreeMap<usize, (EndpointId, &'static str, Connection)>,
    problem: Option<String>,
}

struct Answering {
    task: JoinHandle<()>,
    sound: sound_home::Home,
    desk: home_link::home::Home,
    /// Keeps the tap open, so whoever starts to listen has the last moments.
    _tap: live_tap::OutgoingReader,
}

/// A code being shown.
struct Shown {
    code: Code,
    until: Instant,
    task: JoinHandle<()>,
}

/// A machine that's here now.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Guest {
    pub name: String,
    /// Straight to it, or through the relay; none while it only edits.
    pub direct: Option<bool>,
    /// How far behind this machine they hear it.
    pub delay: Option<Duration>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playout: Option<Playout>,
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct Playout {
    pub breaks: u64,
    pub late: u64,
    pub repeated: u64,
    pub skipped: u64,
    pub held: u64,
    pub buffer: u64,
    pub sounding: bool,
}

/// One who listens, in numbers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Listener {
    pub direct: bool,
    pub round_trip: Duration,
    pub delay: Option<Duration>,
    /// Frames they were too slow for.
    pub missed: u64,
}

/// How things are: what a screen shows.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct Status {
    pub on: bool,
    pub quiet_here: bool,
    /// Others can reach it.
    pub listening: bool,
    /// They reach another program on this computer, for as long as that runs.
    pub waits: bool,
    pub problem: Option<String>,
    /// The code shown, and how long it's still good for.
    pub code: Option<(String, u64)>,
    pub known: Vec<Machine>,
    /// Whether each of them, by its key, is there: those that were asked
    /// ([`Remote::look_around`]).
    pub there: BTreeMap<String, bool>,
    pub here_now: Vec<Guest>,
    /// The account this device is signed in with; none where nobody can.
    pub account: Option<account::Signed>,
}

impl Remote {
    /// This device, called `name` to the others, what it knows kept in
    /// `folder`. Nothing is opened yet.
    #[must_use]
    pub fn new(folder: PathBuf, name: String) -> Remote {
        let file = Stamp::of(&folder.join(MACHINES));
        let (machines, problem) = match read(&folder.join(MACHINES)) {
            Ok(machines) => (machines, None),
            // Not written over, and nobody is let in by it.
            Err(why) => (
                Machines::default(),
                Some(format!("the list of paired computers can't be read: {why}")),
            ),
        };
        Remote(Arc::new(Inner {
            folder,
            name,
            relay: OUR_RELAY.into(),
            runtime: OnceLock::new(),
            account: OnceLock::new(),
            around: around::Around::default(),
            now: Mutex::new(Now {
                machines,
                file,
                unreadable: problem.is_some(),
                problem,
                ..Now::default()
            }),
        }))
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.0.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[must_use]
    pub fn status(&self) -> Status {
        let (account, there) = (self.signed(), self.there());
        let mut now = self.now();
        if now
            .code
            .as_ref()
            .is_some_and(|shown| shown.until <= Instant::now() || shown.task.is_finished())
        {
            now.code = None;
        }
        let name = |who: EndpointId| {
            let key = who.to_string();
            let known = now.machines.known.iter().find(|machine| machine.key == key);
            known.map_or_else(String::new, |machine| machine.name.clone())
        };
        let mut here: BTreeMap<EndpointId, Guest> = BTreeMap::new();
        for (who, _, _) in now.lines.values() {
            here.entry(*who).or_insert_with(|| Guest {
                name: name(*who),
                direct: None,
                delay: None,
                playout: None,
            });
        }
        for listening in now.answering.iter().flat_map(|answering| answering.sound.listeners()) {
            if let Some(guest) = here.get_mut(&listening.who) {
                guest.direct = listening.line.map(|line| line.route == sound_link::Route::Direct);
                guest.delay = listening.delay;
                guest.playout = listening.report.map(|r| Playout {
                    breaks: r.breaks,
                    late: r.late,
                    repeated: r.repeated,
                    skipped: r.skipped,
                    held: r.held,
                    buffer: r.buffer,
                    sounding: r.sounding,
                });
            }
        }
        Status {
            on: now.machines.on,
            quiet_here: now.machines.quiet_here,
            listening: now.answering.is_some(),
            waits: now.waits,
            problem: now.problem.clone(),
            code: now.code.as_ref().map(|shown| {
                (
                    shown.code.to_string(),
                    shown.until.saturating_duration_since(Instant::now()).as_secs(),
                )
            }),
            known: now.machines.known.clone(),
            there,
            here_now: here.into_values().collect(),
            account,
        }
    }

    /// Whether anyone hears this machine's sound elsewhere now.
    #[must_use]
    pub fn is_heard_elsewhere(&self) -> bool {
        self.now()
            .answering
            .as_ref()
            .is_some_and(|answering| !answering.sound.listeners().is_empty())
    }

    /// Whether anyone is at this machine's song: hears it, or has it open.
    /// One that only looks at what there is isn't.
    #[must_use]
    pub fn has_guests(&self) -> bool {
        self.now().lines.values().any(|(_, what, _)| matches!(*what, "sound" | "session"))
    }

    /// Another program on this computer answers by its key: until it doesn't
    /// (`false`), no line is opened here, for the relay would lead the others
    /// to that one.
    pub fn waits(&self, waits: bool) {
        self.now().waits = waits;
    }

    /// Everyone listening, for telemetry: numbers, no names.
    #[must_use]
    pub fn listeners(&self) -> Vec<Listener> {
        let now = self.now();
        let listening = now.answering.iter().flat_map(|answering| answering.sound.listeners());
        listening
            .filter_map(|one| {
                let line = one.line?;
                Some(Listener {
                    direct: line.route == sound_link::Route::Direct,
                    round_trip: line.round_trip,
                    delay: one.delay,
                    missed: one.missed,
                })
            })
            .collect()
    }

    /// This machine can be a home: `offer` is what it gives, in place of
    /// what it gave before. It listens at once if it was left on.
    pub fn offer(&self, offer: Offer) {
        if self.now().offer.replace(Arc::new(offer)).is_some() {
            self.stop();
        }
        if self.now().machines.on {
            self.listen_or_say_why();
        }
    }

    /// Others that know this machine may open its projects, or not.
    ///
    /// # Errors
    ///
    /// It couldn't be kept or opened, in words.
    pub fn turn_on(&self, on: bool) -> Result<(), String> {
        self.change(|machines| machines.on = on)?;
        match on {
            // The one that does answer reads it.
            true if self.now().waits => Ok(()),
            true => self.listen(),
            false => {
                self.stop();
                Ok(())
            }
        }
    }

    /// # Errors
    ///
    /// It couldn't be kept, in words.
    pub fn keep_quiet_here(&self, quiet: bool) -> Result<(), String> {
        self.change(|machines| machines.quiet_here = quiet)
    }

    /// Know nothing of the machine whose key is `key` any more, and end what
    /// it does here now. One of the account's is taken off the account, or
    /// it would be known again by the next minute.
    ///
    /// # Errors
    ///
    /// It couldn't be kept, or is still on the account, in words.
    pub fn forget(&self, key: &str) -> Result<(), String> {
        let on_account = |machine: &Machine| machine.key == key && machine.by_account.is_some();
        let on_account = self.now().machines.known.iter().any(on_account);
        if on_account {
            self.remove(key)?;
        }
        self.change(|machines| _ = machines.forget(key))?;
        self.now()
            .lines
            .values()
            .filter(|(who, _, _)| who.to_string() == key)
            .for_each(|(_, _, line)| line.close(ENDED.into(), b"forgotten"));
        Ok(())
    }

    /// Change what's known, on the disk first.
    fn change(&self, change: impl FnOnce(&mut Machines)) -> Result<(), String> {
        let mut now = self.now();
        let _alone = alone(&self.0.folder);
        self.read_anew(&mut now);
        if now.unreadable {
            return Err("the list of paired computers can't be read".into());
        }
        let mut machines = now.machines.clone();
        change(&mut machines);
        now.file =
            write(&self.0.folder.join(MACHINES), &machines).map_err(|why| format!("the paired computers couldn't be kept: {why}"))?;
        now.machines = machines;
        now.send_away();
        now.problem = None;
        Ok(())
    }

    /// What another program on this computer has written of the machines since
    /// they were read here.
    fn read_anew(&self, now: &mut Now) {
        let file = self.0.folder.join(MACHINES);
        // Looked at first: one written in between is read again.
        let stamp = Stamp::of(&file);
        if !now.unreadable && stamp == now.file {
            return;
        }
        now.file = stamp;
        match read(&file) {
            Ok(mut machines) => {
                machines.heard_already(&now.machines);
                now.machines = machines;
                now.reconcile = true;
                if now.unreadable {
                    now.unreadable = false;
                    now.problem = None;
                }
            }
            Err(why) => {
                now.problem = Some(format!("the list of paired computers can't be read: {why}"));
                now.unreadable = true;
            }
        }
    }

    /// Several programs on this computer may change what's known of the
    /// machines: what another one wrote is so here too. Whoever isn't let in
    /// any more is sent away, and they're answered, or not, as was said
    /// there. Asked about once a second.
    pub fn look_again_on_the_disk(&self) {
        let (on, answers) = {
            let mut now = self.now();
            self.read_anew(&mut now);
            if !std::mem::take(&mut now.reconcile) {
                return;
            }
            now.send_away();
            (now.machines.on, now.answering.is_some())
        };
        match (on, answers) {
            (true, false) if self.now().offer.is_some() => self.listen_or_say_why(),
            (false, true) => self.stop(),
            _ => {}
        }
        self.ask_if_signed_in();
    }

    /// The machine whose key is `key` calls, and says it's called `name`:
    /// kept when that's news.
    fn called(&self, key: &str, name: &str) {
        let is_news = self.now().machines.clone().calls_itself(key, name);
        if is_news && let Err(why) = self.change(|machines| _ = machines.calls_itself(key, name)) {
            tracing::warn!(%why, "a machine's new name");
        }
    }

    fn runtime(&self) -> Result<Arc<Runtime>, String> {
        if let Some(runtime) = self.0.runtime.get() {
            return Ok(Arc::clone(runtime));
        }
        let made = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("other machines")
            .enable_all()
            .build()
            .map_err(|why| why.to_string())?;
        Ok(Arc::clone(self.0.runtime.get_or_init(|| Arc::new(made))))
    }

    /// This device's own lasting key, made if there's none.
    fn key(&self) -> Result<SecretKey, String> {
        device::key(&self.0.folder.join(KEY)).map_err(|why| why.to_string())
    }

    /// This device's endpoint, opened if it isn't.
    fn device(&self) -> Result<(Arc<Runtime>, Endpoint), String> {
        let runtime = self.runtime()?;
        let mut now = self.now();
        if now.waits {
            return Err(ANOTHER.into());
        }
        if let Some(endpoint) = &now.endpoint {
            return Ok((runtime, endpoint.clone()));
        }
        // Only our relay: where a machine is found is then known without
        // asking anyone else.
        let reach = Reach::Anywhere {
            relays: vec![self.0.relay.clone()],
            public: false,
        };
        let endpoint = runtime
            .block_on(device::open(self.key()?, &reach, Vec::new()))
            .map_err(|why| why.to_string())?;
        now.endpoint = Some(endpoint.clone());
        Ok((runtime, endpoint))
    }

    /// Where the machine whose key is `key` is found.
    /// Ask only for the rows on a computer this person may open.
    pub fn library(&self, key: &str) -> Result<Vec<home_machine::desk::Listing>, home_link::desk::AskError> {
        use home_link::desk::AskError;
        if !self.status().known.iter().any(|machine| machine.key == key && machine.offers) {
            return Err(AskError::NotThere);
        }
        let (runtime, endpoint) = self.device().map_err(|_| AskError::NotThere)?;
        let address = self
            .address(key.parse().map_err(|_| AskError::NotThere)?)
            .map_err(|_| AskError::NotThere)?;
        runtime.block_on(home_link::desk::library(endpoint, address, self.0.name.clone()))
    }

    /// Keep the recordings of the song open on the computer whose key is `key`
    /// in `folder`, those `wanted` needs first, till nobody wants any more
    /// ([`recordings::keep`]).
    ///
    /// # Errors
    ///
    /// That computer can't be asked, in words.
    pub fn keep_recordings(
        &self,
        key: &str,
        folder: PathBuf,
        wanted: tokio::sync::watch::Receiver<recordings::Wanted>,
        (room, tell): (recordings::Room, recordings::Tell),
    ) -> Result<(), String> {
        let home = self.address(key.parse().map_err(|_| "that isn't a computer's key")?)?;
        let (runtime, endpoint) = self.device()?;
        runtime.spawn(recordings::keep(endpoint, home, folder, wanted, room, tell));
        Ok(())
    }

    fn address(&self, key: EndpointId) -> Result<EndpointAddr, String> {
        let relay: RelayUrl = self.0.relay.parse().map_err(|_| "the relay's address isn't one")?;
        Ok(EndpointAddr::new(key).with_relay_url(relay))
    }

    fn listen_or_say_why(&self) {
        if let Err(why) = self.listen() {
            tracing::warn!(%why, "this machine's projects can't be opened from the others");
            self.now().problem = Some(why);
        }
    }

    /// Answer the machines that may come in.
    fn listen(&self) -> Result<(), String> {
        if self.now().offer.is_none() {
            return Err(ANOTHER.into());
        }
        let (runtime, endpoint) = self.device()?;
        let mut now = self.now();
        let Some(offer) = now.offer.clone() else {
            return Err(ANOTHER.into());
        };
        if now.answering.is_some() {
            return Ok(());
        }
        let may = {
            let remote = self.clone();
            move |who: EndpointId| remote.now().machines.may(&who.to_string())
        };
        let (listens, edits, takes) = (may.clone(), may.clone(), may.clone());
        let beside = {
            let remote = self.clone();
            move |who: EndpointId| {
                let now = remote.now();
                let listens = now.lines.values().any(|(one, what, _)| *one == who && *what == "sound");
                listens.then_some(BESIDE_THE_SOUND)
            }
        };
        let called = {
            let remote = self.clone();
            move |who: EndpointId, name: &str| remote.called(&who.to_string(), name)
        };
        let sound = sound_home::Home::new(
            Arc::new(Tap {
                mix: offer.sound.clone(),
                rate: offer.rate,
            }),
            Arc::new(move |who| listens(who).listen),
        );
        let desk = home_link::home::Home::new(Arc::clone(&offer.house), Arc::new(may), Arc::new(called));
        let answers = Answers {
            sound: sound.clone(),
            gate: Gate::new(
                Arc::new(move |who| edits(who).edit),
                Arc::clone(&offer.inside),
                iroh_carrier::Traffic::default(),
            ),
            desk: desk.clone(),
            recordings: media_home::Home::new(Arc::clone(&offer.song), Arc::new(move |who| takes(who).edit), Arc::new(beside)),
        };
        endpoint.set_alpns([SOUND, SESSION, MEDIA, DESK, HELLO].map(<[u8]>::to_vec).into());
        let task = runtime.spawn(answer_all(self.clone(), endpoint, answers));
        now.answering = Some(Answering {
            task,
            sound,
            desk,
            _tap: offer.sound.read(),
        });
        tracing::info!("this machine's projects can be opened from its paired ones");
        Ok(())
    }

    /// Nobody is answered any more, and whoever is here is sent away.
    fn stop(&self) {
        let mut now = self.now();
        if let Some(endpoint) = &now.endpoint {
            endpoint.set_alpns(Vec::new());
        }
        if let Some(answering) = now.answering.take() {
            answering.task.abort();
        }
        if let Some(shown) = now.code.take() {
            shown.task.abort();
        }
        for (_, _, line) in std::mem::take(&mut now.lines).into_values() {
            line.close(ENDED.into(), b"turned off");
        }
        tracing::info!("this machine's projects can't be opened from others any more");
    }

    /// Another program on this computer answers from now on: what was asked
    /// here is answered, whoever is here is sent to call again, and the line
    /// is gone when this returns, for the relay knows one end by this key.
    pub fn leave(&self) {
        let (desk, endpoint) = {
            let mut now = self.now();
            (now.offer, now.waits) = (None, true);
            (now.answering.as_ref().map(|answering| answering.desk.clone()), now.endpoint.clone())
        };
        let Some(runtime) = self.0.runtime.get() else { return };
        if let Some(desk) = desk {
            let answered = async { tokio::time::timeout(LEAVES_WITHIN, desk.answered_all()).await };
            if runtime.block_on(answered).is_err() {
                tracing::warn!("another program answers from now on, and an answer hadn't got there yet");
            }
        }
        self.stop();
        self.now().endpoint = None;
        if let Some(endpoint) = endpoint {
            let closed = async { tokio::time::timeout(LEAVES_WITHIN, endpoint.close()).await };
            if runtime.block_on(closed).is_err() {
                tracing::warn!("the line of this computer was slow to close");
            }
        }
    }

    /// A new code, shown in [`Status::code`]: whoever types it at their
    /// machine within ten minutes may open this one's projects from there.
    ///
    /// # Errors
    ///
    /// Why there's none, in words.
    pub fn new_code(&self) -> Result<String, String> {
        if !self.now().machines.on {
            return Err("turn on opening this computer's projects first".into());
        }
        // Whichever program here answers knows them once it's written down.
        let (runtime, me) = (self.runtime()?, self.key()?.public());
        let mut random = [0; 8];
        getrandom::fill(&mut random).map_err(|why| why.to_string())?;
        let code = Code::from_random(random);
        let task = runtime.spawn(wait_for(self.clone(), code.clone(), me));
        let shown = code.to_string();
        let new = Shown {
            code,
            until: Instant::now() + LASTS,
            task,
        };
        if let Some(old) = self.now().code.replace(new) {
            old.task.abort();
        }
        Ok(shown)
    }

    /// Know the machine that shows the code `typed`: its name. Takes until it
    /// answers, or some twenty seconds.
    ///
    /// # Errors
    ///
    /// Why not, in words for whoever typed it.
    pub fn pair_with(&self, typed: &str) -> Result<String, String> {
        let code = Code::typed(typed).map_err(|why| why.to_string())?;
        let (runtime, endpoint) = self.device()?;
        let there = self.address(pair::meeting(&code))?;
        let met = runtime
            .block_on(pair::call(&endpoint, there, &code, &self.0.name))
            .map_err(|why| why.to_string())?;
        if met.key == endpoint.id() {
            return Err("that's this computer's own code: type it at the other one".into());
        }
        self.change(|machines| machines.offered_by(&met.key.to_string(), &met.name))?;
        Ok(met.name)
    }
}

impl Now {
    /// Whoever isn't let in any more.
    fn send_away(&self) {
        self.lines
            .values()
            .filter(|(who, _, _)| !self.machines.may(&who.to_string()).listen)
            .for_each(|(_, _, line)| line.close(ENDED.into(), b"not let in any more"));
    }
}

/// For as long as the code is good, or until it's been used.
async fn wait_for(remote: Remote, code: Code, me: EndpointId) {
    let reach = Reach::Relayed {
        relays: vec![remote.0.relay.clone()],
    };
    let key = SecretKey::from_bytes(&code.meeting_key());
    let endpoint = match device::open(key, &reach, vec![PAIRING.to_vec()]).await {
        Ok(endpoint) => endpoint,
        Err(why) => {
            tracing::warn!(%why, "nobody can answer to the code");
            return;
        }
    };
    let met = tokio::time::timeout(LASTS, pair::wait(&endpoint, &code, me, &remote.0.name)).await;
    if let Ok(Some(met)) = met
        && let Err(why) = remote.change(|machines| machines.let_in(&met.key.to_string(), &met.name, Rights::OWN))
    {
        remote.now().problem = Some(why);
    }
    endpoint.close().await;
}

struct Answers {
    sound: sound_home::Home,
    gate: Gate,
    desk: home_link::home::Home,
    recordings: media_home::Home,
}

/// Whoever calls, each by what it asked for.
async fn answer_all(remote: Remote, endpoint: Endpoint, answers: Answers) {
    let answers = Arc::new(answers);
    while let Some(incoming) = endpoint.accept().await {
        let (remote, answers) = (remote.clone(), Arc::clone(&answers));
        tokio::spawn(async move {
            let Ok(connection) = incoming.await else { return };
            let what = match connection.alpn() {
                SOUND => "sound",
                SESSION => "session",
                MEDIA => "recordings",
                DESK => "desk",
                HELLO => "hello",
                _ => return,
            };
            let (who, number) = (connection.remote_id(), connection.stable_id());
            remote.look_first(&who.to_string()).await;
            if what == "hello" {
                let known = remote.now().machines.may(&who.to_string()).listen;
                if hello::answer(connection, known).await {
                    remote.look_again().await;
                }
                return;
            }
            // One not let in is told so by whichever answers it.
            if remote.now().machines.may(&who.to_string()).listen {
                remote.now().lines.insert(number, (who, what, connection.clone()));
            }
            let let_in = match what {
                "sound" => answers.sound.answer(connection).await != Err(sound_link::LinkError::NotLetIn),
                "session" => answers.gate.answer(connection).await,
                "recordings" => answers.recordings.answer(connection).await,
                _ => answers.desk.answer(connection).await,
            };
            remote.now().lines.remove(&number);
            if !let_in {
                tracing::info!(what, "a machine that isn't paired with this one asked to come in");
            }
        });
    }
}

/// The finished mix, as `sound-link` reads it.
struct Tap {
    mix: live_tap::Outgoing,
    rate: u32,
}

struct Reading(live_tap::OutgoingReader);

impl sound_home::Source for Tap {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn read(&self, back: u64, since: u64) -> Box<dyn sound_home::Mix> {
        Box::new(Reading(self.mix.read_from(back, since)))
    }
}

impl sound_home::Mix for Reading {
    fn take(&mut self, frames: usize) -> Option<Packet> {
        let taken = self.0.take(frames)?;
        let place = |mark: &live_tap::Mark| Place {
            clock: mark.clock,
            position: mark.position,
            rate: mark.rate,
        };
        Some(Packet {
            clock: taken.clock,
            places: taken.marks.iter().map(place).collect(),
            samples: taken.samples,
        })
    }
}

/// The sound of a home that has no song open.
#[must_use]
pub fn silence() -> live_tap::Outgoing {
    live_tap::outgoing(1).1
}

/// Closed because this machine has done with it.
const ENDED: u32 = 2;

/// How long what's under way is waited for as another program takes over.
const LEAVES_WITHIN: Duration = Duration::from_secs(3);

/// Why nothing is asked of another machine here just now.
const ANOTHER: &str = "another Session on this computer is there for your devices: this one is once that ends";

const MACHINES: &str = "machines.json";
const KEY: &str = "device.key";

fn read(file: &Path) -> io::Result<Machines> {
    match std::fs::read(file) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(why) if why.kind() == io::ErrorKind::NotFound => Ok(Machines::default()),
        Err(why) => Err(why),
    }
}

/// Which of the files that were ever there it is: each write makes a new one.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Stamp {
    modified: Option<SystemTime>,
    size: u64,
    number: u64,
}

impl Stamp {
    fn of(file: &Path) -> Option<Stamp> {
        let about = file.metadata().ok()?;
        Some(Stamp {
            modified: about.modified().ok(),
            size: about.len(),
            #[cfg(unix)]
            number: std::os::unix::fs::MetadataExt::ino(&about),
            #[cfg(not(unix))]
            number: 0,
        })
    }
}

/// The machines are changed by one program at a time, for as long as this is
/// held. A disk that knows no locks goes without.
fn alone(folder: &Path) -> Option<File> {
    std::fs::create_dir_all(folder).ok()?;
    let mut options = File::options();
    let file = options.write(true).create(true).truncate(false).open(folder.join("machines.lock"));
    file.ok().filter(|file| file.lock().is_ok())
}

/// Whole or not at all, and for its user alone.
fn write(file: &Path, machines: &Machines) -> io::Result<Option<Stamp>> {
    use std::io::Write as _;
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let part = file.with_extension(format!("{}.part", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut made = options.open(&part)?;
    made.write_all(&serde_json::to_vec_pretty(machines)?)?;
    made.sync_all()?;
    std::fs::rename(part, file)?;
    Ok(Stamp::of(file))
}

#[cfg(test)]
mod tests;
