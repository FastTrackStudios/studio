use super::*;
use alloc::vec;

/// Standing by, and asked to take over by itself.
fn stand_by() -> Standby {
    let main = Some(" stage-left ".to_string());
    let mut here = Standby::default().apply(&StandbyAction::StandBy { main }, false).unwrap();
    here.settings.automatic = true;
    here
}

const HEARD: Link = Link::Heard { behind_ms: Some(0.2) };

#[test]
fn it_takes_over_once_main_has_been_quiet_for_as_long_as_was_set() {
    let here = stand_by();
    assert_eq!((here.role, here.settings.main.as_str()), (Role::Standby, "stage-left"));
    assert!(here.is_held());
    let here = here.hears(HEARD).hears(Link::Quiet { ms: 999 });
    assert_eq!(here.role, Role::Standby);
    let here = here.hears(Link::Quiet { ms: 1_000 });
    assert_eq!(
        here.role,
        Role::TookOver {
            why: Why::Quiet { ms: 1_000 }
        }
    );
    assert!(!here.is_held());
    assert_eq!(
        here.hears(HEARD).role,
        here.role,
        "Main back, the show stays here until it's given back"
    );
}

#[test]
fn main_never_heard_or_takeovers_by_hand_only_take_nothing_over() {
    let here = stand_by().hears(Link::Waiting);
    assert_eq!(here.hears(Link::Trouble { why: "the pass".into() }).role, Role::Standby);
    let by_hand = StandbyAction::SetPolicy {
        automatic: false,
        quiet_ms: 2_000,
        tone: None,
    };
    let here = here.apply(&by_hand, true).unwrap().hears(Link::Quiet { ms: 9_000 });
    assert_eq!(here.role, Role::Standby);
    assert!(!StandbySettings::default().automatic, "a press, unless somebody asked for more");
    let here = here.apply(&StandbyAction::TakeOver, true).unwrap();
    assert_eq!(here.role, Role::TookOver { why: Why::Asked });
}

#[test]
fn it_is_given_back_only_stopped_and_to_a_main_that_is_heard() {
    let over = stand_by().hears(HEARD).apply(&StandbyAction::TakeOver, true).unwrap();
    let back = |here: &Standby, playing| here.apply(&StandbyAction::GiveBack, playing);
    assert_eq!(back(&over, true), Err(StandbyError::Playing));
    let quiet = over.hears(Link::Quiet { ms: 5_000 });
    assert_eq!(back(&quiet, false), Err(StandbyError::MainNotHeard));
    assert_eq!(back(&over, false).unwrap().role, Role::Standby);
    assert_eq!(back(&stand_by(), false), Err(StandbyError::NotTakenOver));
}

#[test]
fn what_makes_no_sense_is_refused() {
    let alone = Standby::default();
    let by = |main: Option<&str>| StandbyAction::StandBy {
        main: main.map(Into::into),
    };
    assert_eq!(alone.apply(&by(None), false), Err(StandbyError::NoMain));
    assert_eq!(alone.apply(&by(Some("  ")), false), Err(StandbyError::NoMain));
    assert_eq!(alone.apply(&by(Some("main")), true), Err(StandbyError::Playing));
    assert_eq!(alone.apply(&StandbyAction::TakeOver, false), Err(StandbyError::NotStandingBy));
    let policy = |quiet_ms, tone| StandbyAction::SetPolicy {
        automatic: true,
        quiet_ms,
        tone,
    };
    let refused = alone.apply(&policy(100, None), false);
    assert!(matches!(refused, Err(StandbyError::BadQuiet { quiet_ms: 100, .. })));
    assert_eq!(alone.apply(&policy(1_000, Some(0)), false), Err(StandbyError::BadTone));
    assert_eq!(alone.hears(HEARD), alone, "alone, nobody is listened to");
}

/// The one before is stood by for again without its address, from the start.
#[test]
fn standing_alone_plays_on_and_remembers_main() {
    let alone = stand_by().hears(HEARD).apply(&StandbyAction::StandAlone, true).unwrap();
    assert_eq!((alone.role, &alone.link), (Role::Alone, &Link::Waiting));
    let again = alone.apply(&StandbyAction::StandBy { main: None }, false).unwrap();
    assert_eq!((again.settings.main.as_str(), again.turn), ("stage-left", 2));
}

/// A switcher that hears the tone stop goes to the other computer: a
/// standby that sent one of its own would hide that.
#[test]
fn the_tone_is_sent_by_the_computer_that_has_the_show() {
    let tone = StandbyAction::SetPolicy {
        automatic: true,
        quiet_ms: 1_000,
        tone: Some(8),
    };
    let here = Standby::default().apply(&tone, false).unwrap();
    assert_eq!(here.tone(), Some(8));
    let here = here.apply(&StandbyAction::StandBy { main: Some("main".into()) }, false).unwrap();
    assert_eq!(here.tone(), None);
    assert_eq!(here.apply(&StandbyAction::TakeOver, true).unwrap().tone(), Some(8));
}

#[test]
fn it_reads_as_it_was_written() {
    let mut here = stand_by().hears(Link::Quiet { ms: 1_200 });
    here.files = Files::Differ {
        songs: vec!["Second".into()],
    };
    let text = serde_json::to_string(&here).unwrap();
    let read: Standby = serde_json::from_str(&text).unwrap();
    assert_eq!(read, Standby { turn: 0, ..here });
}
