//! The relay's rules, with no socket, thread or clock: devices link,
//! relink, talk and drop; agents list them and send them requests; time
//! passes. Which, in what order and how long between come from the seed
//! (`SEED=<n>` re-runs one case, `ITERATIONS=<n>` tries more), and after
//! every step the table says what a simple model of it says. The relay's
//! own tests (`crate::tests`) run it over real sockets.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
    time::Duration,
};

use deterministic::{ManualClock, Rng, Seed};
use serde_json::{Value, json};

use super::table::{ACCESS_OFF, Heard, Outgoing, Table};
use crate::{Access, Device, Platform};

/// How long an offline device stays listed, in seconds.
const KEEP: u64 = 60;
/// The owner's devices; `other` has one of its own.
const DEVICES: [&str; 3] = ["stage", "booth", "phone"];
/// Seconds since 1970 when the run starts.
const EPOCH: u64 = 1_800_000_000;

/// A connection: what was written to it, and whether it is still open.
#[derive(Clone, Default)]
struct Conn {
    written: Rc<RefCell<Vec<Value>>>,
    open: Rc<Cell<bool>>,
}

fn device(id: &str, access: Access) -> Device {
    Device {
        id: id.into(),
        name: format!("Ignition on {id}"),
        platform: Platform::Desktop,
        app: "Ignition".into(),
        version: String::new(),
        access,
        open: Value::Null,
        online: false,
        seen: 0,
    }
}

/// What the table should say about one device.
#[derive(Debug, Clone, PartialEq)]
struct Expected {
    session: u64,
    online: bool,
    seen: u64,
}

struct World {
    table: Table<Conn, u64>,
    clock: ManualClock,
    /// The owner's devices the relay should know, by id.
    model: BTreeMap<&'static str, Expected>,
    /// Every connection each device opened, newest last.
    conns: BTreeMap<&'static str, Vec<(u64, Conn)>>,
}

impl World {
    fn now(&self) -> u64 {
        EPOCH + self.clock.now().as_secs()
    }

    fn link(&mut self, id: &'static str) {
        let conn = Conn {
            open: Rc::new(Cell::new(true)),
            ..Conn::default()
        };
        let now = self.now();
        let session = self
            .table
            .register("owner", device(id, Access::Control), conn.clone(), now)
            .expect("a control device links");
        self.model.insert(
            id,
            Expected {
                session,
                online: true,
                seen: now,
            },
        );
        self.conns.entry(id).or_default().push((session, conn));
    }

    /// A frame on one of `id`'s connections, the newest or an older one.
    fn frame(&mut self, id: &'static str, rng: &mut Rng) {
        let Some(conns) = self.conns.get(id) else { return };
        let (session, conn) = conns[rng.index(conns.len())].clone();
        if !conn.open.get() {
            return;
        }
        let now = self.now();
        let heard = self.table.heard("owner", id, session, &json!({ "open": { "song": "Alive" } }), now);
        match self.model.get_mut(id).filter(|expected| expected.session == session) {
            Some(expected) => {
                assert!(matches!(heard, Heard::Noted), "{id}'s own link is heard");
                expected.seen = now;
            }
            None => {
                assert!(matches!(heard, Heard::Superseded), "{id}'s replaced link ends");
                conn.open.set(false);
            }
        }
    }

    /// One of `id`'s connections closes.
    fn close(&mut self, id: &'static str, rng: &mut Rng) {
        let Some(conns) = self.conns.get(id) else { return };
        let (session, conn) = conns[rng.index(conns.len())].clone();
        if !conn.open.replace(false) {
            return;
        }
        let now = self.now();
        self.table.gone("owner", id, session, now);
        if let Some(expected) = self.model.get_mut(id).filter(|expected| expected.session == session) {
            expected.online = false;
            expected.seen = now;
        }
    }

    /// The list says who is online, and keeps the offline for KEEP seconds.
    fn list(&mut self) {
        let now = self.now();
        self.model.retain(|_, expected| expected.online || now - expected.seen < KEEP);
        let listed: BTreeMap<String, (bool, u64)> = self
            .table
            .list("owner", KEEP, now)
            .into_iter()
            .map(|device| (device.id, (device.online, device.seen)))
            .collect();
        let expected: BTreeMap<String, (bool, u64)> = self
            .model
            .iter()
            .map(|(id, expected)| ((*id).to_owned(), (expected.online, expected.seen)))
            .collect();
        assert_eq!(listed, expected, "the owner's list at {now}");
        assert!(
            self.table.list("other", KEEP, now).iter().all(|device| device.id == "theirs"),
            "another user sees only their own"
        );
    }

