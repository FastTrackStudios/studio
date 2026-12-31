//! How long the sound takes from one machine to another, and whether it all
//! arrives: what's in PERF.md's "Sound to another machine".
//!
//! ```sh
//! # A bad line made in this process: lost in 10,000, ms, ms, seconds.
//! cargo run --release -p sound-link --example measure -- line 100 40 10 40 [float] [listening]
//! # Two machines: home prints how the other reaches it. `relay` keeps both
//! # to our relay.
//! cargo run --release -p sound-link --example measure -- home 60 [relay]
//! cargo run --release -p sound-link --example measure -- away <id> <address,…> 50 [relay] [float] [listening] [sums]
//! # From nothing to the first sound, ten times over.
//! cargo run --release -p sound-link --example measure -- start <id> <address,…> 10 [relay] [listening]
//! ```
//!
//! The sound is made from its own frame's number, so every sample is
//! checked where it's heard. The listener's device is a thread that takes
//! 128 frames when they're due. On another machine it runs by home's clock,
//! asked for four times a second: two sound cards differ by some
//! hundredths of a percent, a virtual machine's clock wanders by a hundred
//! times that, and it's the line that's measured. Home works the delay out
//! on its own clock.

#[path = "../src/tests/proxy.rs"]
mod proxy;
mod sums;

