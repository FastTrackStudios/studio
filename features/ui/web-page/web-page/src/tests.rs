//! The deploy's settings, as they're read.

use super::{has_flag, parse};

#[test]
fn the_demo_is_a_space_alone_or_with_its_own_api() {
    let bare = parse(r#"{"drive":"/studio/api","demo":"demo"}"#, "/studio").unwrap();
    let demo = bare.demo.unwrap();
    assert_eq!((demo.space(), demo.api("/studio/api")), ("demo", "/studio/api"));
    let own = parse(
        r#"{"drive":"/studio/api","callback":"/auth/callback","demo":{"space":"demo","api":"/demo/api"}}"#,
        "/studio",
    )
    .unwrap();
    let demo = own.demo.unwrap();
    assert_eq!((demo.space(), demo.api("/studio/api")), ("demo", "/demo/api"));
    let none = parse(r#"{"drive":"/studio/api"}"#, "/studio").unwrap();
    assert_eq!(none.demo, None);
}

#[test]
fn a_callback_the_file_doesnt_name_is_the_apps_own() {
    assert_eq!(parse(r#"{"drive":"/api"}"#, "/studio").unwrap().callback, "/studio/auth/callback");
    assert_eq!(
        parse(r#"{"drive":"/api"}"#, "").unwrap().callback,
        "/auth/callback",
        "a domain of its own"
    );
    assert_eq!(parse(r#"{"drive":"/api","callback":"/back"}"#, "").unwrap().callback, "/back");
}

#[test]
fn a_file_that_isnt_config_is_none() {
    assert_eq!(parse("<html>", ""), None);
    assert_eq!(parse("{}", ""), None, "Drive's address is required");
}

#[test]
fn a_flag_is_a_word_of_the_query_alone_or_with_a_value() {
    assert!(has_flag("fixture", "fixture"));
    assert!(has_flag("org=a&fixture", "fixture"));
    assert!(has_flag("fixture=1", "fixture"));
    assert!(!has_flag("fixtures", "fixture"));
    assert!(!has_flag("", "fixture"));
}
