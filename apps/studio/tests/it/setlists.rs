//! Seam 1 on desktop for an org's setlists over MCP: what an agent needs
//! to plan a church's weeks without the pages. Checked only through
//! Studio's MCP door.
//!
//! The real Studio (`first_run`'s harness), against a real Drive node of
//! this test's (`DRIVE_NODE_BIN`, else `drive-node` on the PATH), open (no
//! account server) and holding one org, so the sets and the library are
//! Drive documents synced as in use.
//!
//! Over MCP it checks:
//! - `STUDIO_SERIES_PUT`: a recurring event made (days by name, a day's
//!   own name) and changed, `STUDIO_SETS` listing it; an id with `_` and a
//!   day that is no day refused;
//! - `STUDIO_LIBRARY_SONG_PUT`: songs added with artist, key and tempo, one
//!   changed by its title (the same id), `STUDIO_LIBRARY` finding them;
//! - `STUDIO_SET_CREATE` with the event and a date: that day's meeting,
//!   `<series>_<date>`, its details from the event unless given; made again,
//!   the same set (`already`); an event that does not exist refused;
//! - `STUDIO_SET_SONG_ADD` by title: the library's song with its artist and
//!   tempo, in the key given for that day;
//! - `STUDIO_SET_UPDATE`: a detail changed, the rest kept.
//!
//! It opens a window, so it needs a desktop session: `just test-setlists`
//! builds Studio and runs it; ignored otherwise.

#![cfg(unix)]

use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::first_run::{Studio, until};

const ORG: &str = "crossroads-church";

