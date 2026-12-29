use std::cell::RefCell;

use serde_json::json;

use super::*;

fn me() -> Me {
    Me {
        server: "https://auth.example.test/".into(),
        key: "ab".repeat(32),
        name: "The\nDesk ".into(),
        kind: "linux".into(),
        relay: "https://relay.example.test".into(),
    }
}

/// What was signed, and the ask it's in.
fn asked(ask: impl Fn(Sign) -> Ask) -> (String, Ask) {
    let signed = RefCell::default();
    let ask = ask(&|text| {
        *signed.borrow_mut() = String::from_utf8(text.to_vec()).unwrap();
        [0xa5; 64]
    });
    (signed.into_inner(), ask)
}

#[test]
fn a_request_is_signed_with_the_server_the_call_and_all_it_says() {
    let me = me();
    let key = &me.key;
    let (signed, ask) = asked(|sign| me.introduce(sign, 7));
    assert_eq!(
        signed,
        format!(
            "fts-auth device proof 1\nhttps://auth.example.test\n/auth/devices/app/introduce\nsession\n{key}\n7\nTheDesk\nlinux\nhttps://relay.example.test"
        )
    );
    let proof = json!({"app": "session", "key": key, "at": 7, "signature": "a5".repeat(64)});
    assert_eq!(
        ask.body,
        json!({
            "device": {"name": "TheDesk", "platform": "linux", "relay_url": "https://relay.example.test"},
            "proof": proof,
        })
    );

    let (signed, ask) = asked(|sign| me.list(sign, 8));
    assert_eq!(
        signed,
        format!("fts-auth device proof 1\nhttps://auth.example.test\n/auth/devices/app/list\nsession\n{key}\n8")
    );
    assert_eq!(ask.path, "/auth/devices/app/list");

    let (signed, ask) = asked(|sign| me.remove("cd", sign, 9));
    assert!(
        signed.contains("\n/auth/devices/app/remove\nsession\n") && signed.ends_with("\n9\ncd"),
        "{signed}"
    );
    assert_eq!(ask.body["key"], "cd");
}

#[test]
fn a_list_is_read_whole_or_not_at_all() {
    let mut body = json!({
        "account": "ann",
        "devices": [
            {"key": "AB", "name": "Desk", "platform": "linux", "relay_url": null,
             "added_at": "2026-12-28T10:00:00.5Z", "last_seen_at": "2026-12-28T10:00:01Z"},
        ],
    });
    let devices = answered(Some((200, body.clone()))).unwrap();
    assert_eq!(devices.account, "ann");
    let [desk] = devices.listed.as_slice() else { panic!("{devices:?}") };
    assert_eq!((desk.key.as_str(), desk.name.as_str(), desk.kind.as_str()), ("ab", "Desk", "linux"));
    assert_eq!(desk.since % 1000, 500);

    body["devices"][0]["added_at"] = "yesterday".into();
    assert!(matches!(answered(Some((200, body))), Err(Refused::Other { .. })));
    assert!(matches!(
        answered(Some((200, json!({"account": "ann"})))),
        Err(Refused::Other { .. })
    ));
}

#[test]
fn only_a_clear_no_takes_a_device_off() {
    let said = |status, code: &str| answered(Some((status, json!({"code": code, "message": "no"})))).unwrap_err();
    assert_eq!(said(403, "permission_denied"), Refused::NotOnAccount);
    assert_eq!(said(403, "permission_denied").at_introduction(), Refused::Unconfirmed);
    assert_eq!(said(403, "verification_required"), Refused::LogInAgain);
    assert_eq!(answered(None).unwrap_err(), Refused::Unreachable);
    // A server that's down, a proxy's own page, one without the calls.
    assert_eq!(said(502, "internal"), Refused::Unreachable);
    assert_eq!(
        answered(Some((403, Value::Null))).unwrap_err().to_string(),
        "the account server refused: no reason given (403)"
    );
    assert_eq!(answered(Some((404, Value::Null))).unwrap_err(), Refused::NotThereYet);
}

#[test]
fn no_two_requests_have_one_time() {
    let mut clock = Clock::default();
    assert_eq!([clock.next(5), clock.next(5), clock.next(3), clock.next(9)], [5, 6, 7, 9]);
}

#[test]
fn the_server_is_asked_before_a_stranger_or_after_a_while_but_never_flooded() {
    let ago = |seconds| Some(std::time::Duration::from_secs(seconds));
    assert!(asking::first(false, ago(10), ago(10)), "a stranger may be on the account by now");
    assert!(!asking::first(true, ago(10), ago(10)), "a known one was on it a moment ago");
    assert!(asking::first(true, ago(31), ago(31)), "it may have been taken off");
    assert!(asking::first(true, None, None), "nothing was heard since the app opened");
    for known in [true, false] {
        assert!(!asking::first(known, ago(1), None), "however many call");
    }
}
