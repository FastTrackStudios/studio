//! The link over the fake carrier: a press made on the controller reaches
//! the desk's busk and its state comes back; asks travel and a page's own
//! don't; a controller that comes (again) gets everything whole; a dropped
//! desk reads Lost and refuses presses; the clock offset and the round
//! trip from the pings.

use std::sync::Arc;

use carrier::{CarrierRef, PeerId};
use carrier_fake::FakeNetwork;
use launcher_model::busk::{Busk, BuskPress, Change, Hold};
use launcher_model::desk::{DeskPress, PhoneDesk};
use launcher_model::live_fx::{FxItem, LightAsk, Tagged};
use launcher_model::navigation::Tab;

use super::*;

const PHONE: PeerId = PeerId(42);

fn pair(network: &FakeNetwork) -> (DeskHost, DeskLink) {
    let host: CarrierRef = Arc::new(network.join(DESK));
    let phone: CarrierRef = Arc::new(network.join(PHONE));
    (DeskHost::new(host), DeskLink::new(phone))
}

fn desk() -> PhoneDesk {
    PhoneDesk {
        levels: vec!["Calm".into(), "Lift".into(), "Peak".into()],
        points: vec!["Vocal".into()],
        ..PhoneDesk::default()
    }
}

/// What the desk's app does with what it heard: presses pressed on its busk.
fn apply(host: &mut DeskHost, busk: &mut Busk, now: f64) -> Vec<Heard> {
    let heard = host.poll(now);
    for each in &heard {
        if let Heard::Press { press, .. } = each {
            busk.press(press.clone());
        }
    }
    host.publish_busk(busk, now);
    heard
}

#[test]
fn a_press_on_the_phone_plays_on_the_desk_and_its_state_comes_back() {
    let network = FakeNetwork::new();
    let (mut host, mut phone) = pair(&network);
    let mut busk = Busk::default();
    host.poll(0.0);
    host.publish_busk(&busk, 0.0);
    host.publish_desk(&desk());
    phone.poll(5.0);
    assert_eq!(phone.busk(), Some(&busk), "the phone shows the desk's busk");
    assert_eq!(phone.desk(), Some(&desk()));

    phone.press(BuskPress::Hold(Hold::BlackOut)).expect("sent");
    let item = FxItem::Effect("strobe hit".into());
    phone
        .press(BuskPress::Hit {
            item: Some(Tagged {
                item: item.clone(),
                tags: vec!["hit".into()],
            }),
            at: 1_000.0,
        })
        .expect("sent");
    let heard = apply(&mut host, &mut busk, 1_000.0);
    assert_eq!(heard.len(), 2, "both presses, in order: {heard:?}");
    assert_eq!(busk.hold, Some(Hold::BlackOut));
    assert_eq!(busk.hit, Some(item));
    phone.poll(1_010.0);
    assert_eq!(phone.busk(), Some(&busk), "what the desk did is what the phone shows");
}

#[test]
fn asks_travel_and_a_pages_own_dont() {
    let network = FakeNetwork::new();
    let (mut host, mut phone) = pair(&network);
    host.poll(0.0);
    phone.poll(0.0);
    phone.ask(LightAsk::AutoGo).expect("sent");
    phone.ask(LightAsk::FromLibrary("cinematic-hang".into())).expect("sent");
    phone.ask(LightAsk::Open(Tab::Looks)).expect("stays here");
    phone.ask(LightAsk::Drives(Vec::new())).expect("stays here");
    let asks: Vec<LightAsk> = host
        .poll(1.0)
        .into_iter()
        .filter_map(|heard| match heard {
            Heard::Ask { ask, from } => {
                assert_eq!(from, PHONE);
                Some(ask)
            }
            Heard::Press { .. } => None,
        })
        .collect();
    assert_eq!(asks, [LightAsk::AutoGo, LightAsk::FromLibrary("cinematic-hang".into())]);
}

