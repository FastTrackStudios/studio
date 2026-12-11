use super::*;

#[derive(Serialize)]
#[serde(tag = "place", rename_all = "snake_case")]
enum Place {
    Track { track: usize },
}

#[test]
fn what_wasnt_carried_keeps_its_json_and_its_words() {
    let entry = NotCarried::of(&Place::Track { track: 2 }, &"tempo", &"track 2: its tempo");
    assert_eq!(entry.place, serde_json::json!({ "place": "track", "track": 2 }));
    assert_eq!(entry.what, serde_json::json!("tempo"));
    assert_eq!(entry.to_string(), "track 2: its tempo");
}
