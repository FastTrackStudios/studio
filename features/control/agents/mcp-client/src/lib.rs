//! A client of an app's `mcp` server over stdio, for the apps' integration
//! tests: the server started and asked to initialize, its tools called, its
//! end waited for.
//!
//! **A server that ends early says why.** What the server printed on its
//! stderr is kept, and so is that of every headless app it started
//! (`STUDIO_HEADLESS_LOG`, set here to a folder of the client's own): when
//! the server closes while it's being asked something, the panic carries how
//! it ended and the end of both.
//!
//! **Only a few at once** ([`at_once`]). Each server may start a headless
//! app, a whole engine with its window, and cargo runs a test program's tests
//! on every core: one [`Mcp`] per test starts only when a turn is free, and
//! gives it back when it's dropped or ended. A test that holds one while it
//! starts another could wait for itself: end the first one first.

use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio},
    sync::{Arc, Condvar, Mutex, PoisonError},
    thread::JoinHandle,
};

use serde_json::{Value, json};

/// Where a headless app an `mcp` server starts writes its stderr
/// (`apps/studio/src/agent.rs`).
const HEADLESS_LOG: &str = "STUDIO_HEADLESS_LOG";

/// How many lines of a program's stderr a failure carries.
const TAIL: usize = 40;

/// How many servers run at once in this process: one for every eight of the
/// machine's threads, at least one and at most four.
pub fn at_once() -> usize {
    std::thread::available_parallelism().map_or(1, |threads| (threads.get() / 8).clamp(1, 4))
}

/// `mcp` servers running now, and who waits for one to end.
struct Turns {
    taken: Mutex<usize>,
    given_back: Condvar,
}

// layout:allow(static) one count per process: the tests of a program share the machine, and nothing else
static TURNS: Turns = Turns {
    taken: Mutex::new(0),
    given_back: Condvar::new(),
};

/// A server's place among the [`at_once`] that run: [`Mcp::start`] takes one
/// itself. A test that times the conversation takes its turn first
/// ([`Turn::take`]) and starts the server in it ([`Turn::start`]), so
/// waiting for the others isn't timed.
pub struct Turn(());

impl Turn {
    /// Wait until fewer than [`at_once`] servers run.
    pub fn take() -> Turn {
        let taken = TURNS.taken.lock().unwrap_or_else(PoisonError::into_inner);
        let mut taken = TURNS
            .given_back
            .wait_while(taken, |taken| *taken >= at_once())
            .unwrap_or_else(PoisonError::into_inner);
        *taken += 1;
        Turn(())
    }

    /// Start `command` (`<app> mcp …`) in this turn, and initialize.
    ///
    /// # Panics
    /// When it doesn't start, or ends before it answers, with what it said.
    pub fn start(self, command: Command) -> Mcp {
        Mcp::start_in(self, command)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        *TURNS.taken.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        TURNS.given_back.notify_one();
    }
}

/// An app's `mcp` server, and the conversation with it.
pub struct Mcp {
    /// What it answered to `initialize`: its name, its instructions.
    pub init: Value,
    /// The program, as a failure names it.
    program: String,
    child: Child,
    /// Its stdin: the server ends when it's closed.
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    /// Everything it said on stderr, read on a thread of its own.
    said: Arc<Mutex<String>>,
    reading: Option<JoinHandle<()>>,
    /// The headless apps' stderr, a file each.
    headless: tempfile::TempDir,
    asked: u64,
    _turn: Turn,
}

impl Mcp {
    /// Start `command` (`<app> mcp …`) when a turn is free, and initialize.
    ///
    /// # Panics
    /// When it doesn't start, or ends before it answers, with what it said.
    pub fn start(command: Command) -> Mcp {
        Turn::take().start(command)
    }