#[test]
fn a_controller_that_comes_back_gets_everything_whole() {
    let network = FakeNetwork::new();
    let host: CarrierRef = Arc::new(network.join(DESK));
    let mut host = DeskHost::new(host);
    let mut busk = Busk::default();
    busk.energy = 0.8;
    let first: CarrierRef = Arc::new(network.join(PHONE));
    let mut phone = DeskLink::new(first);
    host.poll(0.0);
    assert!(host.wants_desk());
    host.publish_busk(&busk, 0.0);
    host.publish_desk(&desk());
    assert!(!host.wants_desk());
    phone.poll(1.0);
    assert!(phone.busk().is_some());
    drop(phone);
    host.poll(2.0);
    assert_eq!(host.controllers(), 0, "gone");
    // Back, nothing changed on the desk since: it's sent again, to it.
    let again: CarrierRef = Arc::new(network.join(PHONE));
    let mut phone = DeskLink::new(again);
    host.poll(3.0);
    assert_eq!(host.controllers(), 1);
    assert!(host.wants_desk());
    host.publish_busk(&busk, 3.0);
    host.publish_desk(&desk());
    let changed = phone.poll(4.0);
    assert!(changed.busk && changed.desk);
    assert_eq!(phone.busk().map(|b| b.energy), Some(0.8));
}

#[test]
fn a_desk_gone_reads_lost_and_refuses_presses_rather_than_queue_them() {
    let network = FakeNetwork::new();
    let host_carrier: CarrierRef = Arc::new(network.join(DESK));
    let mut host = DeskHost::new(host_carrier.clone());
    let phone: CarrierRef = Arc::new(network.join(PHONE));
    let mut phone = DeskLink::new(phone);
    assert_eq!(phone.status(0.0), Status::Waiting);
    phone.poll(0.0);
    host.poll(10.0);
    phone.poll(20.0);
    assert_eq!(phone.status(20.0), Status::Up { rtt_ms: 20.0 });
    assert_eq!(phone.offset(), 0.0, "the desk's clock read halfway");
    assert_eq!(phone.status(1_500.0), Status::Late { quiet_ms: 1_480.0 });
    drop(host);
    drop(host_carrier);
    phone.poll(1_600.0);
    assert!(matches!(phone.status(1_600.0), Status::Lost { .. }));
    assert_eq!(phone.press(BuskPress::Go), Err(LinkError::NotConnected));
}

#[test]
fn the_offset_is_the_quickest_round_trips() {
    let network = FakeNetwork::new();
    let (mut host, mut phone) = pair(&network);
    // The desk's clock is 5 s ahead. A slow trip first (its answer late),
    // then a quick one: the quick one's offset is kept.
    phone.poll(0.0);
    host.poll(5_000.0 + 90.0);
    phone.poll(200.0);
    phone.poll(1_000.0);
    host.poll(6_000.0 + 5.0);
    phone.poll(1_010.0);
    assert_eq!(phone.offset(), 5_000.0);
    assert_eq!(phone.status(1_010.0), Status::Up { rtt_ms: 10.0 });
}

#[test]
fn the_busk_goes_when_it_changes_no_faster_than_the_gap_and_on_a_heartbeat() {
    let network = FakeNetwork::new();
    let (mut host, mut phone) = pair(&network);
    let mut busk = Busk::default();
    host.poll(0.0);
    host.publish_busk(&busk, 0.0);
    assert!(phone.poll(1.0).busk);
    busk.energy = 0.9;
    host.publish_busk(&busk, 20.0);
    assert!(!phone.poll(21.0).busk, "too soon after the last");
    host.publish_busk(&busk, 60.0);
    assert!(phone.poll(61.0).busk, "after the gap");
    host.publish_busk(&busk, 500.0);
    phone.poll(501.0);
    host.publish_busk(&busk, 1_100.0);
    let quiet = phone.status(1_101.0);
    phone.poll(1_101.0);
    assert!(matches!(quiet, Status::Up { .. } | Status::Waiting | Status::Late { .. }));
    assert!(
        matches!(phone.status(1_102.0), Status::Up { .. } | Status::Waiting),
        "the heartbeat is heard"
    );
}

