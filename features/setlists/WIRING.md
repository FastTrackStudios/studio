# Wiring setlists and accounts in

What's left to wire, exactly, for whoever owns each file. Nothing here was
edited from `rw/setlists`: `features/control/actions` and `coverage.tsv` were
another worker's at the time (`rw/contracts-close`), and `apps/studio` is the
app's. The coverage judgments it proposed are applied: they're rows of
`reference/6985ad98f/coverage.tsv` now (the old app's `STUDIO_*` actions as
kind `studio`, listed in `reference/6985ad98f/studio-actions.json`), and the
proposal file is gone. Sections 1 to 3 are done (`7c33b5509`, and the
windows' person from the account in `rw/rpp-fidelity`).

## 1. The action table (`features/control/actions/actions/src/lib.rs`)

Four contracts, every action a line. No bare name below is taken today
(checked against the table at `rewrite` 208964976 + `b897d7e62`); the read
`get_performance` *is* taken, so the performer's read is `get_set_performance`.

```text
Setlist("setlist", setlist::SetlistAction, setlist::SetlistAction) {
    CreateSetlist "create_setlist" Changes,
    RenameSetlist "rename_setlist" Changes,
    SetDetails "set_details" Changes,
    DeleteSetlist "delete_setlist" Destroys,
    DuplicateSetlist "duplicate_setlist" Changes,
    AddEntry "add_entry" Changes,
    AddReferenceSong "add_reference_song" Changes,
    RemoveEntry "remove_entry" Destroys,
    MoveEntry "move_entry" Changes,
    SetEntryKey "set_entry_key" Changes,
    SetEntryArrangement "set_entry_arrangement" Changes,
    SetEntryTempo "set_entry_tempo" Changes,
    SetEntryHears "set_entry_hears" Changes,
    SetEntryRig "set_entry_rig" Changes,
    SetEntryShow "set_entry_show" Changes,
    SetEntryWords "set_entry_words" Changes,
    SetEntryCapo "set_entry_capo" Changes,
    SetEntryCountIn "set_entry_count_in" Changes,
    SetEntryNotes "set_entry_notes" Changes,
    SetEntryColour "set_entry_colour" Changes,
    SetEntryTransition "set_entry_transition" Changes,
    SetLineup "set_lineup" Changes,
    PutEvent "put_event" Changes,
    CreateOccurrence "create_occurrence" Changes,
    RemoveEvent "remove_event" Destroys,
    AddSlot "add_slot" Changes,
    RemoveSlot "remove_slot" Destroys,
    PlaceSetlist "place_setlist" Changes,
    UnplaceSetlist "unplace_setlist" Changes,
    SetCrew "set_crew" Changes,
    PutPerson "put_person" Changes,
    RemovePerson "remove_person" Destroys,
    PutTeam "put_team" Changes,
    RemoveTeam "remove_team" Destroys,
    PublishSetlist "publish_setlist" Changes,
}
Library("library", song::LibraryAction, song::LibraryAction) {
    PutSong "put_song" Changes,
    RemoveSong "remove_song" Destroys,
    SetArtist "set_artist" Changes,
}
Perform("perform", setlist::PerformAction, setlist::PerformAction) {
    OpenSetlist "open_setlist" Changes,
    CloseSetlist "close_setlist" Changes,
    PlaySetlist "play_setlist" Changes,
    StopSetlist "stop_setlist" Changes,
    NextSong "next_song" Changes,
    PreviousSong "previous_song" Changes,
    GoToSong "go_to_song" Changes,
    SetLive "set_live" Changes,
    Hear "hear" Changes,
}
Account("account", account::AccountAction, account::AccountAction) {
    SignIn "sign_in" Changes,
    SignOut "sign_out" Changes,
    SwitchOrganisation "switch_organisation" Changes,
    Refresh "refresh" Reads,
}
```

Reads (as `read::ReadAction` variants or a `setlist_read` contract, whichever
the table's owner prefers), each answered from the service named:

| Read | Answer | From |
|---|---|---|
| `get_setlists` | `setlist::Setlists` (every setlist, event, person and team) | `SetlistStore::setlists` |
| `get_event_report { event, report }` | `{report: event_report::Report, text}` (show order, tech sheet, teams, a person's schedule) | `event_report::report` over `SetlistStore::setlists` |
| `get_setlist_changes { setlist, from?, to? }` | `{changes: event_report::Changes, text}` (from the last publish, or between two revisions) | `event_report::changes` over `SetlistStore::setlists` |
| `get_setlist { setlist }` | `setlist::Resolved` (its entries, each song here or `NotHere`) | `SetlistStore::resolve` |
| `get_library { query? }` | `song::Library` (or `Library::search(query)`) | `SetlistStore::library` |
| `get_setlist_problems` | `Vec<setlist::FileProblem>` | `SetlistStore::problems` |
| `get_set_performance` | `Option<setlist::Performance>` (old `SESSION_SONGS`'s current, and the playable order) | `SetPerformer::performance` |
| `get_followed_song` | `Option<setlist::Followed>` (old `SESSION_FOLLOWED`) | `SetPerformer::followed` |
| `get_account` | `account::AccountState` (old `STUDIO_ACCOUNT`, `STUDIO_ORGS`) | `Accounts::state` |

Each new contract gets a `Refusal` arm for its error (`SetlistError`,
`SongError` (inside `SetlistError::Song` when it comes through the store),
`PerformError`, `AccountError`), as `SetPlayback` has.

## 2. The engine (`apps/studio/engine-assembly`), already done on this branch

`Engine::open_setlists(Folders)` makes the `FolderStore` and the `Performer`;
`Engine::setlist_store()` and `Engine::performer()` hand out
`SetlistStoreRef` / `SetPerformerRef`, wrapped in `Traced`;
`Engine::render_into` renders through the performer so hand-overs land on
their frame. Left for the table's owner, in `Engine::run`:

- `Action::Setlist(a)` → `self.setlist_store()?.execute(a)`
- `Action::Library(a)` → `self.setlist_store()?.change_library(a)`
- `Action::Perform(a)` → `self.performer()?.perform(a)`
- `Action::SetPlayback(a)` (today "not served") → the performer is the
  engine's `SetPlayback` (`set_performance::Performer` implements it); serve it
  through `Engine::open_setlists`' performer, or keep it unserved and let
  `perform.*` be the way in.
- `Action::Account(a)` → the app's `AccountsRef` (below), not the engine's.

With no folders opened, each is refused as not served
(`ActionError::NotServed`), as today.

`Engine::render_wav` / `render_song_wav` render the open song only (they don't
go through the performer); that's what they're for.

## 3. The app (`apps/studio`): the one place configuration is read

In `main`, after `telemetry::setup::init`, once:

```rust
let config = studio_config::load(
    &|name| std::env::var(name).ok(),
    &studio_config::Platform {
        config_dir: dirs::config_dir(),
        data_dir: dirs::data_dir(),
        home_dir: dirs::home_dir(),
    },
    &|path| match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(why) => Err(why),
    },
)?;
engine.open_setlists(setlist_files::Folders { songs: config.songs.clone(), setlists: config.setlists.clone() });
let accounts: account::AccountsRef = Arc::new(Traced(account_local::LocalAccount::new(config.person.as_deref())));
```

That's the only `std::env` and config-file read for these; everything below
gets values. To sign in at the auth server instead of the local person,
replace the last line with `account_auth::AuthAccounts::new(Me::local(…),
"studio", Arc::new(auth_client::FileTokenStore::new(<data dir>/studio/session.json)),
<the app's HTTP client as AccountServer>, <the browser/device flow as SignInFlow>)`
(see `features/session/accounts/README.md`). The `session` the app joins
should use `accounts.state().me.person` as the person's id, so presence and
per-person undo are the account's person.

The assembly (`apps/studio/desktop-assembly`), if the app builds the engine through
it, passes the folders the same way; it never reads the environment.

## 4. Layout budget (the integrator records)

`cargo xtask layout` passes on structure; its counts need `--record`: twelve
new crates (song 8, setlist 7, setlist-files 3, set-performance 3,
setlist-conformance 2, setlist-fake 1, studio-config 0, account 4,
account-conformance 3, account-local 0, account-fake 0, account-auth 0), and
rises because set-performance follows the project (project, mixer, track,
song-key, set-playback and what they stand on: +1 each, `song-key` +6 as the
song and setlist contracts name its `Key`) and the account crates stand on
`session` (+5 for session, timeline, track, tempo-map, timebase, time,
processor).

## 5. The people store (#983), left for the integrator

`people::PeopleStore` isn't wired or in the action table yet: today the
`setlist.put_person`, `remove_person`, `put_team` and `remove_team` rows
change people. When a screen or an agent needs one change at a time (an
access, an account), the store is

```rust
let setlists: SetlistStoreRef = engine.setlist_store()?;
let people = people_files::FolderPeople::new(folders.setlists.clone(), Box::new(move |person| setlists.setlists().where_is(person)));
```

wrapped in `Traced`, and the table's lines are

```text
People("people", people::PeopleAction, people::PeopleAction) {
    AddPerson "add_person" Changes,
    RenamePerson "rename_person" Changes,
    SetSeats "set_seats" Changes,
    DescribePerson "describe_person" Changes,
    LinkAccount "link_account" Changes,
    RemovePerson "delete_person" Destroys,
    CreateTeam "create_team" Changes,
    LinkOrganisation "link_organisation" Changes,
    AddToTeam "add_to_team" Changes,
    SetAccess "set_access" Changes,
    RemoveFromTeam "remove_from_team" Destroys,
    RemoveTeam "delete_team" Destroys,
}
```

(`remove_person` and `remove_team` are the setlist's names today; if the
setlist's four go, these take them.)