    fn start_in(turn: Turn, mut command: Command) -> Mcp {
        let headless = tempfile::Builder::new()
            .prefix("mcp-headless-")
            .tempdir()
            .expect("a folder for the headless apps' logs");
        let program = Path::new(command.get_program())
            .file_name()
            .map_or_else(|| "the".to_owned(), |name| name.to_string_lossy().into_owned());
        let mut child = command
            .env(HEADLESS_LOG, headless.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap_or_else(|why| panic!("{program} mcp doesn't start: {why}"));
        let said = Arc::new(Mutex::new(String::new()));
        let reading = {
            let (stderr, said) = (BufReader::new(child.stderr.take().expect("its stderr")), said.clone());
            std::thread::spawn(move || {
                for line in stderr.lines().map_while(Result::ok) {
                    let mut said = said.lock().unwrap_or_else(PoisonError::into_inner);
                    said.push_str(&line);
                    said.push('\n');
                }
            })
        };
        let mut mcp = Mcp {
            init: Value::Null,
            program,
            input: child.stdin.take(),
            output: BufReader::new(child.stdout.take().expect("its stdout")),
            child,
            said,
            reading: Some(reading),
            headless,
            asked: 0,
            _turn: turn,
        };
        let client = json!({ "protocolVersion": "2025-06-18", "clientInfo": { "name": "test" }, "capabilities": {} });
        mcp.init = mcp.ask("initialize", client);
        mcp.write(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        mcp
    }

    /// `method`'s result.
    ///
    /// # Panics
    /// When the server refuses it, or ends instead of answering.
    pub fn ask(&mut self, method: &str, params: Value) -> Value {
        self.asked += 1;
        let id = self.asked;
        if !self.write(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })) {
            self.closed(method);
        }
        loop {
            let mut line = String::new();
            if self.output.read_line(&mut line).unwrap_or(0) == 0 {
                self.closed(method);
            }
            let reply: Value = serde_json::from_str(&line)
                .unwrap_or_else(|why| panic!("{} mcp answered {method} with no JSON ({why}): {line}", self.program));
            if reply["id"] == json!(id) {
                return reply.get("result").cloned().unwrap_or_else(|| panic!("{method}: {reply}"));
            }
        }
    }

    /// Tool `name`'s answer (its text read as JSON), or what refused it.
    pub fn call(&mut self, name: &str, args: Value) -> Result<Value, String> {
        let result = self.ask("tools/call", json!({ "name": name, "arguments": args }));
        answer(&result)
    }

    /// Tool `name`'s answer.
    ///
    /// # Panics
    /// When it's refused.
    pub fn must(&mut self, name: &str, args: Value) -> Value {
        self.call(name, args.clone()).unwrap_or_else(|why| panic!("{name} {args}: {why}"))
    }

    /// The names of the tools it lists.
    pub fn tools(&mut self) -> Vec<String> {
        let listed = self.ask("tools/list", json!({}));
        listed["tools"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|tool| tool["name"].as_str().map(str::to_owned))
            .collect()
    }

    /// End the server as a client does, by closing its stdin (a headless app
    /// it started for itself goes with it): everything it said on stderr.
    ///
    /// # Panics
    /// When it ends as a failure.
    pub fn end(mut self) -> String {
        let status = self.over();
        assert!(
            status.is_some_and(|status| status.success()),
            "{}",
            self.why("ended as a failure", status)
        );
        self.said()
    }

    /// Whether `message` was sent: not when the server is gone.
    fn write(&mut self, message: &Value) -> bool {
        self.input.as_mut().is_some_and(|input| writeln!(input, "{message}").is_ok())
    }

    /// Its stdin closed, its end waited for, its stderr read to the end.
    fn over(&mut self) -> Option<ExitStatus> {
        drop(self.input.take());
        let status = self.child.wait().ok();
        if let Some(reading) = self.reading.take() {
            let _ = reading.join(); // It only reads: nothing in it panics.
        }
        status
    }

