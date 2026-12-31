use std::{
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicU32, AtomicU64, Ordering},
    },
    time::Duration,
};

use iroh::{Endpoint, EndpointAddr, SecretKey};
use sound_stream::{Buffer, Counts, Depth, Moment, Packet, Place, code::round_to_24, message::From};
use tokio::{task::JoinHandle, time::Instant};

use super::proxy::{Bad, Dice, proxy};
use crate::{
    LinkError, SOUND,
    away::{Ear, Heard, Mouth, listen},
    device::{Reach, open},
    home::{Home, Mix, Source},
    listening::{Listening, Player, Room, Told, keep},
};

/// A mix that's all there at once: `packets` of them, any floats at all.
#[derive(Clone)]
struct Whole {
    packets: u64,
    readers: Arc<AtomicU32>,
}

struct Reading {
    next: u64,
    whole: Whole,
}

fn packet(n: u64, frames: usize) -> Packet {
    let clock = 1_000 + n * frames as u64;
    let mut dice = Dice(clock);
    let places = if n.is_multiple_of(7) {
        vec![Place {
            clock: clock + 3,
            position: n as f64 + 0.5,
            rate: 1.0,
        }]
    } else {
        vec![]
    };
    let samples = (0..frames * 2)
        .map(|_| (dice.roll() as i64 as f64 / i64::MAX as f64) as f32)
        .collect();
    Packet { clock, places, samples }
}

impl Source for Whole {
    fn rate(&self) -> u32 {
        48_000
    }

    fn read(&self, _back: u64, since: u64) -> Box<dyn Mix> {
        self.readers.fetch_add(1, Ordering::Relaxed);
        Box::new(Reading {
            next: since,
            whole: self.clone(),
        })
    }
}

impl Mix for Reading {
    fn take(&mut self, frames: usize) -> Option<Packet> {
        let n = self.next;
        (n < self.whole.packets).then(|| {
            self.next += 1;
            packet(n, frames)
        })
    }
}

impl Drop for Reading {
    fn drop(&mut self) {
        self.whole.readers.fetch_sub(1, Ordering::Relaxed);
    }
}

struct Rig {
    home: Home,
    readers: Arc<AtomicU32>,
    endpoint: Endpoint,
    _answering: JoinHandle<()>,
}

async fn endpoint(address: &str, protocols: Vec<Vec<u8>>) -> Endpoint {
    let from = Reach::From(address.parse().expect("an address"));
    open(SecretKey::generate(), &from, protocols).await.expect("an endpoint")
}

/// Home on this machine, open to all but `shut`.
async fn rig(packets: u64, shut: Option<&Endpoint>) -> Rig {
    let readers = Arc::new(AtomicU32::new(0));
    let whole = Whole {
        packets,
        readers: Arc::clone(&readers),
    };
    rig_of(Arc::new(whole), readers, shut).await
}

async fn rig_of(source: Arc<dyn Source>, readers: Arc<AtomicU32>, shut: Option<&Endpoint>) -> Rig {
    let endpoint = endpoint("127.0.0.1:0", vec![SOUND.to_vec()]).await;
    let shut = shut.map(Endpoint::id);
    let home = Home::new(source, Arc::new(move |who| Some(who) != shut));
    let (answering, there) = (home.clone(), endpoint.clone());
    let answering = tokio::spawn(async move {
        while let Some(incoming) = there.accept().await {
            let home = answering.clone();
            tokio::spawn(async move {
                if let Ok(connection) = incoming.await {
                    // How it ended is what the listener's end checks.
                    let _: Result<(), LinkError> = home.answer(connection).await;
                }
            });
        }
    });
    Rig {
        home,
        readers,
        endpoint,
        _answering: answering,
    }
}

impl Rig {
    fn address(&self, at: SocketAddr) -> EndpointAddr {
        EndpointAddr::new(self.endpoint.id()).with_ip_addr(at)
    }

    fn port(&self) -> SocketAddr {
        self.endpoint.bound_sockets()[0]
    }

    /// Nobody listens any more, and the tap is closed.
    async fn wait_empty(&self) {
        let empty = async {
            while self.readers.load(Ordering::Relaxed) > 0 || !self.home.listeners().is_empty() {
                tokio::task::yield_now().await;
            }
        };
        tokio::time::timeout(Duration::from_secs(20), empty).await.expect("everyone gone");
    }
}

