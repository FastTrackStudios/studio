//! An agent reaching a desktop Ignition through a device relay
//! (docs/mcp/devices.md): `ignition link --library` makes a headless
//! Ignition of its own a device of a relay (run here, in process, as the
//! tailnet's or the VPS's would be); `ignition mcp --relay` lists it beside
//! this machine's own apps, picks it, and runs `lighting_setlist` (read from
//! *that* machine's files), `transport_play` and `read_get_transport` on it.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use device_link::relay::{self, Config, Tokens};
use serde_json::{Value, json};

const TITLE: &str = "Out Of The Black";

fn library(root: &Path) -> PathBuf {
    let library = root.join("library");
    let song = library.join("Songs").join(TITLE);
    std::fs::create_dir_all(&song).expect("made");
    std::fs::create_dir_all(library.join("Setlists")).expect("made");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../features/lighting/shows/show-import/fixtures/out-of-the-black.session");
    std::fs::copy(fixture, song.join(format!("{TITLE}.session"))).expect("the fixture");
    std::fs::write(song.join(format!("{TITLE}.song")), format!("version 1\nid out-of-the-black\ntitle \"{TITLE}\"\nartist \"Royal Blood\"\nsession \".\"\n")).expect("the song");
    std::fs::write(
        library.join("Setlists/test.setlist"),
        format!("version 1\nid test\nname \"Test\"\nkind show\nentries (\n    {{id 1, song out-of-the-black, title \"{TITLE}\"}}\n)\n"),
    )
    .expect("the setlist");
    library
}

fn command(root: &Path, runtime: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ignition"));
    command
        .env("OTEL_SDK_DISABLED", "true")
        .env("XDG_RUNTIME_DIR", runtime)
        .env("HOME", root.join("home"))
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_DATA_HOME", root.join("data"));
    command
}

struct Mcp {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    next: u64,
}

