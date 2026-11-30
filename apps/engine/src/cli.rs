//! The command line: a client of a running engine, over the same HTTP
//! routes every other front end uses.

use std::time::Duration;

use serde_json::{Map, Value, json};

fn engine() -> String {
    std::env::var("STUDIO_ENGINE").unwrap_or_else(|_| format!("http://{}", crate::DEFAULT_ADDR))
}

fn client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(600))
        .build()
        .map_err(|why| why.to_string())
}

/// Send `body` (JSON) to `path`, or GET it with no body. The engine's
/// answer, or why there wasn't one.
fn request(path: &str, body: Option<&Value>) -> Result<reqwest::blocking::Response, String> {
    let url = format!("{}{path}", engine());
    let request = match body {
        Some(body) => client()?
            .post(&url)
            .header("content-type", "application/json")
            .body(body.to_string()),
        None => client()?.get(&url),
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
        ["seek", seconds] => act(json!({ "action": "seek", "seconds": seconds.parse::<f64>().map_err(|_| format!("{seconds} isn't a number of seconds"))? })),
        ["do", name, ..] => act(action(name, args.get(2..).unwrap_or_default())),
        ["open", file] => {
            let path = std::fs::canonicalize(file).map_err(|why| format!("{file}: {why}"))?;
            let text = request("/open", Some(&json!({ "path": path })))?.text().map_err(|why| why.to_string())?;
            let answer: Value = serde_json::from_str(&text).map_err(|why| why.to_string())?;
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
            let response = request("/render", Some(&body))?;
            let header = |name: &str| -> f64 { response.headers().get(name).and_then(|v| v.to_str().ok()?.parse().ok()).unwrap_or(0.0) };
            let (micros, seconds) = (header("x-render-micros"), header("x-render-seconds"));
            let wav = response.bytes().map_err(|why| why.to_string())?;
            std::fs::write(out, &wav).map_err(|why| format!("writing {out}: {why}"))?;
            println!("rendered {seconds} s to {out} in {:.1} ms ({:.0}× real time)", micros / 1_000.0, seconds * 1e6 / micros.max(1.0));
            Ok(())
        }
        _ => Err("usage: engine [serve] | play | stop | seek <seconds> | status | stats | open <song.rpp|song.json> | render [--seconds <n>] --out <file.wav> | do <action> [field=value…] | actions".into()),
    }
}