use std::{
    collections::VecDeque,
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use iroh::{Endpoint, EndpointAddr, EndpointId, RelayUrl, SecretKey};
use sound_link::{
    SOUND,
    away::{Ear, Heard, Mouth, listen},
    device::{OUR_RELAY, Reach, open},
    home::{Home, Mix, Source},
};
use sound_stream::{Buffer, Depth, Packet, Place, Playout, code::round_to_24, message::From};

const RATE: u32 = 48_000;
const BLOCK: usize = 128;

/// Frame `clock` of the sound: two partials and some noise, at 24 bits.
fn frame(clock: u64) -> [f32; 2] {
    let noise = |salt: u64| (proxy::Dice(clock * 2 + salt).roll() as i64 as f64 / i64::MAX as f64) as f32 * 0.003;
    let t = (clock % 48_000) as f32 / 48_000.0;
    let middle = 0.3 * (t * 110.0 * std::f32::consts::TAU).sin() + 0.1 * (t * 1_730.0 * std::f32::consts::TAU).sin();
    [round_to_24(middle + noise(0)), round_to_24(0.9 * middle + noise(1))]
}

/// An engine that began a while ago, in blocks of 256.
struct Live(Instant);

struct Reading {
    began: Instant,
    next: u64,
}

impl Live {
    fn made(began: Instant) -> u64 {
        (began.elapsed().as_secs_f64() * f64::from(RATE)) as u64 / 256 * 256
    }
}

impl Source for Live {
    fn rate(&self) -> u32 {
        RATE
    }

    fn read(&self, back: u64, since: u64) -> Box<dyn Mix> {
        Box::new(Reading {
            began: self.0,
            next: Self::made(self.0).saturating_sub(back).max(since),
        })
    }
}

impl Mix for Reading {
    fn take(&mut self, frames: usize) -> Option<Packet> {
        let clock = self.next;
        if clock + frames as u64 > Live::made(self.began) {
            return None;
        }
        self.next += frames as u64;
        let places = vec![Place {
            clock,
            position: clock as f64,
            rate: 1.0,
        }];
        Some(Packet {
            clock,
            places,
            samples: (clock..self.next).flat_map(frame).collect(),
        })
    }
}

async fn serve(endpoint: Endpoint) -> Home {
    let home = Home::new(Arc::new(Live(Instant::now() - Duration::from_secs(5))), Arc::new(|_| true));
    let answering = home.clone();
    tokio::spawn(async move {
        while let Some(incoming) = endpoint.accept().await {
            let home = answering.clone();
            tokio::spawn(async move {
                if let Ok(connection) = incoming.await {
                    println!("  ended: {:?}", home.answer(connection).await.err().map(|why| why.to_string()));
                }
            });
        }
    });
    home
}

/// Home's device clock, from this machine's: a line through its answers.
struct HomeClock {
    began: Instant,
    /// When each question not answered yet was asked.
    asked: Vec<(u32, Instant)>,
    /// Seconds here, home's frame then, seconds the answer took.
    answers: VecDeque<(f64, f64, f64)>,
}

impl HomeClock {
    fn answered(&mut self, number: u32, clock: u64) {
        let Some(at) = self.asked.iter().position(|asked| asked.0 == number) else {
            return;
        };
        let (_, asked) = self.asked.swap_remove(at);
        let took = asked.elapsed().as_secs_f64();
        self.answers
            .push_back(((asked - self.began).as_secs_f64() + took / 2.0, clock as f64, took));
        // The last fifteen seconds of them.
        if self.answers.len() > 60 {
            self.answers.pop_front();
        }
    }

    /// Home's frame at the start, and its frames a second here: from the
    /// half of the answers that came quickest.
    fn line(&self) -> Option<(f64, f64)> {
        let mut quick: Vec<_> = self.answers.iter().copied().collect();
        quick.sort_by(|a, b| a.2.total_cmp(&b.2));
        quick.truncate(quick.len().div_ceil(2));
        let count = quick.len() as f64;
        let middle = |of: fn(&(f64, f64, f64)) -> f64| quick.iter().map(of).sum::<f64>() / count;
        let (t, h) = (middle(|answer| answer.0), middle(|answer| answer.1));
        let spread: f64 = quick.iter().map(|answer| (answer.0 - t).powi(2)).sum();
        let along: f64 = quick.iter().map(|answer| (answer.0 - t) * (answer.1 - h)).sum();
        (quick.len() > 5).then(|| (h - along / spread * t, along / spread))
    }
}

/// Learn home's clock for five seconds. Sound that arrives meanwhile is
/// let go.
async fn learn(ear: &mut Ear, mouth: &mut Mouth, clock: &mut HomeClock) {
    for number in 0..20 {
        clock.asked.push((number, Instant::now()));
        mouth.ask(number).await.expect("asked");
        let next = Instant::now() + Duration::from_millis(250);
        while let Ok(heard) = tokio::time::timeout_at(next.into(), ear.next()).await {
            if let Heard::Clock { number, clock: home } = heard.expect("the line").expect("home") {
                clock.answered(number, home);
            }
        }
    }
}

/// Listen for `seconds`, and say how it went. With `sums`, what arrived is
/// somebody else's sound: each second's sum is printed, for home's to be
/// held against.
async fn hear(mut ear: Ear, mut mouth: Mouth, seconds: u64, same_clock: bool, sums: bool, buffer: Buffer) -> String {
    let mut clock = HomeClock {
        began: Instant::now(),
        asked: Vec::new(),
        answers: VecDeque::new(),
    };
    let line = Arc::new(Mutex::new((0.0, f64::from(RATE))));
    if !same_clock {
        learn(&mut ear, &mut mouth, &mut clock).await;
        *line.lock().expect("whole") = clock.line().expect("twenty answers");
    }
    let playout = Arc::new(Mutex::new(Playout::new(RATE, buffer)));
    let (heard, stop) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
    let speaker = std::thread::spawn({
        let (playout, heard, stop) = (Arc::clone(&playout), Arc::clone(&heard), Arc::clone(&stop));
        let (line, start) = (Arc::clone(&line), clock.began);
        move || {
            let first = {
                let (at_start, rate) = *line.lock().expect("whole");
                at_start + rate * start.elapsed().as_secs_f64()
            };
            let (began, mut wrong, mut broke, mut before) = (Instant::now(), 0, Vec::new(), 0);
            // A jump ahead is faded over the two blocks after it.
            let (mut skipped, mut fading, mut jumps) = (0, 0, 0);
            for block in 1.. {
                let (at_start, rate) = *line.lock().expect("whole");
                let due = start + Duration::from_secs_f64((first + (block * BLOCK) as f64 - at_start) / rate);
                std::thread::sleep(due.saturating_duration_since(Instant::now()));
                let mut out = [0.0; BLOCK * 2];
                let (played, counts) = {
                    let mut playout = playout.lock().expect("whole");
                    (playout.fill(&mut out), playout.counts())
                };
                if counts.breaks > before {
                    broke.push(began.elapsed().as_secs_f64());
                }
                before = counts.breaks;
                if let Some(clock) = played.clock {
                    heard.store(clock, Ordering::Relaxed);
                }
                fading = usize::saturating_sub(fading, 1);
                if let Some(clock) = played.clock.filter(|_| !sums && fading == 0) {
                    // Sound is at a block's start, silence after it if at all.
                    let sound = out.iter().rposition(|sample| *sample != 0.0).map_or(0, |last| last / 2 + 1);
                    let first = clock + 1 - sound as u64;
                    let same = (first..=clock).flat_map(frame).zip(&out).all(|(a, b)| a.to_bits() == b.to_bits());
                    wrong += u64::from(!same);
                }
                if counts.skipped + counts.repeated > skipped {
                    (skipped, fading, jumps) = (counts.skipped + counts.repeated, 4, jumps + 1);
                }
                if stop.load(Ordering::Relaxed) {
                    return (wrong, broke, jumps);
                }
            }
            unreachable!("it plays until it's stopped")
        }
    });
    let mut said = 0;
    let until = Instant::now() + Duration::from_secs(seconds);
    let mut say = tokio::time::interval(Duration::from_millis(100));
    let (mut bytes, mut now, mut summed) = (0usize, None, sums::Sums::default());
    loop {
        tokio::select! {
            next = ear.next() => match next {
                Ok(Some(Heard::Sound(packet))) => {
                    let mut coded = Vec::new();
                    packet.write(Depth::Bits24, &mut coded);
                    bytes += coded.len();
                    if sums {
                        summed.add(packet.clock, &packet.samples);
                    }
                    playout.lock().expect("whole").arrive(packet);
                }
                Ok(Some(Heard::Clock { number, clock: home })) => {
                    clock.answered(number, home);
                    *line.lock().expect("whole") = clock.line().expect("twenty answers and more");
                }
                ended => { println!("  ended: {ended:?}"); break }
            }
        }
        if futures_ready(&mut say).await {
            let playing = heard.load(Ordering::Relaxed);
            if playing > 0 && mouth.heard(playing).await.is_err() {
                break;
            }
            now = ear.line();
            said += 1;
            if !same_clock && said % 3 == 0 {
                clock.asked.push((said + 100, Instant::now()));
                if mouth.ask(said + 100).await.is_err() {
                    break;
                }
            }
        }
        if Instant::now() > until {
            break;
        }
    }
    let held = playout.lock().expect("whole").held();
    let counts = playout.lock().expect("whole").counts();
    stop.store(true, Ordering::Relaxed);
    let (wrong, broke, jumps) = speaker.join().expect("the speaker");
    let ms = |frames: u64| frames as f64 * 1_000.0 / f64::from(RATE);
    // The buffer learns the line in the first minute.
    let later = broke.iter().filter(|at| **at > 60.0).count();
    let last_break = broke.last().copied().unwrap_or(0.0);
    format!(
        "blocks wrong {wrong}, breaks {} ({later} after the first minute, last at {last_break:.1} s, {:.0} ms in all), lost at home {}, {jumps} jumps ahead of {:.0} ms, {:.1} s heard, held {:.0} ms, {:.2} Mbit/s, {now:?}",
        counts.breaks,
        ms(counts.late),
        counts.lost,
        ms(counts.skipped),
        ms(counts.played) / 1_000.0,
        ms(held as u64),
        bytes as f64 * 8.0 / 1e6 / seconds as f64,
    )
}

/// Whether the interval's time has come, without waiting for it.
async fn futures_ready(interval: &mut tokio::time::Interval) -> bool {
    tokio::time::timeout(Duration::ZERO, interval.tick()).await.is_ok()
}

/// The delay home sees, looked at ten times a second: the middle, and the
/// most, over the last half.
async fn delays(home: &Home, seconds: u64) -> String {
    let mut seen = Vec::new();
    for _ in 0..seconds * 10 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if let Some(delay) = home.listeners().iter().find_map(|listener| listener.delay) {
            seen.push(delay.as_secs_f64() * 1_000.0);
        }
    }
    let mut last = seen.split_off(seen.len() / 2);
    last.sort_by(f64::total_cmp);
    let at = |part: f64| {
        last.get((last.len().saturating_sub(1) as f64 * part) as usize)
            .copied()
            .unwrap_or(f64::NAN)
    };
    let missed: u64 = home.listeners().iter().map(|listener| listener.missed).sum();
    format!("delay {:.0} ms (from {:.0} to {:.0}), missed {missed}", at(0.5), at(0.0), at(1.0))
}

