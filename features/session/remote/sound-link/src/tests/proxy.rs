//! A bad line, in this process: what's sent to one side comes out of the
//! other later, or never. Home is on IPv4 and the listener on IPv6, so
//! neither can find a way around it. Nothing of the system's is changed.

use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};

use tokio::{
    net::UdpSocket,
    task::JoinSet,
    time::{Instant, sleep_until},
};

/// How bad.
#[derive(Debug, Clone, Copy, Default)]
pub struct Bad {
    /// Datagrams lost in ten thousand, each way.
    pub lost: u64,
    /// One way.
    pub delay: Duration,
    /// Up to this much more, for each datagram by itself.
    pub jitter: Duration,
}

pub struct Proxy {
    /// Where the listener finds home.
    pub address: SocketAddr,
    _tasks: JoinSet<()>,
}

/// Numbers that look random and are the same every run.
pub struct Dice(pub u64);

impl Dice {
    pub fn roll(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

pub async fn proxy(home: SocketAddr, bad: Bad, seed: u64) -> Proxy {
    let away = Arc::new(UdpSocket::bind("[::1]:0").await.expect("a port"));
    let near = Arc::new(UdpSocket::bind("127.0.0.1:0").await.expect("a port"));
    let address = away.local_addr().expect("an address");
    let listener = Arc::new(Mutex::new(None));
    let mut tasks = JoinSet::new();
    let (a, n, l) = (Arc::clone(&away), Arc::clone(&near), Arc::clone(&listener));
    tasks.spawn(async move {
        let mut line = Way {
            bad,
            dice: Dice(seed),
            tasks: JoinSet::new(),
        };
        let mut bytes = vec![0; 65_536];
        while let Ok((length, from)) = a.recv_from(&mut bytes).await {
            *l.lock().expect("whole") = Some(from);
            line.pass(&n, &bytes[..length], home);
        }
    });
    tasks.spawn(async move {
        let mut line = Way {
            bad,
            dice: Dice(!seed),
            tasks: JoinSet::new(),
        };
        let mut bytes = vec![0; 65_536];
        while let Ok((length, _)) = near.recv_from(&mut bytes).await {
            let to = *listener.lock().expect("whole");
            if let Some(to) = to {
                line.pass(&away, &bytes[..length], to);
            }
        }
    });
    Proxy { address, _tasks: tasks }
}

struct Way {
    bad: Bad,
    dice: Dice,
    tasks: JoinSet<()>,
}

impl Way {
    fn pass(&mut self, socket: &Arc<UdpSocket>, bytes: &[u8], to: SocketAddr) {
        while self.tasks.try_join_next().is_some() {}
        if self.dice.roll() % 10_000 < self.bad.lost {
            return;
        }
        let jitter = self.bad.jitter.mul_f64((self.dice.roll() % 1_000) as f64 / 1_000.0);
        let due = Instant::now() + self.bad.delay + jitter;
        let (socket, bytes) = (Arc::clone(socket), bytes.to_vec());
        self.tasks.spawn(async move {
            sleep_until(due).await;
            // A datagram that can't be sent is one more that's lost.
            let _: std::io::Result<usize> = socket.send_to(&bytes, to).await;
        });
    }
}
