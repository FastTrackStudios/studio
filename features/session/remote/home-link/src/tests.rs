use std::{
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use home_machine::{
    code::{Code, MOST_TRIES},
    desk::{Answer, Ask, Hand, House, Listening, News, Offered, Open, Say},
    effects::{Packed, Reading},
    machines::Rights,
    strips::{StripLine, StripPoint, StripReading, StripTap},
};
use iroh::{
    Endpoint, EndpointAddr, RelayMode, SecretKey,
    endpoint::{QuicTransportConfig, presets},
};
use media::{MediaId, MediaPeaks, PeakLevel, PeakPairs};
use mixer::Levels;
use parameters::{Address, Holder, strip};
use time::SampleRate;
use tokio::{net::UdpSocket, task::JoinHandle};
use track::TrackId;
use transport::{TransportAction, TransportError, TransportState};

use crate::{
    DESK, HELLO, PAIRING,
    desk::{AskError, Desk, Heard, Way, silence},
    hello,
    home::Home,
    pair::{self, PairError},
};

async fn endpoint(key: SecretKey, protocol: &[u8]) -> Endpoint {
    endpoint_at("127.0.0.1:0", key, protocol, Duration::from_secs(1)).await
}

/// One that has a word from the other end at least each `alive`.
async fn endpoint_at(address: &str, key: SecretKey, protocol: &[u8], alive: Duration) -> Endpoint {
    let transport = QuicTransportConfig::builder().keep_alive_interval(alive).build();
    Endpoint::builder(presets::Minimal)
        .relay_mode(RelayMode::Disabled)
        .secret_key(key)
        .alpns(vec![protocol.to_vec()])
        .transport_config(transport)
        .clear_ip_transports()
        .bind_addr(address.parse::<SocketAddr>().unwrap())
        .unwrap()
        .bind()
        .await
        .unwrap()
}

fn at(endpoint: &Endpoint) -> EndpointAddr {
    EndpointAddr::new(endpoint.id()).with_ip_addr(endpoint.bound_sockets()[0])
}

/// A home with one song of two tracks.
struct Fake {
    transport: Mutex<TransportState>,
    open: Mutex<Open>,
    moves: Mutex<Vec<TransportAction>>,
    /// What was done by hand; none when they were all taken off.
    hands: Mutex<Vec<Option<Hand>>>,
    /// What the desks said they're called.
    names: Mutex<Vec<String>>,
    /// The points being measured now.
    strips: Arc<Mutex<Vec<StripPoint>>>,
    /// Somebody listens.
    listening: AtomicBool,
}

/// A point of the fake home, measured until it's dropped.
struct FakeStrip(StripPoint, Arc<Mutex<Vec<StripPoint>>>);

impl StripLine for FakeStrip {
    fn read(&mut self) -> StripReading {
        StripReading {
            figures: Ok(None),
            reduction_db: Some(self.0.track.0 as f32),
        }
    }
}

impl Drop for FakeStrip {
    fn drop(&mut self) {
        let mut open = self.1.lock().unwrap();
        let at = open.iter().position(|point| *point == self.0).expect("it was opened");
        open.remove(at);
    }
}

impl Fake {
    fn new() -> Arc<Fake> {
        Arc::new(Fake {
            transport: Mutex::new(TransportState::new(SampleRate::constant(48_000), 120.0)),
            open: Mutex::default(),
            moves: Mutex::default(),
            hands: Mutex::default(),
            names: Mutex::default(),
            strips: Arc::default(),
            listening: AtomicBool::new(false),
        })
    }
}

struct KitShelf;
impl home_machine::desk::KitLine for KitShelf {
    fn ask(&self, request: home_machine::desk::Kit) -> Result<String, String> {
        assert_eq!(request, home_machine::desk::Kit::Sounds);
        Ok("generated kit".into())
    }
}

impl House for Fake {
    fn kits(&self) -> Option<Arc<dyn home_machine::desk::KitLine>> {
        Some(Arc::new(KitShelf))
    }

    fn review(&self, who: &str, project: u64, _title: Option<String>, _consent: Option<String>) -> home_machine::desk::ReviewReport {
        assert_eq!(project, 7);
        home_machine::desk::ReviewReport::Ready(who.into())
    }

    fn projects(&self) -> Vec<Offered> {
        vec![Offered {
            id: 7,
            name: "A song".into(),
            at_ms: 5,
        }]
    }
    fn open(&self, project: u64, copy: bool) -> Result<Open, String> {
        if project != 7 {
            return Err("it isn't one of these".into());
        }
        let name = if copy { "A song, a copy" } else { "A song" };
        self.open.lock().unwrap().project = Some((project, name.into()));
        Ok(self.open_now())
    }
    fn new_song(&self, name: &str, _bpm: Option<f64>) -> Result<Open, String> {
        self.open.lock().unwrap().project = Some((8, name.into()));
        Ok(self.open_now())
    }
    fn open_now(&self) -> Open {
        self.open.lock().unwrap().clone()
    }
    fn make_move(&self, action: TransportAction) -> Result<(), TransportError> {
        self.moves.lock().unwrap().push(action);
        let mut transport = self.transport.lock().unwrap();
        *transport = transport.apply(action, 1_000)?;
        Ok(())
    }
    fn transport(&self) -> (u64, TransportState) {
        (1_000, *self.transport.lock().unwrap())
    }
    fn levels(&self) -> (u64, Levels, Vec<(TrackId, Levels)>) {
        (
            1_000,
            Levels::default(),
            vec![(TrackId(1), Levels::default()), (TrackId(2), Levels::default())],
        )
    }
    fn measure_afresh(&self) {}
    fn listening(&self) -> bool {
        self.listening.load(Ordering::SeqCst)
    }
    fn listen(&self, on: bool) {
        self.listening.store(on, Ordering::SeqCst);
    }
    fn save(&self) {}
    fn hand(&self, _on: Address, does: Hand) {
        self.hands.lock().unwrap().push(Some(does));
    }
    fn hands_off(&self) {
        self.hands.lock().unwrap().push(None);
    }
    fn peaks(&self, media: &MediaId, _fine: bool) -> Option<MediaPeaks> {
        (media.0 == "bass.wav").then(|| MediaPeaks {
            rate: 48_000,
            levels: vec![
                PeakLevel {
                    samples_per_peak: 160,
                    channels: 1,
                    pairs: PeakPairs::Words(vec![9; 60_000]),
                },
                PeakLevel {
                    samples_per_peak: 2_400,
                    channels: 1,
                    pairs: PeakPairs::Words(vec![9; 4_000]),
                },
            ],
        })
    }
    fn effects(&self, slots: &[u64]) -> Reading {
        let shows = |slot: &u64| (*slot, (*slot == 7).then(|| Packed::of(&[("input".into(), vec![-6.0])])));
        Reading {
            clock: 1_000,
            effects: slots.iter().map(shows).collect(),
        }
    }
    fn strip(&self, point: StripPoint) -> Box<dyn StripLine> {
        self.strips.lock().unwrap().push(point);
        Box::new(FakeStrip(point, Arc::clone(&self.strips)))
    }
}

/// `house` at home for whoever `may` says.
async fn home(house: Arc<Fake>, key: SecretKey, may: Rights) -> (Endpoint, JoinHandle<()>) {
    let endpoint = endpoint(key, DESK).await;
    let names = Arc::clone(&house);
    let called = move |_, name: &str| names.names.lock().unwrap().push(name.to_owned());
    let home = Home::new(house, Arc::new(move |_| may), Arc::new(called));
    let answering = tokio::spawn({
        let endpoint = endpoint.clone();
        async move {
            while let Some(incoming) = endpoint.accept().await {
                let home = home.clone();
                tokio::spawn(async move {
                    if let Ok(connection) = incoming.await {
                        home.answer(connection).await;
                    }
                });
            }
        }
    });
    (endpoint, answering)
}

async fn desk(home: &Endpoint) -> (Desk, mpsc::Receiver<Heard>) {
    desk_from(endpoint(SecretKey::generate(), DESK).await, at(home))
}

fn desk_from(endpoint: Endpoint, home: EndpointAddr) -> (Desk, mpsc::Receiver<Heard>) {
    let (heard, hearing) = mpsc::channel();
    let hear = Arc::new(move |news| _ = heard.send(news));
    (Desk::open(endpoint, home, "Phone".into(), hear), hearing)
}

/// A cable to `home` that can be pulled out: nobody is told, nothing comes.
/// Home is on IPv4 and a desk on IPv6, so neither finds a way around it.
async fn cable(home: &Endpoint) -> (EndpointAddr, Arc<AtomicBool>, JoinHandle<()>) {
    let away = UdpSocket::bind("[::1]:0").await.unwrap();
    let near = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let there = EndpointAddr::new(home.id()).with_ip_addr(away.local_addr().unwrap());
    let (home, plugged) = (home.bound_sockets()[0], Arc::new(AtomicBool::new(true)));
    let carries = Arc::clone(&plugged);
    let carrying = tokio::spawn(async move {
        let (mut out, mut back) = (vec![0; 65_536], vec![0; 65_536]);
        let mut desk = None;
        loop {
            let (socket, bytes, to) = tokio::select! {
                came = away.recv_from(&mut out) => {
                    let (length, from) = came.unwrap();
                    desk = Some(from);
                    (&near, &out[..length], home)
                }
                came = near.recv_from(&mut back) => {
                    let Some(desk) = desk else { continue };
                    (&away, &back[..came.unwrap().0], desk)
                }
            };
            if carries.load(Ordering::Relaxed) {
                socket.send_to(bytes, to).await.unwrap();
            }
        }
    });
    (there, plugged, carrying)
}

/// What comes until `wanted` has it.
fn until<T>(hearing: &mpsc::Receiver<Heard>, mut wanted: impl FnMut(Heard) -> Option<T>) -> T {
    tokio::task::block_in_place(|| {
        loop {
            let heard = hearing.recv_timeout(Duration::from_secs(20)).expect("home says so");
            if let Some(found) = wanted(heard) {
                return found;
            }
        }
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_desk_opens_a_song_and_plays_it() {
    let house = Fake::new();
    let (home, _answering) = home(Arc::clone(&house), SecretKey::generate(), Rights::OWN).await;
    let (desk, hearing) = desk(&home).await;
    until(&hearing, |heard| (heard == Heard::Up).then_some(()));
    assert_eq!(desk.way(), Way::Up);
    let Ok(Answer::Projects(projects)) = desk.ask(Ask::Projects).await else {
        panic!("projects")
    };
    assert_eq!(projects[0].name, "A song");
    let Ok(Answer::Library(rows)) = desk.ask(Ask::Library).await else {
        panic!("library")
    };
    assert_eq!(rows[0].project, projects[0]);
    assert_eq!(
        desk.ask(Ask::Open { project: 8, copy: false }).await,
        Err(AskError::Refused("it isn't one of these".into()))
    );
    let Ok(Answer::Opened(opened)) = desk.ask(Ask::Open { project: 7, copy: true }).await else {
        panic!("opened")
    };
    assert_eq!(opened.project, Some((7, "A song, a copy".into())));
    let open = until(&hearing, |heard| match heard {
        Heard::News(News::Open(Open { project: Some(open), .. })) => Some(open),
        _ => None,
    });
    assert_eq!(open, (7, "A song, a copy".into()));

    for (number, action) in [(1, TransportAction::Play), (2, TransportAction::Play), (3, TransportAction::Stop)] {
        assert!(desk.say(Say::Move { number, action }));
    }
    let why = until(&hearing, |heard| match heard {
        Heard::News(News::Refused { number: 2, why }) => Some(why),
        _ => None,
    });
    assert_eq!(why, TransportError::AlreadyPlaying.to_string());
    let stopped = until(&hearing, |heard| match heard {
        Heard::News(News::Transport { done: 3, state, .. }) => Some(!state.playing),
        _ => None,
    });
    assert!(stopped);

    let ask = |media: &str, fine| {
        desk.ask(Ask::Peaks {
            media: MediaId(media.into()),
            fine,
        })
    };
    assert_eq!(ask("voice.wav", true).await, Ok(Answer::Peaks(None)));
    let Ok(Answer::Peaks(Some(peaks))) = ask("bass.wav", false).await else {
        panic!("peaks")
    };
    assert_eq!(peaks.unpacked().levels.len(), 1);
    let Ok(Answer::Peaks(Some(peaks))) = ask("bass.wav", true).await else {
        panic!("peaks")
    };
    assert_eq!(peaks.unpacked().levels[0].count(), 30_000);

    let Ok(Answer::Effects(shown)) = desk.ask(Ask::Effects { slots: vec![7, 8] }).await else {
        panic!("what effects show")
    };
    assert_eq!((shown.effects.len(), &shown.effects[1]), (2, &(8, None)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_song_is_made_there_and_what_an_older_home_doesnt_know_is_said_so() {
    let (home, _answering) = home(Fake::new(), SecretKey::generate(), Rights::OWN).await;
    let (desk, hearing) = desk(&home).await;
    until(&hearing, |heard| (heard == Heard::Up).then_some(()));
    let new = |name: String| Ask::New { name, bpm: Some(92.0) };
    let Ok(Answer::Opened(open)) = desk.ask(new("Blue sky".into())).await else {
        panic!("it's open")
    };
    assert_eq!(open.project, Some((8, "Blue sky".into())));
    // Longer than any ask may be: home hears it, and can't make it out.
    assert_eq!(desk.ask(new("a".repeat(20_000))).await, Err(AskError::Older));
    assert_eq!(desk.way(), Way::Up);
    home.close().await;
    assert_eq!(desk.ask(Ask::Projects).await, Err(AskError::NotThere));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn browsing_neither_opens_a_song_nor_releases_another_desks_fader() {
    let server = endpoint(SecretKey::generate(), DESK).await;
    let client = endpoint(SecretKey::generate(), DESK).await;
    let house = Fake::new();
    let home = Home::new(house.clone(), Arc::new(|_| Rights::OWN), Arc::new(|_, _| {}));
    let answering = tokio::spawn({
        let server = server.clone();
        async move {
            let line = server.accept().await.unwrap().await.unwrap();
            home.answer(line).await
        }
    });
    // The endpoint belongs to the app and outlives the library request.
    let rows = crate::desk::library(client.clone(), at(&server), "Phone".into()).await.unwrap();
    assert_eq!(rows.into_iter().map(|row| row.project).collect::<Vec<_>>(), house.projects());
    assert!(tokio::time::timeout(Duration::from_secs(20), answering).await.unwrap().unwrap());
    assert!(house.open_now().project.is_none());
    assert!(house.hands.lock().unwrap().is_empty());
    client.close().await;
    server.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_gets_there_before_a_home_that_waits_for_it_goes() {
    let endpoint = endpoint(SecretKey::generate(), DESK).await;
    let house = Fake::new();
    let home = Home::new(house.clone(), Arc::new(|_| Rights::OWN), Arc::new(|_, _| {}));
    home.answered_all().await;
    let answering = tokio::spawn({
        let (home, endpoint) = (home.clone(), endpoint.clone());
        async move {
            let connection = endpoint.accept().await.expect("somebody calls").await.expect("they're connected");
            home.answer(connection).await
        }
    });
    let (desk, hearing) = desk(&endpoint).await;
    until(&hearing, |heard| (heard == Heard::Up).then_some(()));
    let asked = tokio::spawn(desk.ask(Ask::Open { project: 7, copy: false }));
    // It has done it, and is on its way to say so.
    while house.open_now().project.is_none() {
        tokio::task::yield_now().await;
    }
    home.answered_all().await;
    endpoint.close().await;
    assert!(matches!(asked.await.unwrap(), Ok(Answer::Opened(_))));
    assert!(answering.await.unwrap());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_who_may_only_listen_changes_nothing() {
    let house = Fake::new();
    let listens = Rights {
        listen: true,
        ..Rights::default()
    };
    let (home, _answering) = home(Arc::clone(&house), SecretKey::generate(), listens).await;
    let (desk, hearing) = desk(&home).await;
    until(&hearing, |heard| (heard == Heard::Up).then_some(()));
    for ask in [
        Ask::Projects,
        Ask::Library,
        Ask::Folders,
        Ask::Open { project: 7, copy: false },
        Ask::Peaks {
            media: MediaId("bass.wav".into()),
            fine: true,
        },
        Ask::Effects { slots: vec![7] },
    ] {
        assert!(matches!(desk.ask(ask).await, Err(AskError::Refused(_))));
    }
    desk.say(held(0.5));
    desk.say(Say::Move {
        number: 1,
        action: TransportAction::Play,
    });
    until(&hearing, |heard| {
        matches!(heard, Heard::News(News::Refused { number: 1, .. })).then_some(())
    });
    assert_eq!(*house.moves.lock().unwrap(), []);
    assert_eq!(*house.hands.lock().unwrap(), []);
    assert_eq!(house.open_now(), Open::default());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stranger_hears_nothing_at_all() {
    let (home, _answering) = home(Fake::new(), SecretKey::generate(), Rights::default()).await;
    let (desk, hearing) = desk(&home).await;
    let refused = async {
        while desk.way() != Way::NotLetIn {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(20), refused).await.expect("it's told no");
    assert_eq!(desk.ask(Ask::Projects).await, Err(AskError::NotThere));
    assert!(!desk.say(Say::MeasureAfresh));
    assert_eq!(hearing.try_recv(), Err(mpsc::TryRecvError::Empty));
}

fn held(value: f64) -> Say {
    Say::Hand {
        on: Address::new(Holder::Master, strip::VOLUME),
        does: Hand::Holds(value),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_line_that_drops_comes_back_by_itself() {
    let house = Fake::new();
    let (home, _answering) = home(Arc::clone(&house), SecretKey::generate(), Rights::OWN).await;
    let (desk, hearing) = desk(&home).await;
    until(&hearing, |heard| (heard == Heard::Up).then_some(()));
    desk.say(held(0.5));
    let move_made = Say::Move {
        number: 1,
        action: TransportAction::Play,
    };
    desk.say(move_made);
    until(&hearing, |heard| {
        matches!(heard, Heard::News(News::Transport { done: 1, .. })).then_some(())
    });
    desk.connection().unwrap().close(0_u32.into(), b"");
    until(&hearing, |heard| (heard == Heard::Down).then_some(()));
    until(&hearing, |heard| (heard == Heard::Up).then_some(()));
    let hands = async {
        while house.hands.lock().unwrap().len() < 2 || house.names.lock().unwrap().len() < 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(20), hands)
        .await
        .expect("no hand is left on it, and it says who it is each time");
    assert_eq!(*house.hands.lock().unwrap(), [Some(Hand::Holds(0.5)), None]);
    assert_eq!(*house.names.lock().unwrap(), ["Phone", "Phone"]);
    assert!(desk.ask(Ask::Projects).await.is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_dead_line_is_noticed_in_seconds_and_is_back_as_soon_as_it_can_be() {
    let (home, _answering) = home(Fake::new(), SecretKey::generate(), Rights::OWN).await;
    let (there, plugged, _carrying) = cable(&home).await;
    let away = endpoint_at("[::1]:0", SecretKey::generate(), DESK, Duration::from_secs(1)).await;
    let (desk, hearing) = desk_from(away, there);
    until(&hearing, |heard| (heard == Heard::Up).then_some(()));
    plugged.store(false, Ordering::Relaxed);
    let pulled = Instant::now();
    until(&hearing, |heard| (heard == Heard::Down).then_some(()));
    let noticed = pulled.elapsed();
    assert!(noticed > Duration::from_secs(4) && noticed < Duration::from_secs(8), "{noticed:?}");
    assert_ne!(desk.way(), Way::Up);
    // Long enough that it's being called again.
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    plugged.store(true, Ordering::Relaxed);
    let back = Instant::now();
    until(&hearing, |heard| (heard == Heard::Up).then_some(()));
    assert!(back.elapsed() < Duration::from_secs(3), "{:?}", back.elapsed());
    assert!(desk.ask(Ask::Projects).await.is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_line_with_nothing_to_say_isnt_dead() {
    // A home that lets anyone in and never says a word.
    let home = endpoint_at("127.0.0.1:0", SecretKey::generate(), DESK, Duration::from_secs(5)).await;
    let (there, plugged, _carrying) = cable(&home).await;
    let _answering = tokio::spawn(async move { home.accept().await.unwrap().await.unwrap().closed().await });
    let away = endpoint_at("[::1]:0", SecretKey::generate(), DESK, Duration::from_millis(100)).await;
    let line = away.connect(there, DESK).await.unwrap();
    let looks = Duration::from_millis(50);
    let silent = tokio::time::timeout(Duration::from_secs(2), silence(&line, looks)).await;
    assert!(silent.is_err(), "it answers when it's asked whether it's there");
    plugged.store(false, Ordering::Relaxed);
    let silent = tokio::time::timeout(Duration::from_secs(5), silence(&line, looks)).await;
    assert!(silent.is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_machines_with_a_code_come_to_know_each_other() {
    let code = Code::from_random(*b"any code");
    let meeting = endpoint(SecretKey::from_bytes(&code.meeting_key()), PAIRING).await;
    assert_eq!(meeting.id(), pair::meeting(&code));
    let (tower, laptop) = (SecretKey::generate().public(), endpoint(SecretKey::generate(), DESK).await);
    let there = at(&meeting);
    let waiting = tokio::spawn({
        let code = code.clone();
        async move { pair::wait(&meeting, &code, tower, "Tower").await }
    });
    let met = pair::call(&laptop, there, &code, "Laptop").await.unwrap();
    assert_eq!((met.key, met.name.as_str()), (tower, "Tower"));
    let met = waiting.await.unwrap().unwrap();
    assert_eq!((met.key, met.name.as_str()), (laptop.id(), "Laptop"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn knowing_where_they_meet_isnt_knowing_the_code() {
    let code = Code::from_random(*b"the code");
    let meeting = endpoint(SecretKey::from_bytes(&code.meeting_key()), PAIRING).await;
    let there = at(&meeting);
    let waiting = tokio::spawn({
        let code = code.clone();
        let me = SecretKey::generate().public();
        async move { pair::wait(&meeting, &code, me, "Tower").await }
    });
    let stranger = endpoint(SecretKey::generate(), DESK).await;
    for guess in 0..MOST_TRIES {
        let wrong = Code::from_random([guess as u8; 8]);
        assert_eq!(pair::call(&stranger, there.clone(), &wrong, "X").await, Err(PairError::Refused));
    }
    assert_eq!(waiting.await.unwrap(), None, "it stops listening");
}

#[tokio::test]
async fn a_machine_says_it_is_there_to_those_it_knows_and_is_told_to_look_again() {
    let home = endpoint(SecretKey::from_bytes(&[1; 32]), HELLO).await;
    let known = endpoint(SecretKey::from_bytes(&[2; 32]), HELLO).await;
    let stranger = endpoint(SecretKey::from_bytes(&[3; 32]), HELLO).await;
    let there = at(&home);
    let knows = known.id();
    let (heard, mut looks) = tokio::sync::mpsc::unbounded_channel();
    let answering = tokio::spawn(async move {
        while let Some(calling) = home.accept().await {
            let connection = calling.await.unwrap();
            let is_known = connection.remote_id() == knows;
            heard.send(hello::answer(connection, is_known).await).unwrap();
        }
    });
    assert!(hello::call(&known, there.clone(), false).await);
    assert!(!looks.recv().await.unwrap());
    assert!(hello::call(&known, there.clone(), true).await);
    assert!(looks.recv().await.unwrap(), "told to look again");
    assert!(!hello::call(&stranger, there.clone(), true).await);
    assert!(!looks.recv().await.unwrap(), "a stranger tells it nothing");
    answering.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn review_answers_only_the_requesting_peer() {
    use home_machine::desk::ReviewReport;
    let (home, _serving) = home(Fake::new(), SecretKey::generate(), Rights::OWN).await;
    let (a, hear_a) = desk(&home).await;
    let (b, hear_b) = desk(&home).await;
    for heard in [&hear_a, &hear_b] {
        until(heard, |h| (h == Heard::Up).then_some(()));
    }
    let ask = Say::Review {
        project: 7,
        title: Some("Signal".into()),
        consent: None,
    };
    assert!(a.say(ask.clone()));
    let answer = |heard: &mpsc::Receiver<Heard>| {
        until(heard, |h| match h {
            Heard::News(News::Review {
                project: 7,
                report: ReviewReport::Ready(who),
            }) => Some(who),
            _ => None,
        })
    };
    let first = answer(&hear_a);
    assert!(b.say(ask));
    let second = answer(&hear_b);
    assert_ne!(first, second);
    assert!(!format!("{:?}", ReviewReport::Ready(first.clone())).contains(&first));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_an_editing_phone_can_ask_home_for_kit_sounds() {
    for edit in [true, false] {
        let (home, _serving) = home(Fake::new(), SecretKey::generate(), Rights { edit, ..Rights::OWN }).await;
        let (phone, hear) = desk(&home).await;
        until(&hear, |h| (h == Heard::Up).then_some(()));
        assert!(phone.say(Say::Kit {
            number: 12,
            request: home_machine::desk::Kit::Sounds
        }));
        let answer = until(&hear, |h| match h {
            Heard::News(News::Kit { number: 12, answer }) => Some(answer),
            _ => None,
        });
        if edit {
            assert_eq!(answer.unwrap(), "generated kit");
        } else {
            assert!(answer.is_err());
        }
    }
}

/// The reading of `point`, once one comes.
fn strip_of(hearing: &mpsc::Receiver<Heard>, point: StripPoint) -> StripReading {
    until(hearing, |heard| match heard {
        Heard::News(News::Strip { point: of, reading }) if of == point => Some(reading),
        _ => None,
    })
}

/// Until home measures exactly `points`.
#[track_caller]
fn measured(house: &Fake, points: &[StripPoint]) {
    let from = std::panic::Location::caller();
    let until = Instant::now() + Duration::from_secs(20);
    tokio::task::block_in_place(|| {
        loop {
            let now = house.strips.lock().unwrap().clone();
            if now == points {
                return;
            }
            assert!(Instant::now() < until, "still {now:?}, not {points:?} ({from})");
            std::thread::park_timeout(Duration::from_millis(5));
        }
    });
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_strip_is_measured_for_each_desk_only_while_its_card_is_open() {
    let house = Fake::new();
    let (home, _answering) = home(Arc::clone(&house), SecretKey::generate(), Rights::OWN).await;
    let (a, hear_a) = desk(&home).await;
    // A device's endpoint outlives its line, or its goodbye is lost with it.
    let phone = endpoint(SecretKey::generate(), DESK).await;
    let (b, hear_b) = desk_from(phone.clone(), at(&home));
    for heard in [&hear_a, &hear_b] {
        until(heard, |h| (h == Heard::Up).then_some(()));
    }
    let point = |track, tap| StripPoint {
        track: TrackId(track),
        tap,
    };
    let watch = |desk: &Desk, point| assert!(desk.say(Say::Strip { point }));
    let (one, two) = (point(1, StripTap::Input), point(2, StripTap::PostFader));

    watch(&a, Some(one));
    assert_eq!(strip_of(&hear_a, one).reduction_db, Some(1.0));
    // Said again, as after silence: it's still the one line.
    watch(&a, Some(one));
    strip_of(&hear_a, one);
    measured(&house, &[one]);
    watch(&b, Some(two));
    assert_eq!(strip_of(&hear_b, two).reduction_db, Some(2.0));
    assert!(
        !hear_b
            .try_iter()
            .any(|heard| matches!(heard, Heard::News(News::Strip { point, .. }) if point != two)),
        "each hears of its own"
    );
    // Another tap of the same channel.
    let pre = point(1, StripTap::PreFader);
    watch(&a, Some(pre));
    strip_of(&hear_a, pre);
    measured(&house, &[two, pre]);
    // Another song: the track there is another one.
    house.open.lock().unwrap().project = Some((8, "Another".into()));
    measured(&house, &[]);
    watch(&a, Some(pre));
    strip_of(&hear_a, pre);
    watch(&a, None);
    measured(&house, &[]);
    // The line ends under an open card.
    watch(&b, Some(two));
    strip_of(&hear_b, two);
    drop(b);
    measured(&house, &[]);
    phone.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "integration: waits for a lost line to be given up, half a minute"]
async fn a_strip_is_let_go_of_when_its_phone_vanishes() {
    let house = Fake::new();
    let (home, _answering) = home(Arc::clone(&house), SecretKey::generate(), Rights::OWN).await;
    let (there, plugged, _carrying) = cable(&home).await;
    let phone = endpoint_at("[::1]:0", SecretKey::generate(), DESK, Duration::from_secs(1)).await;
    let (desk, hearing) = desk_from(phone, there);
    until(&hearing, |h| (h == Heard::Up).then_some(()));
    let point = StripPoint {
        track: TrackId(1),
        tap: StripTap::Input,
    };
    assert!(desk.say(Say::Strip { point: Some(point) }));
    strip_of(&hearing, point);
    plugged.store(false, Ordering::Relaxed);
    let from = Instant::now();
    while !house.strips.lock().unwrap().is_empty() {
        assert!(
            from.elapsed() < Duration::from_secs(60),
            "home still measures for a phone that's gone"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    eprintln!("let go of after {:.1} s", from.elapsed().as_secs_f64());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_desk_that_may_only_listen_has_nothing_measured() {
    let house = Fake::new();
    let may = Rights {
        edit: false,
        ..Rights::OWN
    };
    let (home, _answering) = home(Arc::clone(&house), SecretKey::generate(), may).await;
    let (desk, hearing) = desk(&home).await;
    until(&hearing, |h| (h == Heard::Up).then_some(()));
    let point = StripPoint {
        track: TrackId(1),
        tap: StripTap::Input,
    };
    assert!(desk.say(Say::Strip { point: Some(point) }));
    assert!(strip_of(&hearing, point).figures.is_err());
    measured(&house, &[]);
}

/// What home says of who listens there, the next time it does.
fn listening(hearing: &mpsc::Receiver<Heard>) -> Listening {
    until(hearing, |heard| match heard {
        Heard::News(News::Listening(listening)) => Some(listening),
        _ => None,
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn listening_switched_from_a_phone_is_told_to_all_and_outlives_its_line() {
    let house = Fake::new();
    let (home, _answering) = home(Arc::clone(&house), SecretKey::generate(), Rights::OWN).await;
    let (phone, on_phone) = desk(&home).await;
    let (page, on_page) = desk(&home).await;
    for (desk, hearing) in [(&phone, &on_phone), (&page, &on_page)] {
        until(hearing, |heard| (heard == Heard::Up).then_some(()));
        // Asked again on the same line, as a song opened again does.
        for _ in 0..2 {
            assert!(desk.say(Say::Listening { on: None }));
            assert_eq!(listening(hearing), Listening { on: false, may: true }, "asking switches nothing");
        }
    }
    assert!(phone.say(Say::Listening { on: Some(true) }));
    let on = Listening { on: true, may: true };
    assert_eq!((listening(&on_phone), listening(&on_page)), (on, on));

    // The phone goes, and is back: it's on all the while.
    drop((phone, on_phone));
    let (again, on_again) = desk(&home).await;
    until(&on_again, |heard| (heard == Heard::Up).then_some(()));
    assert!(again.say(Say::Listening { on: None }));
    assert_eq!(listening(&on_again), on);
    assert!(House::listening(&*house));

    // Another of the owner's ends it, or the window at home.
    assert!(page.say(Say::Listening { on: Some(false) }));
    let off = Listening { on: false, may: true };
    assert_eq!((listening(&on_page), listening(&on_again)), (off, off));
    house.listen(true);
    assert_eq!(
        (listening(&on_page), listening(&on_again)),
        (on, on),
        "the window's switch shows here"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_who_may_only_listen_sees_that_somebody_does_and_switches_nothing() {
    let house = Fake::new();
    house.listen(true);
    let only_listens = Rights {
        edit: false,
        ..Rights::OWN
    };
    let (home, _answering) = home(Arc::clone(&house), SecretKey::generate(), only_listens).await;
    let (desk, hearing) = desk(&home).await;
    until(&hearing, |heard| (heard == Heard::Up).then_some(()));
    assert!(desk.say(Say::Listening { on: Some(false) }));
    // Once more, so the first has been seen to.
    assert_eq!(listening(&hearing), Listening { on: true, may: false });
    assert!(desk.say(Say::Listening { on: Some(false) }));
    until(&hearing, |heard| matches!(heard, Heard::News(News::Transport { .. })).then_some(()));
    assert!(House::listening(&*house));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_desk_that_never_asked_isnt_told_who_listens() {
    let house = Fake::new();
    let (home, _answering) = home(Arc::clone(&house), SecretKey::generate(), Rights::OWN).await;
    let (_desk, hearing) = desk(&home).await;
    until(&hearing, |heard| (heard == Heard::Up).then_some(()));
    house.listen(true);
    for _ in 0..3 {
        until(&hearing, |heard| match heard {
            Heard::News(News::Listening(_)) => panic!("one from before this can't make it out"),
            Heard::News(News::Transport { .. }) => Some(()),
            _ => None,
        });
    }
}