    /// An agent of the owner's sends `to` a request; a device online
    /// answers it.
    fn request(&mut self, to: &'static str, request_number: u64) {
        let now = self.now();
        let request = json!({ "op": { "name": "transport_play", "effect": "changes" } });
        let send = Outgoing {
            user: "owner",
            to,
            request: &request,
            effect: "changes",
            what: "transport_play",
        };
        let sent = self.table.send(send, request_number, now, |conn, text| {
            conn.open.get() && {
                conn.written.borrow_mut().push(serde_json::from_str(&text).expect("JSON"));
                true
            }
        });
        // Only listing forgets a device gone too long, so the model is the table's.
        let expected = self.model.get(to).cloned();
        match (sent, expected) {
            (Err(fault), None) => assert_eq!(fault["class"], "not_found", "{to} unknown: {fault}"),
            (Err(fault), Some(expected)) => {
                assert!(!expected.online, "{to} is online, yet: {fault}");
                assert_eq!(fault["class"], "unavailable");
                assert!(
                    fault["message"]
                        .as_str()
                        .unwrap_or_default()
                        .contains(&format!("{} s ago", now - expected.seen)),
                    "{fault}"
                );
            }
            (Ok(n), Some(expected)) => {
                assert!(expected.online, "{to} answered while offline");
                let conn = &self.conns[to]
                    .iter()
                    .find(|(session, _)| *session == expected.session)
                    .expect("its link")
                    .1;
                let written = conn.written.borrow().last().cloned().expect("the request went to its newest link");
                assert_eq!(written["id"], n);
                match self
                    .table
                    .heard("owner", to, expected.session, &json!({ "id": n, "ok": true }), now)
                {
                    Heard::Answer(waiter) => assert_eq!(waiter, request_number, "the answer reaches who asked"),
                    _ => panic!("{to}'s answer to {n} had nobody waiting"),
                }
                self.model.get_mut(to).expect("listed").seen = now;
            }
            (Ok(n), None) => panic!("request {n} sent to {to}, which the relay shouldn't know"),
        }
    }
}

fn explore(seed: Seed) {
    let mut world = World {
        table: Table::default(),
        clock: ManualClock::new(),
        model: BTreeMap::new(),
        conns: BTreeMap::new(),
    };
    world
        .table
        .register("other", device("theirs", Access::Control), Conn::default(), EPOCH)
        .expect("links");
    let mut rng = seed.rng();
    for step in 0..400 {
        let id = DEVICES[rng.index(DEVICES.len())];
        match rng.below(6) {
            0 => world.link(id),
            1 => world.frame(id, &mut rng),
            2 => world.close(id, &mut rng),
            3 => world.clock.advance(Duration::from_secs(rng.below(2 * KEEP))),
            4 => world.list(),
            _ => world.request(id, step),
        }
    }
    world.list();
}

deterministic::test! {
    iterations = 64;
    fn the_relay_lists_and_routes_as_its_devices_come_and_go(seed) {
        explore(seed);
    }
}

#[test]
fn another_users_device_is_not_found_and_an_off_device_never_links() {
    let mut table: Table<Conn, u64> = Table::default();
    table
        .register("other", device("theirs", Access::Control), Conn::default(), EPOCH)
        .expect("links");
    let request = json!({});
    let send = Outgoing {
        user: "owner",
        to: "theirs",
        request: &request,
        effect: "reads",
        what: "look",
    };
    let fault = table.send(send, 1, EPOCH, |_, _| true).expect_err("not the owner's");
    assert_eq!(fault["class"], "not_found");
    assert_eq!(
        table.register("owner", device("off", Access::Off), Conn::default(), EPOCH),
        Err(ACCESS_OFF)
    );
}

#[test]
fn a_read_only_device_is_sent_reads_and_refused_changes() {
    let mut table: Table<Conn, u64> = Table::default();
    let conn = Conn {
        open: Rc::new(Cell::new(true)),
        ..Conn::default()
    };
    table
        .register("owner", device("booth", Access::Read), conn.clone(), EPOCH)
        .expect("links");
    let request = json!({ "look": {} });
    let deliver = |conn: &Conn, _: String| conn.open.get();
    assert!(
        table
            .send(
                Outgoing {
                    user: "owner",
                    to: "booth",
                    request: &request,
                    effect: "reads",
                    what: "look"
                },
                1,
                EPOCH,
                deliver
            )
            .is_ok()
    );
    let refused = table.send(
        Outgoing {
            user: "owner",
            to: "booth",
            request: &request,
            effect: "changes",
            what: "transport_play",
        },
        2,
        EPOCH,
        deliver,
    );
    assert_eq!(refused.expect_err("a change")["class"], "not_allowed");
}
