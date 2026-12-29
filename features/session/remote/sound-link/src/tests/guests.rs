//! Whoever has a link hears the mix, and that's all anyone gets of it.

use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use iroh::{Endpoint, EndpointAddr, SecretKey, TransportAddr};
use listen_link::{Fresh, Given, Hears, Links, Wanted};
use sound_stream::{Depth, Packet, message::From};
use tokio::task::JoinHandle;

use super::link::{Whole, endpoint, packet};
use crate::{
    LISTEN, LinkError, SOUND,
    away::{Called, Ear, Heard, Mouth, listen},
    device::{Reach, open_to_guests},
    guests::{Guests, IsTheirs},
};

/// How far the clock guests are told is from this machine's.
const APART: u32 = 77_000;

struct Rig {
    guests: Guests,
    readers: Arc<AtomicU32>,
    link: Given,
    at: TransportAddr,
    answering: JoinHandle<()>,
}

/// A link to a mix of `packets`, for `most` at a time, `password` asked for.
async fn rig(packets: u64, most: usize, password: Option<&str>) -> Rig {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).expect("after 1970");
    rig_from(now.as_secs(), packets, most, password).await
}

/// The same, given out at `now` seconds since 1970.
async fn rig_from(now: u64, packets: u64, most: usize, password: Option<&str>) -> Rig {
    rig_of(Arc::new(|_| true), now, packets, most, password).await
}

/// The same, letting hear what `is_theirs`.
async fn rig_of(is_theirs: IsTheirs, now: u64, packets: u64, most: usize, password: Option<&str>) -> Rig {
    let key = SecretKey::generate();
    let fresh = Fresh {
        endpoint: key.to_bytes(),
        home: *key.public().as_bytes(),
        secret: [7; 16],
    };
    let wanted = Wanted {
        label: "For the singer".into(),
        hears: Hears::Everything,
        password: password.map(str::to_owned),
        lasts: None,
    };
    let link = Links::default().give(&wanted, fresh, now).expect("a link").clone();
    let from = Reach::From("127.0.0.1:0".parse().expect("an address"));
    let endpoint = open_to_guests(key, &from).await.expect("an endpoint");
    let readers = Arc::new(AtomicU32::new(0));
    let whole = Whole {
        packets,
        readers: Arc::clone(&readers),
    };
    let guests = Guests::new(Arc::new(whole), is_theirs, link.clone(), most, APART);
    let at = TransportAddr::Ip(endpoint.bound_sockets()[0]);
    Rig {
        answering: tokio::spawn(guests.clone().answer(endpoint)),
        guests,
        readers,
        link,
        at,
    }
}

impl Rig {
    fn address(&self) -> EndpointAddr {
        EndpointAddr::from_parts(SecretKey::from_bytes(&self.link.endpoint).public(), [self.at.clone()])
    }

    async fn listen(&self, away: &Endpoint, password: &str) -> Result<(Ear, Mouth), LinkError> {
        let called = Called::by_link(away, &self.link.invitation(), password, self.at.clone())?;
        listen(away, called, Depth::Float, |_| From::default()).await
    }
}

async fn away() -> Endpoint {
    endpoint("127.0.0.1:0", vec![]).await
}