#[test]
fn the_chip_says_who_and_how_well() {
    assert_eq!(
        chip(Status::Up { rtt_ms: 12.4 }, "voyager"),
        ("Lights · voyager ● 12 ms".to_owned(), Dot::Green)
    );
    assert_eq!(
        chip(Status::Lost { quiet_ms: 4_200.0 }, "voyager"),
        ("Lights · voyager ● lost 4 s".to_owned(), Dot::Red)
    );
    assert_eq!(chip(Status::Waiting, "voyager").1, Dot::Grey);
    assert_eq!(chip(Status::Late { quiet_ms: 1_200.0 }, "voyager").1, Dot::Amber);
}

#[test]
fn a_busk_travels_in_a_few_kilobytes() {
    let bytes = encode(&ToController::Busk(Box::default()));
    assert!(bytes.len() < 16 * 1024, "{} bytes", bytes.len());
    let back: ToController = serde_json::from_slice(&bytes).expect("reads back");
    assert_eq!(back, ToController::Busk(Box::default()));
}

/// Its Wi-Fi gone with STOP GROOVE and a hit held: neither stays on.
#[test]
fn a_controller_gone_lets_go_of_what_it_held() {
    let network = FakeNetwork::new();
    let (mut host, mut phone) = pair(&network);
    let mut busk = Busk::default();
    let white = Tagged {
        item: FxItem::Effect("white".into()),
        tags: Vec::new(),
    };
    apply(&mut host, &mut busk, 0.0);
    phone.poll(1.0);
    phone.press(BuskPress::Fill(Some(white.item.clone()))).unwrap();
    phone.press(BuskPress::Fill(None)).unwrap();
    phone
        .press(BuskPress::Hit {
            item: Some(white),
            at: 2.0,
        })
        .unwrap();
    phone.press(BuskPress::Groove { down: true, at: 2.0 }).unwrap();
    apply(&mut host, &mut busk, 3.0);
    assert!(busk.hit.is_some() && busk.groove.is_some());
    drop(phone);
    let heard = apply(&mut host, &mut busk, 4.0);
    assert_eq!(heard.len(), 2, "not the fill it let go of itself: {heard:?}");
    assert!(busk.hit.is_none() && busk.groove.is_none());
}

/// Two controllers holding a hit: the one it was taken from letting go leaves
/// the other's playing.
#[test]
fn letting_go_of_a_hit_another_took_leaves_it_held() {
    let network = FakeNetwork::new();
    let (mut host, mut first) = pair(&network);
    let second: CarrierRef = Arc::new(network.join(PeerId(PHONE.0 + 1)));
    let mut second = DeskLink::new(second);
    let mut busk = Busk::default();
    let hit = |name: &str| BuskPress::Hit {
        item: Some(Tagged {
            item: FxItem::Effect(name.into()),
            tags: Vec::new(),
        }),
        at: 2.0,
    };
    apply(&mut host, &mut busk, 0.0);
    first.poll(1.0);
    second.poll(1.0);
    first.press(hit("white")).unwrap();
    apply(&mut host, &mut busk, 2.0);
    second.press(hit("red")).unwrap();
    apply(&mut host, &mut busk, 2.0);
    first.press(BuskPress::Hit { item: None, at: 3.0 }).unwrap();
    assert!(apply(&mut host, &mut busk, 3.0).is_empty());
    assert!(busk.hit.is_some(), "the second finger is still down");
    second.press(BuskPress::Hit { item: None, at: 4.0 }).unwrap();
    apply(&mut host, &mut busk, 4.0);
    assert!(busk.hit.is_none());
    // Latched on the first, tapped off on the second, which never held it.
    first.press(hit("white")).unwrap();
    second.press(BuskPress::Hit { item: None, at: 6.0 }).unwrap();
    apply(&mut host, &mut busk, 6.0);
    assert!(busk.hit.is_none());
}

