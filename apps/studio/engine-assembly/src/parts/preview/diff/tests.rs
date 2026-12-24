use serde_json::json;

use super::*;

/// Each thing as `how kind id (in place)`, to compare at a glance.
fn said(before: &Value, after: &Value) -> Vec<String> {
    let how = |how: How| match how {
        How::Removed => "-",
        How::Added => "+",
        How::Changed => "~",
    };
    touched(before, after)
        .iter()
        .map(|thing| match &thing.inside {
            Some(inside) => format!("{}{thing} in {inside}", how(thing.how)),
            None => format!("{}{thing}", how(thing.how)),
        })
        .collect()
}

fn document() -> Value {
    json!({
        "tempo": { "bpm": 120.0 },
        "tracks": [{ "id": 1, "name": "Kick" }, { "id": 2, "name": "Snare Top" }, { "id": 3, "name": "" }],
        "items": [{ "id": 10, "track": 2, "data": { "notes": [{ "id": 1, "pitch": 60 }] } }, { "id": 11, "track": 2 }],
        "effects": [{ "owner": { "track": 2 }, "chain": { "name": "track 2", "lanes": [{ "name": "Main", "blocks": [{ "id": "7", "kind": "eq", "params": { "3": 0.5 } }] }] } }],
        "groups": { "groups": { "1": { "name": "Drums" } }, "ganging": true },
    })
}

#[test]
fn the_same_document_touches_nothing() {
    assert_eq!(touched(&document(), &document()), []);
    assert_eq!(summary(&[]), "changes nothing");
}

#[test]
fn a_thing_added_changed_and_removed_is_named_by_its_kind_id_and_name() {
    let mut after = document();
    after["tracks"] = json!([{ "id": 1, "name": "Kick In" }, { "id": 3, "name": "" }, { "id": 4, "name": "Hat" }]);
    assert_eq!(
        said(&document(), &after),
        ["-track 2 “Snare Top”", "~track 1 “Kick In”", "+track 4 “Hat”"]
    );
}

#[test]
fn a_part_of_the_document_thats_no_thing_is_named_by_itself() {
    let mut after = document();
    after["tempo"]["bpm"] = json!(90.0);
    after["groups"]["ganging"] = json!(false);
    assert_eq!(said(&document(), &after), ["~groups", "~tempo"]);
}

#[test]
fn a_change_deep_in_a_thing_is_the_deepest_things() {
    let mut after = document();
    after["effects"][0]["chain"]["lanes"][0]["blocks"][0]["params"]["3"] = json!(0.6);
    after["items"][0]["data"]["notes"][0]["pitch"] = json!(61);
    assert_eq!(
        said(&document(), &after),
        ["~block 7 in chain track 2, layer Main", "~note 1 in item 10"]
    );
    // The chain's own field is the chain's.
    let mut renamed = document();
    renamed["effects"][0]["chain"]["name"] = json!("Snare");
    assert_eq!(said(&document(), &renamed), ["~chain track 2"]);
}

#[test]
fn a_thing_removed_or_added_brings_what_it_holds_but_an_item_its_notes() {
    let mut after = document();
    after["effects"] = json!([]);
    after["items"] = json!([]);
    let gone = [
        "-chain track 2",
        "-layer Main in chain track 2",
        "-block 7 in chain track 2, layer Main",
        "-item 10",
        "-item 11",
    ];
    assert_eq!(said(&document(), &after), gone);
    let back: Vec<String> = gone.iter().map(|line| line.replacen('-', "+", 1)).collect();
    assert_eq!(said(&after, &document()), back);
}

#[test]
fn a_map_by_number_holds_things_too() {
    let mut after = document();
    after["groups"]["groups"] = json!({ "1": { "name": "Kit" }, "2": { "name": "Keys" } });
    assert_eq!(said(&document(), &after), ["~group 1 “Kit”", "+group 2 “Keys”"]);
    let mut none = document();
    none["groups"]["groups"] = json!({});
    assert_eq!(said(&none, &document()), ["+group 1 “Drums”"]);
}

#[test]
fn a_thing_put_elsewhere_is_the_one_changed() {
    let order = |ids: &[u64]| json!({ "tracks": ids.iter().map(|id| json!({ "id": id })).collect::<Vec<_>>() });
    assert_eq!(said(&order(&[1, 2, 3, 4, 5]), &order(&[1, 4, 2, 3, 5])), ["~track 4"]);
    assert_eq!(said(&order(&[1, 2, 3]), &order(&[3, 2, 1])).len(), 2, "the fewest moves");
    // Removing one moves nobody.
    assert_eq!(said(&order(&[1, 2, 3]), &order(&[2, 3])), ["-track 1"]);
}

#[test]
fn the_summary_says_one_by_its_name_and_many_by_how_many() {
    let mut after = document();
    after["tracks"] = json!([{ "id": 1, "name": "Kick" }, { "id": 3, "name": "" }]);
    after["items"] = json!([]);
    after["tempo"]["bpm"] = json!(90.0);
    assert_eq!(
        summary(&touched(&document(), &after)),
        "removes track 2 “Snare Top” and 2 items; changes tempo"
    );
}

#[test]
fn the_summary_leaves_out_what_only_holds_what_it_says() {
    let mut after = document();
    after["tracks"] = json!([{ "id": 1, "name": "Kick" }, { "id": 3, "name": "" }]);
    after["items"] = json!([]);
    after["effects"] = json!([]);
    let said = summary(&touched(&document(), &after));
    assert_eq!(said, "removes track 2 “Snare Top”, 2 items and block 7");
    // A chain with nothing in it is said itself.
    let mut empty = document();
    empty["effects"][0]["chain"]["lanes"] = json!([]);
    let said = summary(&touched(&empty, &after));
    assert!(said.contains("chain track 2"), "{said}");
}