impl Mcp {
    fn start(mut command: Command) -> Mcp {
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn().expect("ignition mcp starts");
        let input = child.stdin.take().expect("its stdin");
        let output = BufReader::new(child.stdout.take().expect("its stdout"));
        let mut mcp = Mcp { child, input, output, next: 0 };
        mcp.ask("initialize", json!({ "protocolVersion": "2025-06-18", "clientInfo": { "name": "test" }, "capabilities": {} }));
        writeln!(mcp.input, "{}", json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).expect("sent");
        mcp
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        writeln!(self.input, "{}", json!({ "jsonrpc": "2.0", "id": self.next, "method": method, "params": params })).expect("sent");
        loop {
            let mut line = String::new();
            assert!(self.output.read_line(&mut line).expect("read") > 0, "ignition mcp closed while asked {method}");
            let reply: Value = serde_json::from_str(&line).expect("JSON");
            if reply["id"] == json!(self.next) {
                return reply.get("result").cloned().unwrap_or_else(|| panic!("{method}: {reply}"));
            }
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let result = self.ask("tools/call", json!({ "name": tool, "arguments": args }));
        let text = result["content"].as_array().and_then(|parts| parts.iter().find(|part| part["type"] == "text")).and_then(|part| part["text"].as_str()).unwrap_or_default().to_owned();
        if result["isError"] == true {
            return Err(text);
        }
        Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }

    fn must(&mut self, tool: &str, args: Value) -> Value {
        self.call(tool, args.clone()).unwrap_or_else(|why| panic!("{tool} {args}: {why}"))
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A child stopped (SIGTERM, so it stops what it started) when dropped,
/// a failed test's included.
struct Stopped(Option<Child>);

impl Drop for Stopped {
    fn drop(&mut self) {
        if let Some(child) = self.0.take() {
            stop(child);
        }
    }
}

/// `child` asked to stop (SIGTERM), waited for.
fn stop(mut child: Child) {
    // SAFETY: a signal to our own child.
    unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
    let until = Instant::now() + Duration::from_secs(10);
    while Instant::now() < until {
        if matches!(child.try_wait(), Ok(Some(_))) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn an_agent_reaches_a_desktop_ignition_on_another_machine_through_the_relay() {
    let root = tempfile::tempdir().expect("a folder");
    let library = library(root.path());
    // Two machines' runtime folders: the linked app's is not the agent's.
    let (there, here) = (root.path().join("there"), root.path().join("here"));
    for folder in [&there, &here] {
        std::fs::create_dir_all(folder).expect("made");
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700)).expect("private");
    }
    let token = "a-test-token-of-the-owner";
    let token_file = root.path().join("relay-token");
    std::fs::write(&token_file, token).expect("written");
    std::fs::set_permissions(&token_file, std::fs::Permissions::from_mode(0o600)).expect("private");
    let relay = relay::spawn("127.0.0.1:0", Config::new(Arc::new(Tokens::new([("owner", token)])))).expect("the relay");
    let url = format!("ws://{}", relay.addr);

    let mut link = Stopped(Some(command(root.path(), &there)
        .args(["link", "--relay", &url, "--relay-token-file"])
        .arg(&token_file)
        .args(["--access", "control", "--name", "Ignition on the stage Mac", "--library"])
        .arg(&library)
        .args(["--setlist", "test"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("ignition link starts")));

    let mut agent = command(root.path(), &here);
    agent.args(["mcp", "--relay", &url, "--relay-token-file"]).arg(&token_file);
    let mut mcp = Mcp::start(agent);
    let names: Vec<String> = mcp.ask("tools/list", json!({}))["tools"].as_array().expect("tools").iter().filter_map(|tool| tool["name"].as_str().map(str::to_owned)).collect();
    assert!(names.contains(&"studio_devices".to_owned()) && names.contains(&"studio_use_device".to_owned()), "{names:?}");
    assert!(mcp.call("transport_play", json!({})).unwrap_err().contains("studio.use_device"), "no app here and none chosen: it says to choose");

    // The headless Ignition starts, then links.
    let until = Instant::now() + Duration::from_secs(180);
    let device = loop {
        let listed = mcp.must("studio_devices", json!({}));
        if let Some(device) = listed["devices"].as_array().into_iter().flatten().find(|device| device["platform"] == "desktop" && device["online"] == true) {
            break device.clone();
        }
        assert!(Instant::now() < until, "the linked Ignition never showed: {listed}");
        std::thread::sleep(Duration::from_millis(500));
    };
    assert_eq!(device["name"], "Ignition on the stage Mac");
    assert_eq!(device["access"], "control");
    assert_eq!(device["local"], false, "reached through the relay, not this machine's socket");

    mcp.must("studio_use_device", json!({ "device": "stage" }));
    let set = mcp.must("lighting_setlist", json!({ "setlist": "test" }));
    assert_eq!(set["songs"][0]["title"], TITLE, "read from the linked machine's library: {set}");
    assert!(set["songs"][0]["folder"].as_str().unwrap_or_default().starts_with(library.to_str().expect("a path")), "{set}");
    mcp.must("studio_use_song", json!({ "song": TITLE }));
    let shows = mcp.must("lighting_shows", json!({}));
    assert!(!shows.to_string().is_empty());
    mcp.must("studio_use_song", json!({ "song": null }));
    let before = mcp.must("read_get_transport", json!({}));
    assert!(before.is_object(), "{before}");

    stop(link.0.take().expect("running"));
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        let listed = mcp.must("studio_devices", json!({}));
        let gone = listed["devices"].as_array().into_iter().flatten().find(|listed| listed["device"] == device["device"]).cloned();
        if gone.as_ref().is_some_and(|gone| gone["online"] == false) {
            break;
        }
        assert!(Instant::now() < until, "the stopped link still listed online: {listed}");
        std::thread::sleep(Duration::from_millis(200));
    }
    let offline = mcp.call("read_get_transport", json!({})).unwrap_err();
    assert!(offline.contains("offline"), "{offline}");
    // The headless app the link started went with it.
    let until = Instant::now() + Duration::from_secs(15);
    while std::fs::read_dir(&there).map_or(0, |entries| entries.filter_map(Result::ok).count()) > 0 {
        let left: Vec<_> = std::fs::read_dir(&there).into_iter().flatten().filter_map(Result::ok).map(|entry| entry.file_name()).collect();
        let cards: Vec<_> = left.iter().filter(|name| name.to_string_lossy().starts_with("control-")).collect();
        if cards.is_empty() {
            break;
        }
        assert!(Instant::now() < until, "the headless Ignition is still running: {cards:?}");
        std::thread::sleep(Duration::from_millis(200));
    }
}