/// Every packet comes, once, in order, as it was: rounded once if at 24
/// bits, some in two halves.
async fn assert_whole(ear: &mut Ear, depth: Depth, packets: std::ops::Range<u64>) {
    for n in packets {
        let mut sent = packet(n, 240);
        if depth == Depth::Bits24 {
            sent.samples.iter_mut().for_each(|sample| *sample = round_to_24(*sample));
        }
        while sent.frames() > 0 {
            let Ok(Some(Heard::Sound(heard))) = ear.next().await else {
                panic!("packet {n}")
            };
            let (now, rest) = sent.split(heard.frames());
            assert_eq!((heard.clock, &heard.places), (now.clock, &now.places));
            assert!(
                heard.samples.iter().zip(&now.samples).all(|(a, b)| a.to_bits() == b.to_bits()),
                "packet {n}"
            );
            sent = rest;
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_arrives_is_what_was_sent_bit_for_bit() {
    let rig = rig(600, None).await;
    for depth in [Depth::Float, Depth::Bits24] {
        let away = endpoint("127.0.0.1:0", vec![]).await;
        let (mut ear, mut mouth) = listen(&away, rig.address(rig.port()), depth, |_| From::default())
            .await
            .expect("let in");
        assert_eq!(ear.rate(), 48_000);
        assert_whole(&mut ear, depth, 0..600).await;
        // What time it is there, and how far behind this ear is.
        mouth.ask(7).await.expect("asked");
        let Ok(Some(Heard::Clock { number: 7, clock })) = ear.next().await else {
            panic!("no answer")
        };
        assert!(clock >= 1_000 + 600 * 240);
        mouth.heard(clock - 4_800).await.expect("said");
        let said = async {
            loop {
                if let [listener] = &rig.home.listeners()[..]
                    && let Some(delay) = listener.delay
                {
                    return (*listener, delay);
                }
                tokio::task::yield_now().await;
            }
        };
        let (listener, delay) = tokio::time::timeout(Duration::from_secs(20), said).await.expect("home knows");
        assert_eq!((listener.who, listener.depth, listener.missed), (away.id(), depth, 0));
        assert!(listener.report.is_none(), "a version 2 listener need not report");
        assert!(delay >= Duration::from_millis(90), "{delay:?}");
        drop((ear, mouth));
        away.close().await;
        rig.wait_empty().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_line_that_loses_and_reorders_changes_nothing() {
    let rig = rig(400, None).await;
    let bad = Bad {
        lost: 300,
        delay: Duration::from_millis(2),
        jitter: Duration::from_millis(4),
    };
    let line = proxy(rig.port(), bad, 1).await;
    let away = endpoint("[::1]:0", vec![]).await;
    let (mut ear, _mouth) = listen(&away, rig.address(line.address), Depth::Float, |_| From::default())
        .await
        .expect("let in");
    assert_whole(&mut ear, Depth::Float, 0..400).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_listener_who_comes_back_goes_on_where_they_were() {
    let rig = rig(100, None).await;
    let away = endpoint("127.0.0.1:0", vec![]).await;
    let from = |_| From { back_ms: 0, since: 40 };
    let (mut ear, _mouth) = listen(&away, rig.address(rig.port()), Depth::Float, from).await.expect("let in");
    assert_whole(&mut ear, Depth::Float, 40..100).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_closed_door_says_so_and_nothing_more() {
    let away = endpoint("127.0.0.1:0", vec![]).await;
    let rig = rig(10, Some(&away)).await;
    let refused = listen(&away, rig.address(rig.port()), Depth::Float, |_| From::default())
        .await
        .map(|_| ())
        .expect_err("shut");
    assert_eq!(refused, LinkError::NotLetIn);
    assert_eq!(rig.readers.load(Ordering::Relaxed), 0, "the mix was never opened");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_listener_who_says_anything_else_is_gone_and_the_others_hear_on() {
    let rig = rig(300, None).await;
    let good = endpoint("127.0.0.1:0", vec![]).await;
    let (mut ear, _mouth) = listen(&good, rig.address(rig.port()), Depth::Float, |_| From::default())
        .await
        .expect("let in");
    let bad = endpoint("127.0.0.1:0", vec![]).await;
    // Another protocol: there is none.
    assert!(bad.connect(rig.address(rig.port()), b"fts/session/1").await.is_err());
    let said: [&[u8]; 5] = [
        // Not a message; one that claims four gigabytes; an unknown one.
        b"GET / HTTP/1.1\r\n\r\n",
        &[0xff, 0xff, 0xff, 0xff, 0],
        &[2, 0, 0, 0, 9, 9],
        // Asks before it says what it wants; another version.
        &[5, 0, 0, 0, 1, 0, 0, 0, 0],
        &[3, 0, 0, 0, 0, 200, 0],
    ];
    for bytes in said {
        let connection = bad.connect(rig.address(rig.port()), SOUND).await.expect("the door is open");
        let (mut sending, mut receiving) = connection.open_bi().await.expect("a stream");
        sending.write_all(bytes).await.expect("sent");
        // Home hangs up without sending a byte.
        let answer = receiving.read_to_end(1 << 20).await;
        assert!(answer.is_err() || answer.is_ok_and(|said| said.is_empty()), "{bytes:?}");
        connection.closed().await;
    }
    // Let in first, then something else.
    let (mut heard, mouth) = listen(&bad, rig.address(rig.port()), Depth::Float, |_| From::default())
        .await
        .expect("let in");
    mouth.raw(b"\x02\0\0\0\x07\x07").await;
    while matches!(heard.next().await, Ok(Some(_))) {}
    assert_whole(&mut ear, Depth::Float, 0..300).await;
    drop((ear, _mouth));
    good.close().await;
    rig.wait_empty().await;
}

/// An engine that has made this many frames, and whoever has listened.
#[derive(Clone, Default)]
struct Engine {
    made: Arc<AtomicU64>,
    readers: Arc<AtomicU32>,
}

struct Following {
    next: u64,
    engine: Engine,
}

impl Source for Engine {
    fn rate(&self) -> u32 {
        48_000
    }

    fn read(&self, _back: u64, since: u64) -> Box<dyn Mix> {
        self.readers.fetch_add(1, Ordering::Relaxed);
        Box::new(Following {
            next: since.max(self.made.load(Ordering::Relaxed)),
            engine: self.clone(),
        })
    }
}

impl Mix for Following {
    fn take(&mut self, frames: usize) -> Option<Packet> {
        let end = self.next + frames as u64;
        (end <= self.engine.made.load(Ordering::Relaxed)).then(|| Packet {
            clock: std::mem::replace(&mut self.next, end),
            places: vec![],
            samples: vec![0.0; frames * 2],
        })
    }
}

/// Hears each packet as it comes.
#[derive(Default)]
struct Hears(Option<Moment>);

impl Player for Hears {
    fn give(&mut self, packet: Packet) {
        self.0 = Some(Moment {
            clock: packet.end(),
            ..Moment::default()
        });
    }
    fn set_buffer(&mut self, _buffer: Buffer) {}
    fn heard(&self) -> (Option<Moment>, Counts) {
        (self.0, Counts::default())
    }
}

struct Quiet;

impl Room for Quiet {
    type Player = Hears;

    fn player(&self, _rate: u32, _buffer: Buffer) -> Option<Hears> {
        Some(Hears::default())
    }
}

/// A home too busy to make any sound answers all the same: its sound is late
/// here, over the same line, and is heard again as soon as it's made.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_home_that_makes_no_sound_for_five_seconds_is_late_and_never_called_again() {
    let engine = Engine::default();
    let rig = rig_of(Arc::new(engine.clone()), Arc::clone(&engine.readers), None).await;
    let away = endpoint("127.0.0.1:0", vec![]).await;
    let listening = Arc::new(Listening::default());
    let hears = tokio::spawn(keep(away, rig.address(rig.port()), Quiet, Arc::clone(&listening)));
    let until = async |most: Duration, wanted: &dyn Fn(Told) -> bool, plays: bool| {
        let started = Instant::now();
        let mut packets = tokio::time::interval(Duration::from_millis(5));
        while !wanted(listening.told()) {
            packets.tick().await;
            if plays {
                engine.made.fetch_add(240, Ordering::Relaxed);
            }
            assert!(started.elapsed() < most, "{:?}", listening.told());
        }
    };
    let long = Duration::from_secs(20);
    until(long, &|told| told.sounds && told.delay.is_some(), true).await;
    let stood_still = Instant::now();
    until(long, &|told| !told.sounds, false).await;
    tokio::time::sleep_until(stood_still + Duration::from_secs(5)).await;
    let told = listening.told();
    assert!(!told.sounds && told.delay.is_some() && told.round_trip.is_some(), "{told:?}");
    println!("stopped source delay {:?}", told.delay);
    assert!(
        told.delay.unwrap() < Duration::from_millis(100),
        "a stopped source cannot add five seconds of latency: {told:?}"
    );
    assert!(rig.home.listeners()[0].delay.unwrap() < Duration::from_millis(100));
    until(Duration::from_secs(2), &|told| told.sounds, true).await;
    assert_eq!(engine.readers.load(Ordering::Relaxed), 1, "the same line all along");
    hears.abort();
}

impl Mouth {
    /// What no listener of ours would say.
    async fn raw(mut self, bytes: &[u8]) {
        self.sending.write_all(bytes).await.expect("sent");
    }
}

/// The first device stops requesting frames, although packets keep coming.
/// The second one records the first frame it receives after the restart.
#[derive(Clone, Default)]
struct Interrupted {
    opens: Arc<AtomicU32>,
    first: Arc<AtomicU64>,
    latest: Arc<AtomicU64>,
    breaks: Arc<AtomicU64>,
    /// What the last player was made to begin with.
    begins: Arc<AtomicU64>,
}

struct Output {
    room: Interrupted,
    frozen: bool,
    clock: Option<u64>,
}

impl Room for Interrupted {
    type Player = Output;

    fn player(&self, _: u32, buffer: Buffer) -> Option<Output> {
        self.begins.store(buffer.begins as u64, Ordering::Relaxed);
        Some(Output {
            room: self.clone(),
            frozen: self.opens.fetch_add(1, Ordering::Relaxed) == 0,
            clock: None,
        })
    }
}

impl Player for Output {
    fn give(&mut self, packet: Packet) {
        if self.frozen && self.clock.is_some() {
            return;
        }
        if !self.frozen && self.clock.is_none() {
            self.room.first.store(packet.clock, Ordering::Relaxed);
        }
        self.clock = Some(packet.end());
        self.room.latest.store(packet.end(), Ordering::Relaxed);
    }

    fn set_buffer(&mut self, _: Buffer) {}

    fn heard(&self) -> (Option<Moment>, Counts) {
        (
            self.clock.map(|clock| Moment {
                clock,
                ..Moment::default()
            }),
            Counts {
                breaks: self.room.breaks.load(Ordering::Relaxed),
                late: 120,
                repeated: 480,
                skipped: 24,
                held: 512,
                buffer: 960,
                ..Counts::default()
            },
        )
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn frozen_playout_reports_and_restarts_at_the_live_frame() {
    let engine = Engine::default();
    let rig = rig_of(Arc::new(engine.clone()), Arc::clone(&engine.readers), None).await;
    let away = endpoint("127.0.0.1:0", vec![]).await;
    let room = Interrupted::default();
    let task = tokio::spawn(keep(away, rig.address(rig.port()), room.clone(), Arc::new(Listening::default())));
    let mut tick = tokio::time::interval(Duration::from_millis(5));
    let mut started = None;
    let mut reported = false;
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        tick.tick().await;
        let made = engine.made.fetch_add(240, Ordering::Relaxed);
        if room.latest.load(Ordering::Relaxed) != 0 {
            started.get_or_insert_with(Instant::now);
        }
        for listener in rig.home.listeners() {
            if let Some(r) = listener.report {
                assert_eq!((r.late, r.repeated, r.skipped, r.held, r.buffer), (120, 480, 24, 512, 960));
                // Force a break just after a report. Five seconds is too late.
                room.breaks.store(1, Ordering::Relaxed);
                reported |= r.breaks == 1;
            }
        }
        let first = room.first.load(Ordering::Relaxed);
        if first != 0 && room.latest.load(Ordering::Relaxed) > first + 480 {
            let elapsed = started.unwrap().elapsed();
            println!("recovered after {elapsed:?}, {} frames behind", made.saturating_sub(first));
            assert!(elapsed < Duration::from_millis(2100));
            assert!(made.saturating_sub(first) < 4800);
            assert_eq!(
                room.begins.load(Ordering::Relaxed),
                960,
                "with the reserve the first one had learned"
            );
            assert!(reported);
            break;
        }
        assert!(Instant::now() < until);
    }
    task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_older_home_only_gets_version_two_messages() {
    use sound_stream::message::{Home as Say, Listener};
    let home = endpoint("127.0.0.1:0", vec![SOUND.to_vec()]).await;
    let addr = EndpointAddr::new(home.id()).with_ip_addr(home.bound_sockets()[0]);
    let away = endpoint("127.0.0.1:0", vec![]).await;
    let task = tokio::spawn(keep(away, addr, Quiet, Arc::new(Listening::default())));
    let legacy = async {
        let connection = home.accept().await.unwrap().await.unwrap();
        let (mut send, recv) = connection.accept_bi().await.unwrap();
        let mut messages = crate::wire::Messages::new(recv);
        let mut out = Vec::new();
        Say::Opened { rate: 48000 }.write(Depth::Float, &mut out);
        Say::Sound(packet(0, 240)).write(Depth::Float, &mut out);
        let mut echoes = 0;
        let mut heard = false;
        while echoes < 4 {
            let bytes = messages.next(16).await.unwrap().unwrap();
            match Listener::read(bytes).unwrap() {
                Listener::Send { .. } => {}
                Listener::Heard { .. } => heard = true,
                Listener::Asked { number } => {
                    echoes += 1;
                    Say::Clock { number, clock: 1240 }.write(Depth::Float, &mut out);
                }
                Listener::Report(_) => panic!("old home received an extension"),
            }
            send.write_all(&out).await.unwrap();
            out.clear();
        }
        assert!(heard);
    };
    tokio::time::timeout(Duration::from_secs(10), legacy).await.unwrap();
    task.abort();
}
