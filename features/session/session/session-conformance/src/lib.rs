//! The session contract's promises for a [`SessionHost`], as tests every
//! host runs: session actions do what [`Session::apply`] says and a refused
//! one changes nothing; presence goes in and out and is gone with its
//! device; roles and following keep their rules; the sync lock is `sync`'s
//! `Hold` rule; the connection is `carrier`'s rule, and reaches nothing
//! beyond 127.0.0.1.
//!
//! A host is checked through a [`Rig`] that makes one, alone and able to
//! share (a real host starts a relay on 127.0.0.1; the fake only says so).
//! Nothing sleeps. An implementation runs them all with one line:
//!
//! ```ignore
//! session_conformance::suite!(MyRig::default);
//! ```

use carrier::{CarrierError, Connection, ConnectionAction, Invite};
use session::{
    Author, DeviceId, DeviceKind, PersonId, PersonKind, Pointer, Presence, Role, Session, SessionAction, SessionError, SessionHost,
};
use sync::{SyncAction, SyncError};

/// One kind of host under test.
pub trait Rig {
    type Host: SessionHost;

    /// A new host, alone, whose `share` works.
    fn host(&mut self) -> Self::Host;
}

/// A person on their own device.
fn author(person: u64) -> Author {
    Author {
        person: PersonId(person),
        device: DeviceId(100 + person),
    }
}

fn join(name: &str, role: Role) -> SessionAction {
    SessionAction::Join {
        name: name.into(),
        kind: PersonKind::Human,
        role,
        device: DeviceKind::Desktop,
        at_ms: 0.0,
    }
}

/// Run `script` on the host and on the contract's rule side by side: each
/// answer and the session after it the same.
fn alongside<H: SessionHost>(host: &H, script: &[(Author, SessionAction)]) {
    let mut rule = host.session();
    for (n, (by, action)) in script.iter().enumerate() {
        let expected = rule.apply(*by, action);
        let got = host.act(*by, action.clone());
        assert_eq!(got.clone(), expected.clone().map(drop), "step {n}: {action:?} by {by:?}");
        if let Ok(next) = expected {
            rule = next;
        }
        assert_eq!(host.session(), rule, "step {n}: the session after {action:?}");
    }
}

/// People join, take roles, rename, play together and leave as
/// [`Session::apply`] says, and what it refuses the host refuses.
pub fn session_actions_do_what_the_rule_says<R: Rig>(mut rig: R) {
    let host = rig.host();
    let (cody, carter, guest) = (author(1), author(2), author(3));
    alongside(
        &host,
        &[
            (cody, join("Cody", Role::Leader)),
            (carter, join("Carter", Role::Member)),
            (guest, join("Guest", Role::Guest)),
            (carter, join("Carter again", Role::Member)),
            (carter, SessionAction::Rename { name: "Carter W".into() }),
            (guest, SessionAction::SetTogether { together: true }),
            (carter, SessionAction::SetTogether { together: true }),
            (cody, SessionAction::SetTogether { together: true }),
            (
                carter,
                SessionAction::SetRole {
                    person: PersonId(3),
                    role: Role::Member,
                },
            ),
            (
                cody,
                SessionAction::SetRole {
                    person: PersonId(2),
                    role: Role::Leader,
                },
            ),
            (
                carter,
                SessionAction::Seat {
                    person: PersonId(3),
                    seat: Some(session::Seat {
                        id: "bass".into(),
                        name: "Bass".into(),
                    }),
                },
            ),
            (
                cody,
                SessionAction::Seat {
                    person: PersonId(2),
                    seat: None,
                },
            ),
            (author(9), SessionAction::Leave),
            (guest, SessionAction::Leave),
        ],
    );
    let session = host.session();
    assert_eq!(session.leader(), Some(PersonId(2)), "the lead handed over");
    assert!(session.person(PersonId(3)).is_none(), "the guest left");
}

/// A refused action leaves the session exactly as it was.
pub fn a_refused_action_changes_nothing<R: Rig>(mut rig: R) {
    let host = rig.host();
    host.act(author(1), join("Cody", Role::Leader)).expect("joins");
    let before = host.session();
    assert_eq!(
        host.act(author(2), join("Carter", Role::Leader)),
        Err(SessionError::LeaderAlreadyHere { leader: PersonId(1) })
    );
    assert_eq!(
        host.act(author(1), SessionAction::Rename { name: " ".into() }),
        Err(SessionError::NoName)
    );
    assert_eq!(
        host.act(author(1), SessionAction::Follow { whom: Some(PersonId(1)) }),
        Err(SessionError::FollowingThemselves)
    );
    assert_eq!(host.session(), before);
}