    fn said(&self) -> String {
        self.said.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn closed(&mut self, method: &str) -> ! {
        let status = self.over();
        panic!("{}", self.why(&format!("closed while asked {method}"), status));
    }

    /// What happened, how the server ended, and the end of what it and its
    /// headless apps said.
    fn why(&self, what: &str, status: Option<ExitStatus>) -> String {
        let status = status.map_or_else(|| "its end unknown".to_owned(), |status| status.to_string());
        let mut why = format!("{} mcp {what} ({status}); it said:\n{}", self.program, tail(&self.said()));
        let mut logs: Vec<_> = std::fs::read_dir(self.headless.path())
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect();
        logs.sort();
        if logs.is_empty() {
            why.push_str("\nit started no headless app");
        }
        for log in logs {
            let text = std::fs::read(&log)
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                .unwrap_or_default();
            why.push_str(&format!(
                "\nthe headless app it started said ({}):\n{}",
                log.file_name().unwrap_or_default().to_string_lossy(),
                tail(&text)
            ));
        }
        why
    }
}

impl Drop for Mcp {
    /// A test that failed halfway: the server is asked to end as
    /// [`end`](Self::end) asks it, so the headless app it started goes too.
    fn drop(&mut self) {
        if self.reading.is_some() {
            self.over();
        }
    }
}

/// A tool call's result (its text read as JSON), or what refused it.
pub fn answer(result: &Value) -> Result<Value, String> {
    let parts = result["content"].as_array();
    let text = parts
        .and_then(|parts| parts.iter().find(|part| part["type"] == "text"))
        .and_then(|part| part["text"].as_str())
        .unwrap_or_default()
        .to_owned();
    if result["isError"] == true {
        Err(text)
    } else {
        Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }
}

/// The last [`TAIL`] lines of `text`, or that there are none.
fn tail(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() {
        "(nothing)".to_owned()
    } else {
        lines[lines.len().saturating_sub(TAIL)..].join("\n")
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// A server written in shell: `answers` run for each line it's asked.
    fn server(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    /// Answers every request with its id and `{"text": …}` as a tool does.
    const ECHO: &str = r#"while read -r line; do
        id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
        [ -n "$id" ] && echo "{\"id\":$id,\"result\":{\"content\":[{\"type\":\"text\",\"text\":\"{\\\"n\\\":$id}\"}],\"isError\":false}}"
    done; echo bye >&2"#;

    fn failure(run: impl FnOnce() + std::panic::UnwindSafe) -> String {
        let why = std::panic::catch_unwind(run).expect_err("it fails");
        why.downcast_ref::<String>().cloned().unwrap_or_default()
    }

    #[test]
    fn a_server_is_asked_and_ended_and_what_it_said_is_given_back() {
        let mut mcp = Mcp::start(server(ECHO));
        assert_eq!(
            mcp.must("any", json!({})),
            json!({ "n": 2 }),
            "the second thing asked, after initialize"
        );
        assert_eq!(mcp.end(), "bye\n");
    }

    #[test]
    fn a_server_that_closes_early_says_why_and_so_does_the_headless_app_it_started() {
        let why = failure(|| {
            Mcp::start(server(
                "echo 'no sound card' > \"$STUDIO_HEADLESS_LOG/headless-1.log\"; echo 'the headless Session ended' >&2; exit 3",
            ));
        });
        for part in [
            "sh mcp closed while asked initialize",
            "exit status: 3",
            "the headless Session ended",
            "headless-1.log",
            "no sound card",
        ] {
            assert!(why.contains(part), "{part}: {why}");
        }
    }

    #[test]
    fn a_server_that_ends_as_a_failure_says_why() {
        let why = failure(|| {
            Mcp::start(server(&format!("{ECHO}; echo 'could not save' >&2; exit 1"))).end();
        });
        assert!(
            why.contains("ended as a failure") && why.contains("could not save") && why.contains("no headless app"),
            "{why}"
        );
    }

    #[test]
    fn a_refusal_is_given_as_what_refused_it() {
        let refused = json!({ "isError": true, "content": [{ "type": "text", "text": "no such track" }] });
        assert_eq!(answer(&refused), Err("no such track".to_owned()));
        let plain = json!({ "content": [{ "type": "image" }, { "type": "text", "text": "done" }] });
        assert_eq!(answer(&plain), Ok(json!("done")));
    }

    /// More servers than there are turns: never more than [`at_once`] run,
    /// and each gets its turn.
    #[test]
    fn no_more_servers_run_at_once_than_there_are_turns() {
        let most = Mutex::new(0);
        std::thread::scope(|scope| {
            for _ in 0..at_once() * 3 {
                scope.spawn(|| {
                    let mcp = Mcp::start(server(ECHO));
                    let now = *TURNS.taken.lock().unwrap_or_else(PoisonError::into_inner);
                    let mut most = most.lock().unwrap();
                    *most = now.max(*most);
                    drop(most);
                    mcp.end();
                });
            }
        });
        assert!((1..=at_once()).contains(&*most.lock().unwrap()));
    }

    #[test]
    fn only_the_end_of_a_long_log_is_carried() {
        let long: String = (0..100).map(|n| format!("line {n}\n")).collect();
        let kept = tail(&long);
        assert!(kept.starts_with("line 60\n") && kept.ends_with("line 99"), "{kept}");
        assert_eq!(tail(""), "(nothing)");
    }
}
