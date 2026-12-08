//! The app reads where its songs and setlists are, and who one is, once
//! (`studio::library::open`): started on a library folder it lists that
//! folder's setlists; started with no configuration at all it has an
//! empty library and the local person, signed out, and nothing reaches a
//! network.

use std::path::Path;

use account::{AccountAction, AccountError, Accounts as _};
use setlist::SetlistStore as _;
use studio_config::Platform;
use studio_engine::{Config, Engine, Output};

fn engine() -> Engine {
    studio_engine::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .expect("the offline output always opens")
}

fn read(path: &Path) -> std::io::Result<Option<String>> {
    studio::library::read_file(path)
}

fn by_name(engine: &Engine, json: serde_json::Value) -> serde_json::Value {
    let body: action_call::Value = serde_json::from_value(json).expect("a body");
    engine
        .run(actions::Request::from_value(body).expect("a request"))
        .expect("allowed")
        .unwrap_or_default()
}

#[test]
fn started_on_a_library_folder_it_lists_that_folders_setlists() {
    let library = tempfile::tempdir().expect("a folder");
    let file = library.path().join("studio.styx");
    std::fs::write(&file, "version 1\nsongs \"Songs\"\nsetlists \"Setlists\"\nperson \"Sam\"\n").expect("our file");
    let named = file.display().to_string();
    let env = move |name: &str| (name == studio_config::ENV_CONFIG).then(|| named.clone());
    // A setlist made in that library by one start of the app…
    let first = engine();
    studio::library::open(&first, &env, &Platform::default(), &read).expect("the configuration");
    by_name(
        &first,
        serde_json::json!({"action": "create_setlist", "id": "sunday", "name": "Sunday"}),
    );
    drop(first);

    // …is listed by the next.
    let engine = engine();
    let (config, accounts) = studio::library::open(&engine, &env, &Platform::default(), &read).expect("the configuration");
    assert_eq!(config.setlists, library.path().join("Setlists"), "relative to the file");
    let store = engine.setlist_store().expect("opened");
    let names: Vec<String> = store.setlists().setlists().map(|setlist| setlist.name.clone()).collect();
    assert_eq!(names, ["Sunday"]);
    assert!(
        by_name(&engine, serde_json::json!({"action": "get_setlists"}))
            .to_string()
            .contains("\"Sunday\"")
    );
    assert_eq!(accounts.state().me.name, "Sam", "the configuration's person");
}

#[test]
fn with_no_configuration_it_starts_with_an_empty_library_and_no_account_offline() {
    let home = tempfile::tempdir().expect("a folder");
    let platform = Platform {
        config_dir: Some(home.path().join("config")),
        data_dir: Some(home.path().join("data")),
        home_dir: Some(home.path().to_path_buf()),
    };
    let engine = engine();
    let (config, accounts) = studio::library::open(&engine, &|_| None, &platform, &read).expect("defaults");
    assert_eq!(
        (config.file, config.songs),
        (None, home.path().join("data/studio/Songs")),
        "no file; the defaults"
    );
    let store = engine.setlist_store().expect("opened");
    assert!(
        store.library().is_empty() && store.setlists().setlists().next().is_none(),
        "an empty library"
    );
    let me = accounts.state();
    assert!(!me.signed_in && me.organisations.is_empty(), "no account: {me:?}");
    assert_eq!(me.me.name, "Me");
    // Signing in would need an account server; there's none, so nothing is asked of a network.
    assert_eq!(accounts.execute(AccountAction::SignIn), Err(AccountError::NoAccountServer));
    assert!(!home.path().join("data").exists(), "nothing written just by starting");
}

#[test]
fn the_first_window_is_me_as_the_account_says_and_the_others_stand_in() {
    use account::{AccountState, Me};
    let signed_out = AccountState::signed_out(Me::local(Some("Sam")));
    let (person, name) = studio::library::window(&signed_out, 0, 1_000, "You");
    assert_eq!(name, "Sam", "the configuration's person");
    assert_ne!(
        person,
        session::PersonId(0),
        "signed out, person 0 is everyone's: this process's own"
    );
    let signed_in = AccountState {
        signed_in: true,
        ..AccountState::signed_out(Me::account("acct-7", "Sam Lee", None))
    };
    assert_eq!(
        studio::library::window(&signed_in, 0, 1_000, "You"),
        (account::person_of("acct-7"), "Sam Lee".to_owned())
    );
    let (guest, name) = studio::library::window(&signed_in, 1, 1_000, "Guest");
    assert_eq!(name, "Guest");
    assert_ne!(guest, account::person_of("acct-7"), "a stand-in isn't me");
}
