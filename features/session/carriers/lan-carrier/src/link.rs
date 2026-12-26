//! A peer that stays joined: [`Link`] dials the relay at a name and port
//! (`voyager.local:47710`), and whenever the connection ends dials again,
//! after 0.5 s, then 1, 2 and every 5 s (the devices doc's backoff), until
//! dropped. A refusal (a wrong pass) stops it until [`Link::retry`]: a pass
//! doesn't come right by waiting. Between connections it's a carrier with
//! no peers: what's sent is refused ([`CarrierError::Closed`]), and what was
//! known of the old connection's peers is told as `Left`, then `Joined`
//! again on the next.

use std::{
    net::ToSocketAddrs,
    sync::{Arc, Condvar, Mutex, PoisonError},
    thread,
    time::Duration,
};

use carrier::{Carrier, CarrierError, Event, PeerId, Refusal, To};

use crate::peer::{JoinError, LanCarrier, join_with};
use crate::{Traffic, guard, pass::Pass, wire::MAX_MESSAGE};

/// How long between tries, by how many have failed in a row.
const BACKOFF_MS: [u64; 4] = [500, 1_000, 2_000, 5_000];
/// How often a joined link looks whether its connection has ended.
const WATCH: Duration = Duration::from_millis(100);
/// How long after a refusal it's dialled again: another machine may have
/// had the address for a while.
const REFUSED_AGAIN: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 10 });

/// Where a link stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkState {
    /// Dialling: how many tries have failed in a row, and the last's why.
    Connecting { failed: u32, why: Option<String> },
    /// Joined.
    Up,
    /// Turned away (the pass): no more tries until [`Link::retry`].
    Refused(Refusal),
}

struct Shared {
    carrier: Option<LanCarrier>,
    state: LinkState,
    /// What the ended connections said last (their peers gone).
    events: Vec<Event>,
    stop: bool,
    retry: bool,
}

/// A peer that rejoins the relay at its address by itself. Clones are the
/// same link (one to send through, one to read its state); dropping the
/// last is leaving.
#[derive(Clone)]
pub struct Link {
    me: PeerId,
    shared: Arc<(Mutex<Shared>, Condvar)>,
    _last: Arc<Leave>,
}

/// Stops the link's thread and leaves when the last clone goes.
struct Leave(Arc<(Mutex<Shared>, Condvar)>);

impl Link {
    /// Join the relay at `address` (`host:port`) as `me` with `pass`, and
    /// keep joined.
    ///
    /// # Errors
    /// No thread to dial from.
    pub fn open(address: &str, me: PeerId, pass: Pass) -> std::io::Result<Link> {
        Link::open_with(address, me, pass, Traffic::default())
    }

    /// The same, counting in `traffic`.
    ///
    /// # Errors
    /// As [`Link::open`].
    pub fn open_with(address: &str, me: PeerId, pass: Pass, traffic: Traffic) -> std::io::Result<Link> {
        let shared = Arc::new((
            Mutex::new(Shared {
                carrier: None,
                state: LinkState::Connecting { failed: 0, why: None },
                events: Vec::new(),
                stop: false,
                retry: false,
            }),
            Condvar::new(),
        ));
        let (keeping, address) = (shared.clone(), address.to_owned());
        thread::Builder::new()
            .name("lan link".into())
            .spawn(move || keep(&keeping, &address, me, &pass, &traffic))?;
        Ok(Link {
            me,
            _last: Arc::new(Leave(shared.clone())),
            shared,
        })
    }

    /// The same, joined by the time it returns: a host's own seat at the
    /// relay it has just started, taken again whenever it's lost (the
    /// computer slept, a stall past [`crate::SILENCE`]).
    ///
    /// # Errors
    /// Not let in, or not `within` that long.
    pub fn open_joined(address: &str, me: PeerId, pass: Pass, within: Duration) -> Result<Link, JoinError> {
        let link = Link::open(address, me, pass).map_err(|why| JoinError::Io(why.to_string()))?;
        let by = std::time::Instant::now() + within;
        loop {
            match link.state() {
                LinkState::Up => return Ok(link),
                LinkState::Refused(why) => return Err(JoinError::Refused(why)),
                LinkState::Connecting { why, .. } if std::time::Instant::now() >= by => {
                    return Err(JoinError::Io(why.unwrap_or_else(|| "no answer".into())));
                }
                LinkState::Connecting { .. } => thread::sleep(Duration::from_millis(2)),
            }
        }
    }

    /// Where it stands now.
    #[must_use]
    pub fn state(&self) -> LinkState {
        guard(&self.shared.0).state.clone()
    }

    /// Dial again now: after a refusal (a new pass), or to skip the wait.
    pub fn retry(&self) {
        guard(&self.shared.0).retry = true;
        self.shared.1.notify_all();
    }