/// Presence goes in with its device and is gone with it: nothing of it
/// stays once its person has left.
pub fn presence_goes_in_and_out_with_its_device<R: Rig>(mut rig: R) {
    let host = rig.host();
    let cody = author(1);
    host.act(cody, join("Cody", Role::Member)).expect("joins");
    let presence = Presence {
        pointer: Some(Pointer {
            seconds: 12.5,
            track: None,
            tool: timeline::Tool::Razor,
            down: 0.5,
        }),
        ..Presence::default()
    };
    host.act(
        cody,
        SessionAction::SetPresence {
            presence: presence.clone(),
            at_ms: 40.0,
        },
    )
    .expect("their presence");
    assert_eq!(host.session().device(cody).map(|device| device.presence.clone()), Some(presence));
    host.act(cody, SessionAction::Leave).expect("leaves");
    assert_eq!(host.session(), Session::default(), "nothing of them stays");
}

/// Following: whom each follows, never themselves, never round in a circle.
pub fn following_keeps_its_rules<R: Rig>(mut rig: R) {
    let host = rig.host();
    let (a, b, c) = (author(1), author(2), author(3));
    alongside(
        &host,
        &[
            (a, join("A", Role::Member)),
            (b, join("B", Role::Member)),
            (c, join("C", Role::Member)),
            (a, SessionAction::Follow { whom: Some(PersonId(2)) }),
            (b, SessionAction::Follow { whom: Some(PersonId(3)) }),
            (c, SessionAction::Follow { whom: Some(PersonId(1)) }),
            (c, SessionAction::Follow { whom: Some(PersonId(9)) }),
            (a, SessionAction::Follow { whom: None }),
            (c, SessionAction::Follow { whom: Some(PersonId(1)) }),
        ],
    );
    assert_eq!(host.session().follows(PersonId(3)), Some(PersonId(1)));
}

/// The lock is `sync`'s rule: once, then refused; unlocked, then refused.
pub fn the_lock_keeps_syncs_rule<R: Rig>(mut rig: R) {
    let host = rig.host();
    assert_eq!(host.held(), (false, 0, 0));
    assert_eq!(host.sync(SyncAction::Unlock), Err(SyncError::NotLocked));
    host.sync(SyncAction::Lock).expect("locks");
    assert!(host.held().0);
    assert_eq!(host.sync(SyncAction::Lock), Err(SyncError::AlreadyLocked));
    host.sync(SyncAction::Unlock).expect("unlocks");
    assert_eq!(host.held(), (false, 0, 0));
}

/// The connection is `carrier`'s rule, a refusal kept as the last error;
/// and an invite reaches nothing beyond 127.0.0.1.
pub fn the_connection_keeps_its_rule_and_stays_on_this_machine<R: Rig>(mut rig: R) {
    let host = rig.host();
    assert_eq!(host.status().connection, Connection::Alone);
    assert_eq!(host.connect(ConnectionAction::Disconnect), Err(CarrierError::NotConnected));
    for elsewhere in ["192.168.1.20:4100", "example.com:4100", "127.0.0.2:4100"] {
        let tried = host.connect(ConnectionAction::Connect {
            invite: Invite(elsewhere.into()),
        });
        assert_eq!(tried, Err(CarrierError::NotLoopback), "{elsewhere}");
    }
    assert_eq!(host.status().last_error, Some(CarrierError::NotLoopback));
    assert_eq!(host.status().connection, Connection::Alone);
    host.connect(ConnectionAction::Share).expect("shares");
    assert_eq!(host.status().connection, Connection::Sharing);
    assert_eq!(host.status().last_error, None, "the error is forgotten on success");
    assert_eq!(host.connect(ConnectionAction::Share), Err(CarrierError::AlreadyConnected));
    host.connect(ConnectionAction::Disconnect).expect("stops sharing");
    assert_eq!(host.status().connection, Connection::Alone);
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`. Give it a way to make a rig: `Fn() -> impl Rig`.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The session contract's promises for a host (`session-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn session_actions_do_what_the_rule_says() {
                $crate::session_actions_do_what_the_rule_says(($new)());
            }

            #[test]
            fn a_refused_action_changes_nothing() {
                $crate::a_refused_action_changes_nothing(($new)());
            }

            #[test]
            fn presence_goes_in_and_out_with_its_device() {
                $crate::presence_goes_in_and_out_with_its_device(($new)());
            }

            #[test]
            fn following_keeps_its_rules() {
                $crate::following_keeps_its_rules(($new)());
            }

            #[test]
            fn the_lock_keeps_syncs_rule() {
                $crate::the_lock_keeps_syncs_rule(($new)());
            }

            #[test]
            fn the_connection_keeps_its_rule_and_stays_on_this_machine() {
                $crate::the_connection_keeps_its_rule_and_stays_on_this_machine(($new)());
            }
        }
    };
}