#[test]
#[ignore = "opens Studio's window (a desktop session): `just test-setlists`"]
fn an_agent_plans_a_recurring_events_meetings_from_the_library() {
    let sandbox = tempfile::tempdir().expect("a sandbox");
    let node = Node::start(sandbox.path());
    let mut studio = Studio::on(sandbox.path(), "setlists-test", &node.sync, None);
    let mcp = studio.door(Duration::from_secs(120));
    let sets = until(Duration::from_secs(60), "the org's sets", || {
        mcp.run("STUDIO_SETS", &json!({}))
            .ok()
            .filter(|s| s["org"] == ORG)
    });
    assert_eq!(sets["sets"], json!([]), "a new org has none: {sets}");

    // A recurring event: Sundays and Wednesday nights.
    let made = mcp
        .run(
            "STUDIO_SERIES_PUT",
            &json!({
                "id": "main", "name": "Main", "days": ["sunday", "Wed"], "size": 5,
                "room": "Worship Center", "starts": "9:00", "call": "6:15",
                "note": "wednesday: Wednesday night", "hue": 45,
            }),
        )
        .expect("STUDIO_SERIES_PUT");
    assert_eq!(made["every"], "Every Sunday and Wednesday night", "{made}");
    // Changed by its id: what is not given stays.
    let changed = mcp
        .run(
            "STUDIO_SERIES_PUT",
            &json!({ "id": "main", "name": "Main Service", "days": ["0", "3"] }),
        )
        .expect("STUDIO_SERIES_PUT again");
    assert_eq!(changed["size"], 5, "{changed}");
    let refused = mcp.run(
        "STUDIO_SERIES_PUT",
        &json!({ "id": "main_x", "name": "X", "days": ["sunday"] }),
    );
    assert!(refused.is_err_and(|e| e.contains("`_`")), "an id with `_`");
    let refused = mcp.run(
        "STUDIO_SERIES_PUT",
        &json!({ "id": "x", "name": "X", "days": ["someday"] }),
    );
    assert!(refused.is_err_and(|e| e.contains("someday is not a weekday")));
    let listed = until(Duration::from_secs(10), "the event listed", || {
        mcp.run("STUDIO_SETS", &json!({})).ok().filter(|s| {
            s["recurring"]
                .as_array()
                .is_some_and(|r| r.iter().any(|r| r["id"] == "main"))
        })
    });
    let ev = &listed["recurring"][0];
    assert_eq!(
        (&ev["name"], &ev["room"], &ev["starts"], &ev["call"]),
        (
            &json!("Main Service"),
            &json!("Worship Center"),
            &json!("9:00"),
            &json!("6:15")
        ),
        "{listed}"
    );

    // The library: two songs, one changed by its title.
    let added = mcp
        .run(
            "STUDIO_LIBRARY_SONG_PUT",
            &json!({ "title": "Every Beat", "artist": "North Point Worship", "key": "D", "tempo": 107 }),
        )
        .expect("STUDIO_LIBRARY_SONG_PUT");
    assert_eq!(
        (&added["id"], &added["added"]),
        (&json!("every-beat"), &json!(true)),
        "{added}"
    );
    mcp.run(
        "STUDIO_LIBRARY_SONG_PUT",
        &json!({ "title": "What a God", "artist": "SEU Worship", "tempo": 79 }),
    )
    .expect("a second song");
    let again = mcp
        .run(
            "STUDIO_LIBRARY_SONG_PUT",
            &json!({ "title": "What a God", "key": "G" }),
        )
        .expect("the same title again");
    assert_eq!(
        (&again["id"], &again["added"]),
        (&json!("what-a-god"), &json!(false)),
        "{again}"
    );
    let found = mcp
        .run("STUDIO_LIBRARY", &json!({ "query": "seu" }))
        .expect("STUDIO_LIBRARY");
    assert_eq!(
        found,
        json!([{ "id": "what-a-god", "title": "What a God", "artist": "SEU Worship", "key": "G", "tempo": 79 }]),
        "the change kept what it did not give"
    );

    // A Wednesday's meeting: its id the event's and the day's. Asked again
    // while the org's sets are still loading, as an agent does.
    let made = until(Duration::from_secs(30), "the org's sets loaded", || {
        match mcp.run(
            "STUDIO_SET_CREATE",
            &json!({ "series": "main", "date": "2026-07-08", "starts": "6:30", "notes": "From Planning Center" }),
        ) {
            Ok(made) => Some(made),
            Err(e) if e.contains("still loading") => None,
            Err(e) => panic!("STUDIO_SET_CREATE: {e}"),
        }
    });
    let id = made["id"].as_str().expect("its id").to_string();
    assert_eq!(id, "main_2026-07-08", "{made}");
    let again = mcp
        .run(
            "STUDIO_SET_CREATE",
            &json!({ "series": "main", "date": "2026-07-08" }),
        )
        .expect("the same meeting again");
    assert_eq!(again, json!({ "id": id, "already": true }));
    let refused = mcp.run(
        "STUDIO_SET_CREATE",
        &json!({ "series": "nope", "date": "2026-07-08" }),
    );
    assert!(refused.is_err_and(|e| e.contains("no recurring event nope")));

    // Its songs from the library, in that day's keys.
    for (title, key) in [("What a God", "A"), ("Every Beat", "D")] {
        mcp.run(
            "STUDIO_SET_SONG_ADD",
            &json!({ "id": id, "title": title, "key": key }),
        )
        .expect("STUDIO_SET_SONG_ADD");
    }
    let songs = mcp
        .run("STUDIO_SET_SONGS", &json!({ "id": id }))
        .expect("STUDIO_SET_SONGS");
    assert_eq!(songs["title"], "Main Service, Wednesday night", "{songs}");
    let rows: Vec<Value> = songs["songs"]
        .as_array()
        .expect("its songs")
        .iter()
        .map(|s| json!([s["title"], s["artist"], s["key"], s["tempo"]]))
        .collect();
    assert_eq!(
        rows,
        vec![
            json!(["What a God", "SEU Worship", "A", 79]),
            json!(["Every Beat", "North Point Worship", "D", 107]),
        ],
        "{songs}"
    );

    // Its details: one changed, the rest from the event and the create.
    let info = mcp
        .run("STUDIO_SET_UPDATE", &json!({ "id": id, "call": "5:45" }))
        .expect("STUDIO_SET_UPDATE");
    assert_eq!(
        (
            &info["starts"],
            &info["call"],
            &info["place"],
            &info["size"],
            &info["notes"]
        ),
        (
            &json!("6:30"),
            &json!("5:45"),
            &json!("Worship Center"),
            &json!(5),
            &json!("From Planning Center")
        ),
        "{info}"
    );
    let sets = mcp.run("STUDIO_SETS", &json!({})).expect("STUDIO_SETS");
    let face = sets["sets"]
        .as_array()
        .and_then(|s| s.iter().find(|s| s["id"] == id.as_str()))
        .unwrap_or_else(|| panic!("the meeting listed: {sets}"));
    assert_eq!(
        (&face["series"], &face["songs"]),
        (&json!("main"), &json!(2)),
        "{face}"
    );

    studio.stop();
}

/// A Drive node of this test's, open (no account server), holding [`ORG`];
/// stopped when dropped.
struct Node {
    child: Child,
    /// Its `/sync`, for Studio's `DRIVE_NODE`.
    sync: String,
}

impl Node {
    fn start(root: &std::path::Path) -> Self {
        let program = std::env::var("DRIVE_NODE_BIN").unwrap_or_else(|_| "drive-node".into());
        let data = root.join("node");
        std::fs::create_dir_all(&data).expect("the node's data");
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .map(|a| a.port())
            .expect("a free port");
        let listen = format!("127.0.0.1:{port}");
        let child = Command::new(&program)
            .args(["--listen", &listen])
            .arg("--data")
            .arg(&data)
            .args(["--org", ORG, "--no-backfill", "--no-iroh"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap_or_else(|e| panic!("{program} did not start: {e}"));
        let began = Instant::now();
        while !TcpStream::connect(&listen).is_ok_and(|mut s| {
            s.write_all(b"GET /health HTTP/1.1\r\nHost: node\r\nConnection: close\r\n\r\n")
                .is_ok()
                && {
                    let mut answer = String::new();
                    s.read_to_string(&mut answer).is_ok() && answer.ends_with("ok")
                }
        }) {
            assert!(
                began.elapsed() < Duration::from_secs(30),
                "{program} never answered on {listen}"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        Self {
            child,
            sync: format!("ws://{listen}/sync"),
        }
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
