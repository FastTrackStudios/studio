use super::*;

#[test]
fn access_lets_through_what_its_owner_chose() {
    assert!(!Access::Off.allows("reads"));
    assert!(Access::Read.allows("reads"));
    assert!(!Access::Read.allows("changes"));
    assert!(Access::Control.allows("changes"));
    assert!(
        !Access::Control.allows("destroys"),
        "a person at the device destroys, never an agent"
    );
    assert_eq!(Access::named("CONTROL"), Some(Access::Control));
    assert_eq!(Access::named("everything"), None);
    assert_eq!(gate(Access::Read, "changes", "transport.play").unwrap()["class"], "not_allowed");
}

#[test]
fn a_registration_carries_the_token_beside_the_device() {
    let device = Device {
        id: "web-1".into(),
        name: "Chrome tab".into(),
        platform: Platform::Web,
        app: "Ignition".into(),
        version: String::new(),
        access: Access::Control,
        open: json!({ "song": "Fire" }),
        online: false,
        seen: 0,
    };
    let frame = register_frame("secret", &device);
    let read: Register = serde_json::from_value(frame["device"].clone()).unwrap();
    assert_eq!(read.token, "secret");
    assert_eq!(read.device, device);
}

#[test]
fn a_request_says_its_effect() {
    assert_eq!(
        effect_of(&json!({ "op": { "name": "transport.play", "effect": "changes" } })),
        "changes"
    );
    assert_eq!(effect_of(&json!({ "ops": {} })), "reads");
    assert_eq!(effect_of(&json!({ "run": { "action": "transport.play" } })), "changes");
    assert_eq!(effect_of(&json!({ "look": { "elements": true, "press": [] } })), "reads");
    // A look isn't a way round what the device allows.
    for request in [
        json!({ "look": {}, "run": { "action": "remove_track", "id": 1 } }),
        json!({ "windows": {}, "point": {} }),
        json!({ "look": { "press": ["[data-console-act=Hit]"] } }),
    ] {
        assert_eq!(effect_of(&request), "changes", "{request}");
    }
}

#[cfg(feature = "relay")]
mod linked {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use architect_surface::{Class, Effect, Fault, Op, Surface};
    use serde_json::{Value, json};

    use crate::client::{RelayClient, RemoteSurface};
    use crate::link::{self, Event};
    use crate::relay::{self, Config, Tokens};
    use crate::{Access, Device, Platform};

    /// A player: play, stop, read where it is; and its undo steps.
    struct Player {
        ops: Vec<Op>,
        playing: Mutex<bool>,
        groups: Mutex<Vec<String>>,
    }

    impl Player {
        fn new() -> Arc<Player> {
            Arc::new(Player {
                ops: vec![
                    Op::new("transport.play", Effect::Changes, "Play.", json!({ "type": "object" })),
                    Op::new("read.get_transport", Effect::Reads, "Where it is.", json!({ "type": "object" })),
                    Op::new("history.forget", Effect::Destroys, "Forget.", json!({ "type": "object" })),
                    Op::new(
                        "read.everything",
                        Effect::Reads,
                        "An answer past a mebibyte.",
                        json!({ "type": "object" }),
                    ),
                ],
                playing: Mutex::new(false),
                groups: Mutex::new(Vec::new()),
            })
        }
    }

    impl Surface for Player {
        fn ops(&self) -> &[Op] {
            &self.ops
        }
        fn call(&self, op: &str, _args: Value) -> Result<Value, Fault> {
            match self.op(op)?.name.as_str() {
                "transport.play" => {
                    *self.playing.lock().unwrap() = true;
                    Ok(Value::Null)
                }
                "read.get_transport" => Ok(json!({ "playing": *self.playing.lock().unwrap() })),
                "read.everything" => Ok(json!({ "all": "x".repeat(BIG_ANSWER) })),
                _ => Ok(Value::Null),
            }
        }
        fn begin_group(&self, label: &str) -> Result<(), Fault> {
            self.groups.lock().unwrap().push(format!("begin {label}"));
            Ok(())
        }
        fn end_group(&self, label: &str, keep: bool) -> Result<(), Fault> {
            self.groups.lock().unwrap().push(format!("end {label} {keep}"));
            Ok(())
        }
    }