    /// Drop the connection as if the network had (a test of reconnecting).
    pub fn cut(&self) {
        let mut shared = guard(&self.shared.0);
        if let Some(carrier) = shared.carrier.take() {
            let mut events = carrier.receive();
            events.extend(carrier.peers().into_iter().map(|peer| Event::Left { peer }));
            shared.events.extend(events);
            shared.state = LinkState::Connecting {
                failed: 0,
                why: Some("cut".into()),
            };
        }
        self.shared.1.notify_all();
    }
}

/// `address`'s machines, each dialled until one lets this peer in.
fn dial(address: &str, me: PeerId, pass: &Pass, traffic: &Traffic) -> Result<LanCarrier, JoinError> {
    let addrs = address
        .to_socket_addrs()
        .map_err(|why| JoinError::Io(format!("{address}: {why}")))?;
    let mut last = JoinError::Io(format!("{address}: no address"));
    for addr in addrs {
        match join_with(addr, me, pass, traffic.clone()) {
            Ok(carrier) => return Ok(carrier),
            // Another machine of that name may be the one.
            Err(refused @ JoinError::Refused(_)) => last = refused,
            Err(why) if matches!(last, JoinError::Io(_)) => last = why,
            Err(_) => {}
        }
    }
    Err(last)
}

fn keep(shared: &Arc<(Mutex<Shared>, Condvar)>, address: &str, me: PeerId, pass: &Pass, traffic: &Traffic) {
    let (lock, wake) = (&shared.0, &shared.1);
    loop {
        let wait = {
            let mut now = guard(lock);
            if now.stop {
                return;
            }
            if now.carrier.as_ref().is_some_and(LanCarrier::is_closed) {
                let ended = now.carrier.take().map(|carrier| carrier.receive()).unwrap_or_default();
                now.events.extend(ended);
                now.state = LinkState::Connecting {
                    failed: 0,
                    why: Some("the connection ended".into()),
                };
            }
            if now.carrier.is_some() {
                // Joined: nothing to try again.
                now.retry = false;
            }
            match (&now.state, now.carrier.is_some(), now.retry) {
                (_, true, _) => Some(WATCH),
                (LinkState::Refused(_), false, false) => Some(REFUSED_AGAIN),
                _ => None,
            }
        };
        if let Some(wait) = wait {
            let now = guard(lock);
            let (mut now, waited) = wake
                .wait_timeout_while(now, wait, |now| {
                    !now.stop && !now.retry && !now.carrier.as_ref().is_some_and(LanCarrier::is_closed)
                })
                .unwrap_or_else(PoisonError::into_inner);
            if waited.timed_out() && matches!(now.state, LinkState::Refused(_)) {
                now.retry = true;
            }
            continue;
        }
        let dialled = dial(address, me, pass, traffic);
        let mut now = guard(lock);
        now.retry = false;
        if now.stop {
            return;
        }
        let backoff = match dialled {
            Ok(carrier) => {
                now.carrier = Some(carrier);
                now.state = LinkState::Up;
                continue;
            }
            Err(JoinError::Refused(reason)) => {
                now.state = LinkState::Refused(reason);
                continue;
            }
            Err(JoinError::Io(why)) => {
                let failed = match &now.state {
                    LinkState::Connecting { failed, .. } => failed + 1,
                    LinkState::Up | LinkState::Refused(_) => 1,
                };
                now.state = LinkState::Connecting { failed, why: Some(why) };
                BACKOFF_MS[(failed as usize).saturating_sub(1).min(BACKOFF_MS.len() - 1)]
            }
        };
        drop(
            wake.wait_timeout_while(now, Duration::from_millis(backoff), |now| !now.stop && !now.retry)
                .unwrap_or_else(PoisonError::into_inner),
        );
    }
}

impl Drop for Leave {
    fn drop(&mut self) {
        let mut shared = guard(&self.0.0);
        shared.stop = true;
        shared.carrier = None;
        drop(shared);
        self.0.1.notify_all();
    }
}

impl Carrier for Link {
    fn me(&self) -> PeerId {
        self.me
    }

    fn peers(&self) -> Vec<PeerId> {
        guard(&self.shared.0).carrier.as_ref().map(Carrier::peers).unwrap_or_default()
    }

    fn max_message(&self) -> usize {
        MAX_MESSAGE
    }

    fn send(&self, to: To, bytes: Vec<u8>) -> Result<(), CarrierError> {
        match guard(&self.shared.0).carrier.as_ref() {
            Some(carrier) => carrier.send(to, bytes),
            None => Err(CarrierError::Closed),
        }
    }

    fn receive(&self) -> Vec<Event> {
        let mut shared = guard(&self.shared.0);
        let mut events = std::mem::take(&mut shared.events);
        if let Some(carrier) = shared.carrier.as_ref() {
            events.extend(carrier.receive());
        }
        events
    }
}
