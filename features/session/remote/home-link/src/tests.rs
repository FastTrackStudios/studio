use std::{
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

use home_machine::{
    code::{Code, MOST_TRIES},
    desk::{Answer, Ask, Hand, House, News, Offered, Open, Say},
    effects::{Packed, Reading},
    machines::Rights,
};
use iroh::{Endpoint, EndpointAddr, RelayMode, SecretKey, endpoint::presets};
use media::{MediaId, MediaPeaks, PeakLevel, PeakPairs};
use mixer::Levels;
use parameters::{Address, Holder, strip};
use time::SampleRate;
use tokio::task::JoinHandle;
use track::TrackId;
use transport::{TransportAction, TransportError, TransportState};

use crate::{
    DESK, HELLO, PAIRING,
    desk::{AskError, Desk, Heard, Way},
    hello,
    home::Home,
    pair::{self, PairError},
};

async fn endpoint(key: SecretKey, protocol: &[u8]) -> Endpoint {
    Endpoint::builder(presets::Minimal)
        .relay_mode(RelayMode::Disabled)
        .secret_key(key)
        .alpns(vec![protocol.to_vec()])
        .clear_ip_transports()
        .bind_addr("127.0.0.1:0".parse::<std::net::SocketAddr>().unwrap())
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
}

impl Fake {
    fn new() -> Arc<Fake> {
        Arc::new(Fake {
            transport: Mutex::new(TransportState::new(SampleRate::constant(48_000), 120.0)),
            open: Mutex::default(),
            moves: Mutex::default(),
            hands: Mutex::default(),
        })
    }
}

impl House for Fake {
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
}

/// `house` at home for whoever `may` says.
async fn home(house: Arc<Fake>, key: SecretKey, may: Rights) -> (Endpoint, JoinHandle<()>) {
    let endpoint = endpoint(key, DESK).await;
    let home = Home::new(house, Arc::new(move |_| may));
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
    let (heard, hearing) = mpsc::channel();
    let hear = Arc::new(move |news| _ = heard.send(news));
    (Desk::open(endpoint(SecretKey::generate(), DESK).await, at(home), hear), hearing)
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
        while house.hands.lock().unwrap().len() < 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(20), hands)
        .await
        .expect("no hand is left on it");
    assert_eq!(*house.hands.lock().unwrap(), [Some(Hand::Holds(0.5)), None]);
    assert!(desk.ask(Ask::Projects).await.is_ok());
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