/// The next `frames` frames, and what's said with them.
async fn hears(ear: &mut Ear, frames: usize) -> Packet {
    let mut all: Option<Packet> = None;
    while all.as_ref().map_or(0, Packet::frames) < frames {
        let Ok(Some(Heard::Sound(more))) = ear.next().await else {
            panic!("no more sound")
        };
        match &mut all {
            None => all = Some(more),
            Some(all) => {
                assert_eq!(all.end(), more.clock);
                all.samples.extend(more.samples);
                all.places.extend(more.places);
            }
        }
    }
    all.expect("some")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn whoever_has_the_link_hears_the_mix_and_not_where_the_song_is() {
    let rig = rig(100, 2, Some("green tea")).await;
    let (mut ear, _mouth) = rig.listen(&away().await, "green tea ").await.expect("let in");
    let heard = hears(&mut ear, 100 * 240).await;
    let sent: Vec<f32> = (0..100).flat_map(|n| packet(n, 240).samples).collect();
    assert!(
        heard.samples.iter().zip(&sent).all(|(a, b)| a.to_bits() == b.to_bits()),
        "bit for bit"
    );
    assert_eq!(heard.samples.len(), sent.len());
    assert_eq!(heard.clock, 1_000 + u64::from(APART), "not how long that machine has been on");
    let places: Vec<_> = heard.places.iter().map(|place| (place.position, place.rate)).collect();
    assert_eq!(places, [(0., 1.)], "nor where its song is");
    assert_eq!(rig.guests.listeners().len(), 1);
}

/// What isn't theirs is another song: from the packet it begins in to the one
/// it ends in, not a sample of it leaves, and they're told that they wait.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_song_that_isnt_theirs_is_silence_to_the_last_sample() {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).expect("after 1970").as_secs();
    let begins = |n: u64| 1_000 + n * 240;
    let another = begins(30)..begins(70);
    let is_theirs = Arc::new(move |clock| !another.contains(&clock));
    let rig = rig_of(is_theirs, now, 100, 2, None).await;
    let (mut ear, _mouth) = rig.listen(&away().await, "").await.expect("let in");
    let heard = hears(&mut ear, 100 * 240).await;
    let sent: Vec<f32> = (0..100).flat_map(|n| packet(n, 240).samples).collect();
    let (from, to) = (30 * 480, 70 * 480);
    assert!(sent[from..to].iter().any(|sample| *sample != 0.), "or this proves nothing");
    assert!(
        heard.samples[from..to].iter().all(|sample| sample.to_bits() == 0),
        "none of the other song"
    );
    for theirs in [0..from, to..100 * 480] {
        assert_eq!(heard.samples[theirs.clone()], sent[theirs], "and all of theirs");
    }
    let apart = u64::from(APART);
    let places: Vec<_> = heard.places.iter().map(|place| (place.clock - apart, place.rate)).collect();
    assert_eq!(places, [(begins(0), 1.), (begins(30), 0.), (begins(70), 1.)]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nobody_comes_in_without_the_link_and_its_password() {
    let rig = rig(100, 2, Some("green tea")).await;
    let (one, two) = (away().await, away().await);
    let started = Instant::now();
    let (first, second) = tokio::join!(rig.listen(&one, "Green tea"), rig.listen(&two, ""));
    assert_eq!(first.map(|_| ()), Err(LinkError::NotLetIn));
    assert_eq!(second.map(|_| ()), Err(LinkError::NotLetIn));
    assert!(started.elapsed() >= Duration::from_secs(2), "one try a second, whoever tries");
    // Somebody else's proof, overheard; nothing; one too long.
    let overheard = rig.link.invitation().key("green tea").proof(one.id().as_bytes(), &rig.link.home);
    for shown in [&overheard[..], &[], &[0; 33]] {
        let connection = two.connect(rig.address(), LISTEN).await.expect("there's a door");
        let mut showing = connection.open_uni().await.expect("a stream");
        // It may have hung up already.
        let _: Result<(), _> = showing.write_all(shown).await;
        let _: Result<(), _> = showing.finish();
        let sound = async { connection.accept_uni().await.is_err() && connection.accept_bi().await.is_err() };
        assert!(sound.await, "not a byte");
    }
    assert_eq!((rig.readers.load(Ordering::Relaxed), rig.guests.listeners().len()), (0, 0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_link_answers_nothing_but_the_sound() {
    let rig = rig(3_000, 2, None).await;
    let away = away().await;
    // Everything else a machine answers its owner's others, as named there.
    let others: [&[u8]; 6] = [
        SOUND,
        b"fts/session/document/1",
        b"fts/session/desk/1",
        b"fts/session/pairing/1",
        b"iroh-ping/0",
        b"h3",
    ];
    for other in others {
        assert!(
            away.connect(rig.address(), other).await.is_err(),
            "{}",
            String::from_utf8_lossy(other)
        );
    }
    // Let in, and then says what a session's window or a desk's would.
    let good = endpoint("127.0.0.1:0", vec![]).await;
    let (mut ear, _mouth) = rig.listen(&good, "").await.expect("let in");
    let said: [&[u8]; 4] = [
        br#"{"say":"transport","action":"play"}"#,
        &[8, 0, 0, 0, b'{', b'"', b'a', b's', b'k', b'"', b':', b'0'],
        &[1, 0, 0, 0, 3],
        &[0xff; 64],
    ];
    for bytes in said {
        let (mut heard, mouth) = rig.listen(&away, "").await.expect("let in");
        mouth.raw(bytes).await;
        // Home hangs up.
        while matches!(heard.next().await, Ok(Some(_))) {}
    }
    // No stream but the two, and what's thrown at it goes nowhere.
    let (_heard, mouth) = rig.listen(&away, "").await.expect("let in");
    let soon = Duration::from_millis(300);
    let (two_way, one_way) = tokio::join!(
        tokio::time::timeout(soon, mouth.line().open_bi()),
        tokio::time::timeout(soon, mouth.line().open_uni()),
    );
    assert!(two_way.is_err() && one_way.is_err(), "no other stream");
    for _ in 0..1_000 {
        let _: Result<(), _> = mouth.line().send_datagram(vec![0; 1_000].into());
    }
    hears(&mut ear, 3_000 * 240).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_link_that_ends_is_over_at_once_for_everyone() {
    let rig = rig(10, 2, None).await;
    let away = away().await;
    let (mut ear, _mouth) = rig.listen(&away, "").await.expect("let in");
    hears(&mut ear, 10 * 240).await;
    rig.guests.end();
    assert_eq!(ear.next().await.map(|_| ()), Err(LinkError::Over));
    tokio::time::timeout(Duration::from_secs(5), rig.answering)
        .await
        .expect("at once")
        .expect("no panic");
    assert_eq!((rig.readers.load(Ordering::Relaxed), rig.guests.listeners().len()), (0, 0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_link_answered_anew_isnt_said_to_be_over() {
    let rig = rig(10, 2, None).await;
    let away = away().await;
    let (mut ear, _mouth) = rig.listen(&away, "").await.expect("let in");
    hears(&mut ear, 10 * 240).await;
    rig.guests.move_on();
    let why = ear.next().await.map(|_| ()).expect_err("cut off");
    assert!(matches!(why, LinkError::Dropped { .. }), "{why:?}: it's called again");
    // Ended meanwhile, it stays so.
    rig.guests.end();
    rig.guests.move_on();
    tokio::time::timeout(Duration::from_secs(5), rig.guests.ended())
        .await
        .expect("at once");
}

/// A computer that slept past a link's time looks at the clock before it lets
/// anybody in by it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nobody_comes_in_by_a_link_whose_time_is_up() {
    let rig = rig_from(0, 10, 2, None).await;
    assert_eq!(rig.listen(&away().await, "").await.map(|_| ()), Err(LinkError::Over));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_more_than_may_listen_is_told_so_and_comes_in_once_there_is_room() {
    let rig = rig(10, 1, None).await;
    let (one, two) = (away().await, away().await);
    let first = rig.listen(&one, "").await.expect("let in");
    assert_eq!(rig.listen(&two, "").await.map(|_| ()), Err(LinkError::Full));
    drop(first);
    one.close().await;
    let room = async { while rig.listen(&two, "").await.is_err() {} };
    tokio::time::timeout(Duration::from_secs(20), room).await.expect("room");
}
