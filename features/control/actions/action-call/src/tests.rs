extern crate std;
use std::{string::String, vec, vec::Vec};

use serde::Deserialize;

use super::*;

fn json(text: &str) -> Value {
    serde_json::from_str(text).expect("JSON")
}

#[test]
fn a_call_is_the_action_every_front_end_sends() {
    let call = Call::from_value(json(r#"{"action": "mixer.set_volume", "id": 2, "gain": 0.5}"#)).unwrap();
    assert_eq!(call.name, "mixer.set_volume");
    assert_eq!(call.args.get("id"), Some(&Value::Uint(2)));
    assert_eq!(call.args.get("gain"), Some(&Value::Float(0.5)));
    assert_eq!(
        call.parsed_name(),
        Name {
            contract: Some("mixer"),
            action: "set_volume"
        }
    );
    assert_eq!(
        serde_json::to_value(&call).unwrap(),
        serde_json::json!({"action": "mixer.set_volume", "id": 2, "gain": 0.5})
    );
}

#[test]
fn the_contract_may_travel_beside_the_name() {
    let call = Call::from_value(json(r#"{"contract": "mixer", "action": "set_volume", "gain": 1}"#)).unwrap();
    assert_eq!(call.name, "mixer.set_volume");
    assert!(!call.args.contains_key("contract"));
    let bare = Call::from_value(json(r#"{"action": "play"}"#)).unwrap();
    assert_eq!(
        bare.parsed_name(),
        Name {
            contract: None,
            action: "play"
        }
    );
}

#[test]
fn a_call_needs_an_object_and_a_name() {
    assert_eq!(Call::from_value(json("[1, 2]")), Err(CallError::NotAnObject));
    assert_eq!(Call::from_value(json(r#"{"gain": 1}"#)), Err(CallError::NoName));
    assert_eq!(Call::from_value(json(r#"{"action": 3}"#)), Err(CallError::NoName));
    assert_eq!(Call::from_value(json(r#"{"action": " "}"#)), Err(CallError::NoName));
    assert!(serde_json::from_str::<Call>(r#"{"gain": 1}"#).is_err());
}

#[test]
fn a_value_builds_any_type_as_json_would() {
    #[derive(Debug, PartialEq, Deserialize)]
    #[serde(tag = "action", rename_all = "snake_case")]
    enum Action {
        SetVolume {
            id: Id,
            gain: f64,
            #[serde(default)]
            note: Option<String>,
        },
        Pick {
            ids: Vec<u64>,
            how: How,
        },
        Stop,
    }
    #[derive(Debug, PartialEq, Deserialize)]
    #[serde(untagged)]
    enum Id {
        Track(u64),
        Master(Word),
    }
    #[derive(Debug, PartialEq, Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum Word {
        Master,
    }
    #[derive(Debug, PartialEq, Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum How {
        Add,
    }
    let read = |text: &str| Action::deserialize(json(text));
    assert_eq!(
        read(r#"{"action": "set_volume", "id": 3, "gain": 1}"#),
        Ok(Action::SetVolume {
            id: Id::Track(3),
            gain: 1.0,
            note: None
        })
    );
    assert_eq!(
        read(r#"{"action": "set_volume", "id": "master", "gain": 0.5, "note": "x"}"#),
        Ok(Action::SetVolume {
            id: Id::Master(Word::Master),
            gain: 0.5,
            note: Some("x".into())
        })
    );
    assert_eq!(
        read(r#"{"action": "pick", "ids": [1, 2], "how": "add"}"#),
        Ok(Action::Pick {
            ids: vec![1, 2],
            how: How::Add
        })
    );
    assert_eq!(read(r#"{"action": "stop"}"#), Ok(Action::Stop));
    let wrong = read(r#"{"action": "set_volume", "id": 3}"#).unwrap_err();
    assert!(wrong.0.contains("gain"), "{wrong}");
}

#[test]
fn a_value_goes_back_to_json_as_it_came() {
    let text = r#"{"a":[1,-2,2.5,"x",true,null],"b":{"c":{}}}"#;
    assert_eq!(serde_json::to_string(&json(text)).unwrap(), text);
}
