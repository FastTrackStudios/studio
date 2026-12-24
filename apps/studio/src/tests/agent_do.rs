//! `studio do`'s arguments: `field=value` words, and a JSON object given as it is.

use serde_json::json;

use crate::agent::fields;

fn words(given: &[&str]) -> Vec<String> {
    given.iter().map(|word| (*word).to_owned()).collect()
}

#[test]
fn a_json_object_given_bare_is_its_fields_not_dropped() {
    assert_eq!(fields(&words(&["id=1", "gain=0.5"])), json!({"id": 1, "gain": 0.5}));
    assert_eq!(
        fields(&words(&[r#"{"owner": {"track": 1}, "layer": "Main"}"#])),
        json!({"owner": {"track": 1}, "layer": "Main"}),
        "as --json would"
    );
    assert_eq!(
        fields(&words(&[r#"{"a": "b=c"}"#, "d=2"])),
        json!({"a": "b=c", "d": 2}),
        "an object with an = in it is still an object; words beside it add to it"
    );
    assert_eq!(fields(&words(&["{}"])), json!({}));
}