/// A hit held on a phone, another held at the desk itself: the phone's finger
/// lifting leaves the desk's. A build that ended by itself isn't the phone's
/// to end when it's gone, and an ending it held takes nothing else with it.
#[test]
fn a_phone_lets_go_only_of_what_is_its_still() {
    let network = FakeNetwork::new();
    let (mut host, mut phone) = pair(&network);
    let mut busk = Busk::default();
    let tagged = |name: &str| Tagged {
        item: FxItem::Effect(name.into()),
        tags: Vec::new(),
    };
    let hit = |name: &str| BuskPress::Hit {
        item: Some(tagged(name)),
        at: 2.0,
    };
    apply(&mut host, &mut busk, 0.0);
    phone.poll(1.0);
    phone.press(hit("white")).unwrap();
    apply(&mut host, &mut busk, 2.0);
    busk.press(hit("red"));
    apply(&mut host, &mut busk, 3.0);
    phone.press(BuskPress::Hit { item: None, at: 4.0 }).unwrap();
    assert!(apply(&mut host, &mut busk, 4.0).is_empty());
    assert_eq!(busk.hit, Some(FxItem::Effect("red".into())));
    phone.press(BuskPress::Groove { down: true, at: 5.0 }).unwrap();
    apply(&mut host, &mut busk, 5.0);
    busk.press(BuskPress::Groove { down: false, at: 6.0 });
    apply(&mut host, &mut busk, 6.0);
    busk.press(BuskPress::Groove { down: true, at: 7.0 });
    phone.press(BuskPress::Groove { down: false, at: 7.5 }).unwrap();
    assert!(apply(&mut host, &mut busk, 7.5).is_empty(), "its finger lifted at last");
    drop(phone);
    assert!(apply(&mut host, &mut busk, 8.0).is_empty());
    assert!(busk.groove.is_some() && busk.hit.is_some());
}

/// A pad held on a phone whose network changes: it's back under its name
/// before it was missed, and what it held is let go.
#[test]
fn a_phone_back_before_it_was_missed_holds_nothing() {
    let network = FakeNetwork::new();
    let (mut host, mut phone) = pair(&network);
    let mut busk = Busk::default();
    apply(&mut host, &mut busk, 0.0);
    phone.poll(1.0);
    let pad = |down| BuskPress::Land(vec![Change::Desk(vec![DeskPress::Flash { column: 3, entry: 7, down }])]);
    phone.press(pad(true)).unwrap();
    phone.press(BuskPress::Fill(Some(FxItem::Effect("white".into())))).unwrap();
    assert_eq!(apply(&mut host, &mut busk, 2.0).len(), 2);
    let _again = network.join(PHONE);
    let up: Vec<BuskPress> = apply(&mut host, &mut busk, 3.0)
        .into_iter()
        .filter_map(|heard| match heard {
            Heard::Press { press, .. } => Some(press),
            Heard::Ask { .. } => None,
        })
        .collect();
    assert_eq!(up, [pad(false), BuskPress::Fill(None)]);
    assert!(busk.fill.is_none());
}

/// A press made while the lights machine isn't heard is refused, not kept
/// for when the network is back.
#[test]
fn a_press_into_a_stalled_network_is_refused() {
    let network = FakeNetwork::new();
    let (mut host, mut phone) = pair(&network);
    let mut busk = Busk::default();
    apply(&mut host, &mut busk, 0.0);
    phone.poll(1.0);
    phone.poll(LOST_MS);
    assert!(phone.press(BuskPress::Hold(Hold::BlackOut)).is_ok());
    phone.poll(LOST_MS + 2.0);
    assert_eq!(phone.press(BuskPress::Hold(Hold::BlackOut)), Err(LinkError::NotConnected));
    assert_eq!(phone.press(BuskPress::Fill(None)), Ok(()), "a finger lifted goes");
    assert_eq!(phone.ask(LightAsk::AutoGo), Err(LinkError::NotConnected));
}
