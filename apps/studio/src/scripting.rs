//! What an agent reaches beside the actions: each op's schema
//! (`read.describe_action`), the ops by a word (`read.find_actions`), and
//! Luau over every op (`script.run`, one undo step a run; `studio script`;
//! MCP's `script` tool). The scripts are architect's (`architect-luau`):
//! sandboxed, budgeted, run on the caller's thread, never the light loop's.

use std::sync::Arc;

use architect_surface::{Effect, Fault, Joined, Op, Surface};
use serde_json::{Value, json};

/// `base` with the agent's ops joined to it, the workflows' among them.
pub fn with_scripting(base: Arc<dyn Surface>) -> Arc<dyn Surface> {
    let guided: Arc<dyn Surface> = Arc::new(workflows::lens::Workflows::new(base.clone(), now_s));
    let base: Arc<dyn Surface> = Arc::new(Joined::new(vec![base, guided]));
    let agent: Arc<dyn Surface> = Arc::new(Agent::new(base.clone()));
    Arc::new(Joined::new(vec![base, agent]))
}

/// This computer's clock, seconds since 1970.
pub(crate) fn now_s() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// The Luau runtime over `surface`: every module a table
/// (`lighting.change{…}`), `call(name, args)` for any op, `describe(name)`,
/// `ops()`, `print`.
pub fn scripts(surface: Arc<dyn Surface>) -> architect_luau::Runtime {
    architect_luau::Runtime::new("studio", surface)
}

/// The agent's own ops over `base`.
pub struct Agent {
    base: Arc<dyn Surface>,
    ops: Vec<Op>,
}

impl Agent {
    pub fn new(base: Arc<dyn Surface>) -> Agent {
        let ops = vec![
            Op::new(
                "read.describe_action",
                Effect::Reads,
                "One action's (or op's) schemas: its name, effect, description, the JSON Schema of its arguments (`input`) and of its answer when known. `name`: `lighting_item.edit_lighting`, `show.set_values`, `lighting.change`…",
                json!({ "type": "object", "properties": { "name": { "type": "string" } }, "required": ["name"] }),
            ),
            Op::new(
                "read.find_actions",
                Effect::Reads,
                "Every action and op whose name or summary has `query` in it (all of them with none), each with its effect and one-line summary. Narrow with `module` (`lighting`, `show`, `lighting_item`).",
                json!({ "type": "object", "properties": { "query": { "type": "string" }, "module": { "type": "string" } } }),
            ),
            Op::new(
                "script.run",
                Effect::Changes,
                "Run a Luau script against every action and read, as one undo step (taken back whole if it fails). `source` (the script), `args` (what it sees as `args`), `name` (for its errors), `song` (run it all on that song, open or not: a setlist entry's title or id, or its session folder; its undo step is that song's). `with_song(song, function() … end)` runs part of a script on another song. In it each module is a table (`lighting.change{section = \"Chorus\", colour = \"Red\"}`, `read.get_transport{}`), `call(name, args)` reaches any op by name, and `describe(name)`, `ops()`, `print`. A refused call raises a table (`class`, `message`, `see`) that `pcall` catches. Answers the script's value, what it printed and how many calls it made. Sandboxed: no files, network or processes; 30 s and 64 MiB at most.",
                json!({ "type": "object", "properties": { "source": { "type": "string" }, "args": {}, "name": { "type": "string" }, "song": { "type": "string" } }, "required": ["source"] }),
            ),
        ];
        Agent { base, ops }
    }
}

impl Surface for Agent {
    fn ops(&self) -> &[Op] {
        &self.ops
    }

    fn call(&self, op: &str, args: Value) -> Result<Value, Fault> {
        let name = self.op(op)?.name.clone();
        match name.as_str() {
            "read.describe_action" => {
                let asked = args["name"]
                    .as_str()
                    .ok_or_else(|| Fault::bad_arguments("read.describe_action", "`name` is an action's name"))?;
                let op = self.base.op(asked).or_else(|_| self.op(asked))?;
                Ok(
                    json!({ "name": op.name, "effect": op.effect, "description": op.description, "input": op.input, "output": op.output, "unavailable": op.unavailable }),
                )
            }
            "read.find_actions" => {
                let query = args["query"].as_str().unwrap_or_default().to_lowercase();
                let module = args["module"].as_str();
                let found: Vec<Value> = self
                    .base
                    .ops()
                    .iter()
                    .chain(self.ops.iter())
                    .filter(|op| module.is_none_or(|m| op.module() == m))
                    .filter(|op| query.is_empty() || op.name.to_lowercase().contains(&query) || op.summary.to_lowercase().contains(&query))
                    .map(|op| json!({ "name": op.name, "effect": op.effect, "summary": op.summary }))
                    .collect();
                Ok(json!({ "count": found.len(), "actions": found }))
            }
            "script.run" => {
                let source = args["source"]
                    .as_str()
                    .ok_or_else(|| Fault::bad_arguments("script.run", "`source` is the script's text"))?;
                let script = args["name"].as_str().unwrap_or("script");
                let given = if args["args"].is_null() { json!({}) } else { args["args"].clone() };
                let song = args["song"].as_str().filter(|song| !song.trim().is_empty());
                let source = with_song_prelude(source);
                let ran = on_song(&*self.base, song, || {
                    scripts(self.base.clone())
                        .run(script, &source, given, &architect_luau::Cancel::new())
                        .map_err(|error| error.to_fault())
                })?;
                Ok(json!({ "value": ran.value, "printed": ran.printed, "calls": ran.calls }))
            }
            other => unreachable!("{other} is in the list"),
        }
    }
}

