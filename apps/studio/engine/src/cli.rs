//! The command line: a client of a running engine, over the same HTTP
//! routes every other front end uses.

use std::time::Duration;

use serde_json::{Map, Value, json};

fn engine() -> String {
    std::env::var("STUDIO_ENGINE").unwrap_or_else(|_| format!("http://{}", crate::DEFAULT_ADDR))
}

/// How long an answer is waited for: ten minutes, or (`None`) as long as
/// it takes.
fn client(timeout: Option<Duration>) -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .timeout(timeout)
        .build()
        .map_err(|why| why.to_string())
}

/// Send `body` (JSON) to `path`, or GET it with no body. The engine's
/// answer, or why there wasn't one.
fn request(path: &str, body: Option<&Value>) -> Result<reqwest::blocking::Response, String> {
    request_waiting(path, body, Some(Duration::from_secs(600)))
}

/// [`request`], waiting `timeout` for the answer.
fn request_waiting(path: &str, body: Option<&Value>, timeout: Option<Duration>) -> Result<reqwest::blocking::Response, String> {
    let url = format!("{}{path}", engine());
    let request = match body {
        Some(body) => client(timeout)?
            .post(&url)
            .header("content-type", "application/json")
            .body(body.to_string()),
        None => client(timeout)?.get(&url),
    };
    // An engine on another computer asks for its token (`serve --token-file`).
    let token = std::env::var_os("STUDIO_ENGINE_TOKEN_FILE").map(|file| crate::http::token_in(std::path::Path::new(&file)));
    let request = match token.transpose()? {
        Some(token) => request.bearer_auth(token),
        None => request,
    };
    let response = request
        .send()
        .map_err(|why| format!("the engine at {} is unreachable: {why}", engine()))?;
    if response.status().is_success() {
        return Ok(response);
    }
    let body = response.text().unwrap_or_default();
    // A refusal is the action's error as JSON; say it in words.
    Err(serde_json::from_str::<Value>(&body).map_or(body, |refused| refused.to_string()))
}

fn json_of(path: &str) -> Result<Value, String> {
    let text = request(path, None)?.text().map_err(|why| why.to_string())?;
    serde_json::from_str(&text).map_err(|why| why.to_string())
}

/// POST `body` to `path`; the answer as JSON.
fn post(path: &str, body: &Value) -> Result<Value, String> {
    let text = request(path, Some(body))?.text().map_err(|why| why.to_string())?;
    serde_json::from_str(&text).map_err(|why| why.to_string())
}

/// `folder`, absolute: the engine may run somewhere else on this machine.
/// It may not exist yet.
fn absolute(folder: &str) -> Result<String, String> {
    let path = std::path::Path::new(folder);
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().map_err(|why| why.to_string())?.join(path)
    };
    Ok(path.display().to_string())
}

/// Run an action: `{"action": name, field: value…}`.
fn act(action: Value) -> Result<(), String> {
    request("/action", Some(&action)).map(drop)
}

/// `set_tempo bpm=90` as `{"action": "set_tempo", "bpm": 90.0}`.
fn action(name: &str, fields: &[String]) -> Value {
    let mut action = Map::from_iter([("action".to_owned(), json!(name))]);
    for field in fields {
        let (key, value) = field.split_once('=').unwrap_or((field, ""));
        // JSON where it is (a number, true, `{"id": 1, …}`), otherwise text.
        let value = serde_json::from_str::<Value>(value).unwrap_or_else(|_| json!(value));
        action.insert(key.into(), value);
    }
    Value::Object(action)
}

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|arg| arg == name)
        .and_then(|n| args.get(n + 1))
        .map(String::as_str)
}