/// Where home is: at our relay, or at `addresses`, comma between.
fn address(id: EndpointId, addresses: &str, relay: bool) -> EndpointAddr {
    let address = EndpointAddr::new(id);
    if relay {
        return address.with_relay_url(OUR_RELAY.parse::<RelayUrl>().expect("an address"));
    }
    addresses
        .split(',')
        .fold(address, |to, at| to.with_ip_addr(at.parse().expect("an address")))
}

#[tokio::main]
async fn main() {
    let said: Vec<String> = std::env::args().skip(1).collect();
    let has = |word: &str| said.iter().any(|said| said == word);
    let number = |at: usize| said.get(at).and_then(|said| said.parse::<u64>().ok()).expect("a number");
    let depth = if has("float") { Depth::Float } else { Depth::Bits24 };
    let reach = if has("relay") {
        Reach::Relayed {
            relays: vec![OUR_RELAY.into()],
        }
    } else {
        Reach::Local
    };
    let buffer = |round_trip: Duration| {
        if has("listening") {
            Buffer::listening(RATE)
        } else {
            Buffer::mixing(RATE, round_trip)
        }
    };
    let from = |round_trip| From {
        back_ms: (buffer(round_trip).begins * 1_000 / RATE as usize) as u32,
        since: 0,
    };
    let here = |ear: &Ear| buffer(ear.line().map_or(Duration::ZERO, |line| line.round_trip));
    let key = SecretKey::generate;
    match said.first().map(String::as_str) {
        Some("line") => {
            // Each end on an address the other can't reach, or iroh would
            // find the way around the bad line.
            let (v4, v6) = (
                Reach::From(SocketAddr::from(([127, 0, 0, 1], 0))),
                Reach::From("[::1]:0".parse().expect("an address")),
            );
            let home = open(key(), &v4, vec![SOUND.to_vec()]).await.expect("home");
            let bad = proxy::Bad {
                lost: number(1),
                delay: Duration::from_millis(number(2)),
                jitter: Duration::from_millis(number(3)),
            };
            let line = proxy::proxy(home.bound_sockets()[0], bad, 1).await;
            let away = open(key(), &v6, vec![]).await.expect("away");
            let address = EndpointAddr::new(home.id()).with_ip_addr(line.address);
            let home = serve(home).await;
            let (ear, mouth) = listen(&away, address, depth, from).await.expect("let in");
            let held = here(&ear);
            let (heard, delays) = tokio::join!(hear(ear, mouth, number(4), true, false, held), delays(&home, number(4)));
            println!("{}: {delays}, {heard}", said.join(" "));
        }
        Some("home") => {
            let endpoint = open(key(), &reach, vec![SOUND.to_vec()]).await.expect("home");
            if has("relay") {
                endpoint.online().await;
            }
            let addresses: Vec<String> = endpoint
                .addr()
                .ip_addrs()
                .filter(|address| address.is_ipv4())
                .map(ToString::to_string)
                .collect();
            println!("{} {}", endpoint.id(), addresses.join(","));
            let home = serve(endpoint).await;
            println!("{}", delays(&home, number(1)).await);
        }
        Some("away") => {
            let id: EndpointId = said[1].parse().expect("an id");
            let endpoint = open(key(), &reach, vec![]).await.expect("away");
            let (ear, mouth) = listen(&endpoint, address(id, &said[2], has("relay")), depth, from)
                .await
                .expect("let in");
            let held = here(&ear);
            println!("{}", hear(ear, mouth, number(3), false, has("sums"), held).await);
            endpoint.close().await;
        }
        Some("start") => {
            let id: EndpointId = said[1].parse().expect("an id");
            for _ in 0..number(3) {
                let began = Instant::now();
                let endpoint = open(key(), &reach, vec![]).await.expect("away");
                let (mut ear, _mouth) = listen(&endpoint, address(id, &said[2], has("relay")), depth, from)
                    .await
                    .expect("let in");
                let let_in = began.elapsed();
                let mut playout = Playout::new(RATE, here(&ear));
                let mut device = tokio::time::interval(Duration::from_secs(1) * BLOCK as u32 / RATE);
                // The first block that has sound in it.
                loop {
                    tokio::select! {
                        heard = ear.next() => if let Heard::Sound(packet) = heard.expect("the line").expect("home") {
                            playout.arrive(packet);
                        },
                        _ = device.tick() => {
                            let mut out = [0.0; BLOCK * 2];
                            playout.fill(&mut out);
                            if out.iter().any(|sample| *sample != 0.0) {
                                break;
                            }
                        }
                    }
                }
                let ms = |time: Duration| time.as_secs_f64() * 1_000.0;
                println!(
                    "let in after {:.0} ms, sound after {:.0} ms, {:?}",
                    ms(let_in),
                    ms(began.elapsed()),
                    ear.line()
                );
                endpoint.close().await;
            }
        }
        _ => eprintln!("line, home, away or start: see the top of examples/measure.rs"),
    }
}