    /// An answer as big as a desktop Ignition's whole surface, and some.
    const BIG_ANSWER: usize = 3 << 19;

    fn relay() -> relay::Running {
        let tokens = Tokens::new([("owner", "owner-token"), ("stranger", "stranger-token")]);
        let mut config = Config::new(Arc::new(tokens));
        config.answer_within = Duration::from_secs(5);
        relay::spawn("127.0.0.1:0", config).unwrap()
    }

    fn device(id: &str, access: Access) -> Device {
        Device {
            id: id.into(),
            name: format!("{id} tab"),
            platform: Platform::Web,
            app: "Ignition".into(),
            version: String::new(),
            access,
            open: json!({ "song": "Fire" }),
            online: false,
            seen: 0,
        }
    }

    /// A device linked to `url` on a thread, stopped when the guard drops.
    struct Linked(Arc<AtomicBool>, Option<std::thread::JoinHandle<()>>);

    impl Drop for Linked {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
            if let Some(thread) = self.1.take() {
                let _ = thread.join();
            }
        }
    }

    fn link_device(url: &str, token: &str, device: Device, surface: Arc<Player>) -> Linked {
        let stop = Arc::new(AtomicBool::new(false));
        let (url, token, stopped) = (url.to_owned(), token.to_owned(), stop.clone());
        let access = device.access;
        let (told, heard) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            let answer = link::surface_answer(surface, access, None);
            link::run(
                &url,
                &token,
                device,
                answer,
                Arc::new(|| json!({ "song": "Fire" })),
                stopped,
                move |event| {
                    let _ = told.send(event);
                },
            );
        });
        assert!(
            matches!(heard.recv_timeout(Duration::from_secs(5)), Ok(Event::Registered { .. })),
            "the device registers"
        );
        Linked(stop, Some(thread))
    }

    fn url(running: &relay::Running) -> String {
        format!("ws://{}", running.addr)
    }

    #[test]
    fn an_answer_past_a_mebibyte_arrives_whole_and_the_device_stays_linked() {
        let running = relay();
        let player = Player::new();
        let _linked = link_device(&url(&running), "owner-token", device("desk-1", Access::Control), player.clone());
        let client = Arc::new(RelayClient::connect(&url(&running), "owner-token", "test agent").unwrap());
        let remote = RemoteSurface::new(client.clone(), "desk-1", player.ops.clone());
        let big = remote.call("read.everything", json!({})).unwrap();
        assert_eq!(big["all"].as_str().map(str::len), Some(BIG_ANSWER), "the whole answer");
        assert!(client.devices().unwrap()[0].online, "still linked after it");
        assert_eq!(
            remote.call("read.get_transport", json!({})).unwrap(),
            json!({ "playing": false }),
            "and still answering"
        );
    }

    #[test]
    fn an_agent_reaches_its_owners_device_and_runs_ops_on_it() {
        let running = relay();
        let player = Player::new();
        let _linked = link_device(&url(&running), "owner-token", device("web-1", Access::Control), player.clone());
        let client = Arc::new(RelayClient::connect(&url(&running), "owner-token", "test agent").unwrap());
        let devices = client.devices().unwrap();
        assert_eq!(devices.len(), 1);
        assert!(devices[0].online);
        assert_eq!(devices[0].open, json!({ "song": "Fire" }));
        let remote = RemoteSurface::new(client.clone(), "web-1", player.ops.clone());
        let started = Instant::now();
        assert_eq!(remote.call("read.get_transport", json!({})).unwrap(), json!({ "playing": false }));
        let round_trip = started.elapsed();
        remote.call("transport.play", json!({})).unwrap();
        assert_eq!(
            remote.call("get_transport", json!({})).unwrap(),
            json!({ "playing": true }),
            "a short name resolves on the agent's side"
        );
        assert!(
            round_trip < Duration::from_millis(500),
            "a round trip on one machine: {round_trip:?}"
        );
        architect_surface::grouped(&remote, "Agent: set", || remote.call("transport.play", json!({}))).unwrap();
        assert_eq!(
            *player.groups.lock().unwrap(),
            vec!["begin Agent: set".to_owned(), "end Agent: set true".to_owned()]
        );
        let destroys = remote.call("history.forget", json!({})).unwrap_err();
        assert_eq!(destroys.class, Class::NotAllowed, "destroying needs a person at the device");
    }

    #[test]
    fn another_user_neither_sees_nor_reaches_the_device() {
        let running = relay();
        let _linked = link_device(&url(&running), "owner-token", device("web-1", Access::Control), Player::new());
        let stranger = Arc::new(RelayClient::connect(&url(&running), "stranger-token", "someone else").unwrap());
        assert!(stranger.devices().unwrap().is_empty());
        let answer = stranger
            .request("web-1", json!({ "op": { "name": "transport.play", "effect": "changes" } }))
            .unwrap();
        assert_eq!(
            answer["fault"]["class"], "not_found",
            "someone else's device answers as no device at all"
        );
        assert!(
            RelayClient::connect(&url(&running), "made-up", "nobody")
                .unwrap_err()
                .contains("not signed in")
        );
    }

    #[test]
    fn a_read_only_device_answers_reads_and_refuses_changes() {
        let running = relay();
        let player = Player::new();
        let _linked = link_device(&url(&running), "owner-token", device("web-ro", Access::Read), player.clone());
        let client = Arc::new(RelayClient::connect(&url(&running), "owner-token", "test agent").unwrap());
        let remote = RemoteSurface::new(client.clone(), "web-ro", player.ops.clone());
        assert_eq!(remote.call("read.get_transport", json!({})).unwrap()["playing"], false);
        assert_eq!(remote.call("transport.play", json!({})).unwrap_err().class, Class::NotAllowed);
        // An agent that says a change reads: the device knows better.
        let lied = client
            .request("web-ro", json!({ "op": { "name": "transport.play", "effect": "reads" } }))
            .unwrap();
        assert_eq!(lied["fault"]["class"], "not_allowed");
        assert!(!*player.playing.lock().unwrap());
    }

    #[test]
    fn a_device_gone_offline_is_listed_and_says_so() {
        let running = relay();
        let linked = link_device(&url(&running), "owner-token", device("web-1", Access::Control), Player::new());
        let client = Arc::new(RelayClient::connect(&url(&running), "owner-token", "test agent").unwrap());
        drop(linked);
        let until = Instant::now() + Duration::from_secs(5);
        let mut devices = client.devices().unwrap();
        while devices[0].online && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
            devices = client.devices().unwrap();
        }
        assert!(!devices[0].online);
        let remote = RemoteSurface::new(client, "web-1", Player::new().ops.clone());
        let fault = remote.call("read.get_transport", json!({})).unwrap_err();
        assert_eq!(fault.class, Class::Unavailable);
        assert!(fault.message.contains("offline"), "{}", fault.message);
    }

    /// A relay that hangs up once it has read `Next`: the agent hears so, and
    /// it isn't pressed twice. What only reads is asked again.
    #[test]
    fn a_change_the_connection_dropped_under_is_not_sent_again() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("ws://{}", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::<String>::new()));
        let heard = asked.clone();
        std::thread::spawn(move || {
            // Connections: the change's, then two of the reading's.
            for connection in listener.incoming().flatten() {
                let mut socket = tungstenite::accept(connection).unwrap();
                socket.read().unwrap();
                socket.send(tungstenite::Message::text(r#"{"welcome":{}}"#)).unwrap();
                let Ok(frame) = socket.read() else { continue };
                let frame: Value = serde_json::from_str(frame.to_text().unwrap()).unwrap();
                let mut heard = heard.lock().unwrap();
                heard.push(frame["request"]["op"]["name"].as_str().unwrap().to_owned());
                if heard.len() == 3 {
                    let answer = json!({ "id": frame["id"], "ok": 1 });
                    socket.send(tungstenite::Message::text(answer.to_string())).unwrap();
                }
            }
        });
        let client = Arc::new(RelayClient::connect(&at, "token", "agent").unwrap());
        let ops = vec![
            Op::new("perform.next_song", Effect::Changes, "Next.", json!({ "type": "object" })),
            Op::new("transport.state", Effect::Reads, "Where.", json!({ "type": "object" })),
        ];
        let far = RemoteSurface::new(client, "stage", ops);
        let fault = far.call("perform.next_song", json!({})).unwrap_err();
        assert_eq!(fault.class, Class::Unavailable);
        assert_eq!(*asked.lock().unwrap(), ["perform.next_song"]);
        assert_eq!(far.call("transport.state", json!({})).unwrap(), 1);
        assert_eq!(asked.lock().unwrap().len(), 3);
    }

    #[test]
    fn a_device_whose_access_is_off_never_links() {
        let running = relay();
        let first = crate::register_frame("owner-token", &device("web-off", Access::Off));
        let refused = crate::client::RelayClient::connect(&url(&running), "owner-token", "agent").unwrap();
        assert!(refused.devices().unwrap().is_empty());
        let (mut socket, _) = tungstenite::connect(url(&running)).unwrap();
        socket.send(tungstenite::Message::text(first.to_string())).unwrap();
        let answer = socket.read().unwrap().into_text().unwrap();
        assert!(answer.contains("refused"), "{answer}");
    }

    /// The iPad's case: an app hosting the hub behind its pass, a device
    /// linked from inside an app (a thread of its own) answering on the
    /// app's thread (the queue), an agent with the pass reaching it; a
    /// wrong pass let in nowhere.
    #[test]
    fn a_hub_behind_a_pass_reaches_an_apps_own_link_answered_on_the_apps_thread() {
        let hub = relay::hub("127.0.0.1:0", "J71D-ZD9M-CTB7").unwrap();
        assert!(relay::hub("127.0.0.1:0", " ").is_err(), "no hub without a pass");
        let (surface, inbox) = crate::queued::Queued::new(vec![
            Op::new("signal.play_patch", Effect::Changes, "Play a patch.", json!({ "type": "object" })),
            Op::new("signal.state", Effect::Reads, "What plays.", json!({ "type": "object" })),
        ]);
        let mut ipad = device("ipad-signal", Access::Control);
        ipad.platform = Platform::Ios;
        ipad.app = "Signal".into();
        let linked = link::spawn(
            url(&hub),
            "J71D-ZD9M-CTB7".into(),
            ipad,
            link::surface_answer(surface.clone(), Access::Control, None),
            Arc::new(|| json!({ "song": "Fire" })),
        )
        .unwrap();
        // The app's screen: answers what's waiting on each tick.
        let playing = Arc::new(Mutex::new(String::from("Clean")));
        let screen_stop = Arc::new(AtomicBool::new(false));
        let screen = std::thread::spawn({
            let (playing, stop) = (playing.clone(), screen_stop.clone());
            move || {
                while !stop.load(Ordering::Relaxed) {
                    for call in inbox.waiting() {
                        let answer = match call.op.as_str() {
                            "signal.play_patch" => {
                                *playing.lock().unwrap() = call.args["patch"].as_str().unwrap_or_default().to_owned();
                                Ok(Value::Null)
                            }
                            _ => Ok(json!({ "patch": *playing.lock().unwrap() })),
                        };
                        call.answer(answer);
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        });
        let client = Arc::new(RelayClient::connect(&url(&hub), "J71D-ZD9M-CTB7", "signal mcp on voyager").unwrap());
        let end = Instant::now() + Duration::from_secs(5);
        // Both sides know: the hub lists it, and the link has read the hub's answer (which comes after).
        while client.devices().unwrap().is_empty() || !matches!(linked.last(), Some(Event::Registered { .. })) {
            assert!(Instant::now() < end, "the iPad never registered: {:?}", linked.last());
            std::thread::sleep(Duration::from_millis(20));
        }
        let devices = client.devices().unwrap();
        assert_eq!(
            (devices[0].platform, devices[0].app.as_str(), devices[0].online),
            (Platform::Ios, "Signal", true)
        );
        let remote = RemoteSurface::new(client.clone(), "ipad-signal", Vec::new());
        assert_eq!(
            remote.served().unwrap().as_array().map(Vec::len),
            Some(2),
            "the device says the ops it serves"
        );
        remote.call("signal.play_patch", json!({ "patch": "Lead" })).unwrap();
        assert_eq!(remote.call("signal.state", json!({})).unwrap(), json!({ "patch": "Lead" }));
        assert_eq!(*playing.lock().unwrap(), "Lead");
        assert!(
            RelayClient::connect(&url(&hub), "a-guess", "stranger").is_err(),
            "a wrong pass is let in nowhere"
        );
        screen_stop.store(true, Ordering::Relaxed);
        screen.join().unwrap();
        drop(linked);
    }
}