/// The op that points calls at another song (`crate::agent::USE_SONG`):
/// served where a connection can (a running Studio's).
const USE_SONG: &str = "studio.use_song";

/// `run` with `base`'s calls on `song` (none: as they are), put back after.
fn on_song<T>(base: &dyn Surface, song: Option<&str>, run: impl FnOnce() -> Result<T, Fault>) -> Result<T, Fault> {
    let Some(song) = song else { return run() };
    let before = base.call(USE_SONG, json!({ "song": song }))?["before"].clone();
    let ran = run();
    base.call(USE_SONG, json!({ "song": before }))?;
    ran
}

/// `with_song(song, f)` for a script: `f` run with every call on `song`
/// (a setlist entry's title or id, or its session folder), the song before
/// put back after, whether `f` returns or raises. Put on the script's
/// first line, so its own lines keep their numbers.
fn with_song_prelude(source: &str) -> String {
    format!(
        "local function with_song(song, f) local before = call(\"{USE_SONG}\", {{song = song}}).before; local ok, result = pcall(f); call(\"{USE_SONG}\", {{song = before}}); if not ok then error(result, 0) end; return result end; {source}"
    )
}

#[cfg(test)]
mod tests {
    use architect_surface::testing::Notes;

    use super::*;

    fn surface() -> Arc<dyn Surface> {
        with_scripting(Arc::new(Notes::new()))
    }

    #[test]
    fn an_action_is_described_with_its_schema() {
        let described = surface()
            .call("read.describe_action", json!({ "name": "script.run" }))
            .expect("described");
        assert_eq!(described["input"]["required"], json!(["source"]));
    }

    #[test]
    fn an_unknown_action_is_refused() {
        assert!(surface().call("read.describe_action", json!({ "name": "no.such_thing" })).is_err());
    }

    #[test]
    fn actions_are_found_by_a_word() {
        let found = surface().call("read.find_actions", json!({ "query": "describe" })).expect("found");
        assert_eq!(found["actions"][0]["name"], "read.describe_action");
    }

    #[test]
    fn a_script_calls_ops_and_answers() {
        let ran = surface()
            .call(
                "script.run",
                json!({ "source": "print(args.n) return args.n + 1", "args": { "n": 41 } }),
            )
            .expect("ran");
        assert_eq!(ran["value"], 42);
        assert_eq!(ran["printed"], json!(["41"]));
    }

    /// A connection's song as `studio.use_song` points it, and the song
    /// each `notes.add` was made on.
    struct Songs {
        ops: Vec<Op>,
        song: std::sync::Mutex<Option<String>>,
        added: std::sync::Mutex<Vec<(String, Option<String>)>>,
    }

    impl Surface for Songs {
        fn ops(&self) -> &[Op] {
            &self.ops
        }

        fn call(&self, op: &str, args: Value) -> Result<Value, Fault> {
            let mut song = self.song.lock().unwrap();
            match op {
                USE_SONG => {
                    let before = std::mem::replace(&mut *song, args["song"].as_str().map(str::to_owned));
                    Ok(json!({ "song": *song, "before": before }))
                }
                _ => {
                    self.added
                        .lock()
                        .unwrap()
                        .push((args["text"].as_str().unwrap_or_default().to_owned(), song.clone()));
                    Ok(json!(null))
                }
            }
        }
    }

    fn songs() -> (Arc<Songs>, Arc<dyn Surface>) {
        let songs = Arc::new(Songs {
            ops: vec![
                Op::new(USE_SONG, Effect::Changes, "Point calls at a song.", json!({ "type": "object" })),
                Op::new("notes.add", Effect::Changes, "Add a note.", json!({ "type": "object" })),
            ],
            song: std::sync::Mutex::new(None),
            added: std::sync::Mutex::new(Vec::new()),
        });
        (songs.clone(), with_scripting(songs))
    }

    #[test]
    fn a_script_runs_on_the_song_it_names_and_puts_the_song_back() {
        let (songs, surface) = songs();
        surface
            .call("script.run", json!({ "source": "notes.add{text = 'b'}", "song": "She's American" }))
            .expect("ran");
        assert_eq!(songs.added.lock().unwrap()[0], ("b".to_owned(), Some("She's American".to_owned())));
        assert_eq!(*songs.song.lock().unwrap(), None, "the song before, back");
    }

    #[test]
    fn with_song_runs_part_of_a_script_on_another_song_even_when_it_raises() {
        let (songs, surface) = songs();
        let source = "notes.add{text = 'open'}\nwith_song('B', function() notes.add{text = 'b'} end)\nlocal ok = pcall(with_song, 'C', function() error('no') end)\nnotes.add{text = 'after'}\nreturn ok";
        let ran = surface.call("script.run", json!({ "source": source })).expect("ran");
        assert_eq!(ran["value"], false, "the raise came through");
        let added = songs.added.lock().unwrap().clone();
        assert_eq!(
            added,
            [
                ("open".to_owned(), None),
                ("b".to_owned(), Some("B".to_owned())),
                ("after".to_owned(), None)
            ]
        );
    }

    #[test]
    fn the_prelude_keeps_a_scripts_line_numbers() {
        let fault = surface()
            .call("script.run", json!({ "source": "local x = 1\nerror('no')" }))
            .expect_err("refused");
        assert!(fault.message.contains(":2"), "{fault}");
    }

    #[test]
    fn a_broken_script_is_refused_with_its_line() {
        let fault = surface()
            .call("script.run", json!({ "source": "local x = 1\nerror('no')" }))
            .expect_err("refused");
        assert!(fault.message.contains("no"), "{fault}");
    }
}