pub fn run(args: &[String]) -> Result<(), String> {
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["play"] => act(json!({ "action": "play" })),
        ["stop"] => act(json!({ "action": "stop" })),
        // The armed tracks from the playhead; `stop` ends it, the takes in.
        ["record"] => act(json!({ "action": "recorder.start_recording" })),
        ["seek", seconds] => act(json!({ "action": "seek", "seconds": seconds.parse::<f64>().map_err(|_| format!("{seconds} isn't a number of seconds"))? })),
        ["do", name, ..] => act(action(name, args.get(2..).unwrap_or_default())),
        ["new", folder] => {
            let answer = post("/new", &json!({ "path": absolute(folder)? }))?;
            println!("made {}", answer["folder"].as_str().unwrap_or(folder));
            Ok(())
        }
        ["save"] => {
            let answer = post("/save", &json!({}))?;
            println!("saved {}", answer["file"].as_str().unwrap_or_default());
            Ok(())
        }
        ["import", file] => {
            let path = std::fs::canonicalize(file).map_err(|why| format!("{file}: {why}"))?;
            let answer = post("/import", &json!({ "path": path }))?;
            println!("imported {file}: {} actions, one undo step", answer["actions"]);
            Ok(())
        }
        ["open", file] | ["open", file, "--prepare"] | ["open", "--prepare", file] => {
            let path = std::fs::canonicalize(file).map_err(|why| format!("{file}: {why}"))?;
            let prepare = args.iter().any(|arg| arg == "--prepare");
            let answer = post("/open", &json!({ "path": path, "prepare": prepare }))?;
            if prepare {
                let prepared = &answer["prepared"];
                println!("prepared with the golden template: {} actions, one undo step", prepared["actions"]);
                let chart = &prepared["chart"];
                match chart["chart"].as_str().unwrap_or_default() {
                    "applied" => {
                        println!("  the chart {} laid over the song: {} sections at {} bpm", chart["file"].as_str().unwrap_or("given"), chart["sections"], chart["bpm"]);
                        if let Some(lyrics) = chart["lyrics"].as_str() {
                            println!("  its lyrics from {lyrics}");
                        }
                    }
                    "already_laid" => println!("  the song keeps its chart already ({}): not laid again", chart["file"].as_str().unwrap_or("given")),
                    "several_charts" => println!("  several .kf files beside the song, so no chart laid: {}", chart["files"]),
                    "not_applied" => println!("  the chart {} not laid: {}", chart["file"].as_str().unwrap_or("given"), chart["why"].as_str().unwrap_or_default()),
                    _ => {}
                }
                for note in prepared["notes"].as_array().into_iter().flatten() {
                    println!("  {}", note.as_str().unwrap_or_default());
                }
            }
            if let Some(how) = answer["session"].as_str() {
                let said = match how {
                    "history" => "its history".to_string(),
                    "history_and_text" => format!("its history, and its edited text imported on top ({} actions, one undo step)", answer["actions"]),
                    "text" => "a history built from its text".to_string(),
                    _ => "a new, empty session".to_string(),
                };
                println!("opened {}: {said}", answer["folder"].as_str().unwrap_or(file));
                return Ok(());
            }
            let not_carried = answer["not_carried"].as_array().cloned().unwrap_or_default();
            if !not_carried.is_empty() {
                println!("opened; not carried ({}):", not_carried.len());
            }
            for entry in &not_carried {
                println!("  {}", entry["said"].as_str().unwrap_or_default());
            }
            Ok(())
        }
        ["status"] => {
            let status = json_of("/status")?;
            let transport = &status["transport"];
            let playing = if transport["playing"] == json!(true) { "playing" } else { "stopped" };
            println!("{playing} at {:.3} s (beat {:.2}), {} bpm", status["position_seconds"].as_f64().unwrap_or(0.0), status["position_beats"].as_f64().unwrap_or(0.0), transport["bpm"]);
            println!("loop {} {}, metronome {}", if transport["looping"] == json!(true) { "on" } else { "off" }, transport["loop_range"], if transport["metronome"] == json!(true) { "on" } else { "off" });
            println!("{} tracks, {} items", status["project"]["tracks"], status["project"]["items"]);
            println!("device {}: {}", status["device"]["name"], status["device"]["status"]);
            Ok(())
        }
        ["stats"] => {
            let stats = json_of("/stats")?;
            println!("{:<18} {:>8} {:>8} {:>10} {:>10} {:>6} {:>8}", "", "load", "peak", "99% under", "longest", "over", "latency");
            for meter in stats["processors"].as_array().into_iter().flatten() {
                let (s, number) = (&meter["stats"], |value: &Value| value.as_f64().unwrap_or(0.0));
                println!(
                    "{:<18} {:>7.3}% {:>7.2}% {:>7.0} µs {:>7.1} µs {:>6.0} {:>8.0}",
                    meter["name"].as_str().unwrap_or("?"),
                    number(&s["load_percent"]),
                    number(&s["peak_load_percent"]),
                    number(&s["p99_micros"]),
                    number(&s["max_micros"]),
                    number(&s["over_budget"]),
                    number(&meter["latency_frames"]),
                );
            }
            Ok(())
        }
        ["actions"] => {
            println!("{}", serde_json::to_string_pretty(&json_of("/actions")?).map_err(|why| why.to_string())?);
            Ok(())
        }
        ["render", ..] => {
            let out = flag(args, "--out").ok_or("render [--seconds <n>] --out <file.wav>")?;
            let body = match flag(args, "--seconds") {
                Some(seconds) => json!({ "seconds": seconds.parse::<f64>().map_err(|_| format!("{seconds} isn't a number of seconds"))? }),
                None => json!({}),
            };
            // A song with plug-ins renders slower than it plays: waited for
            // however long it takes.
            let response = request_waiting("/render", Some(&body), None)?;
            let header = |name: &str| -> f64 { response.headers().get(name).and_then(|v| v.to_str().ok()?.parse().ok()).unwrap_or(0.0) };
            let (micros, seconds) = (header("x-render-micros"), header("x-render-seconds"));
            let wav = response.bytes().map_err(|why| why.to_string())?;
            std::fs::write(out, &wav).map_err(|why| format!("writing {out}: {why}"))?;
            println!("rendered {seconds} s to {out} in {:.1} ms ({:.0}× real time)", micros / 1_000.0, seconds * 1e6 / micros.max(1.0));
            Ok(())
        }
        _ => Err("usage: engine [serve] | play | record | stop | seek <seconds> | status | stats | new <folder> | open <folder|song.rpp|song.json> [--prepare] | save | import <file.session> | render [--seconds <n>] --out <file.wav> | do <action> [field=value…] | actions".into()),
    }
}
