//! The app's test: the real binary starts, does its one thing (reads a
//! chart and prints its structure, and renders it to SVG), and exits.

use std::io::Write;
use std::process::{Command, Stdio};

const CHART: &str = "Smoke Test - Keyflow\n4/4 120bpm #C\n\nVS\nG C Em D\n";

fn kf(args: &[&str]) -> std::process::Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_kf"))
        .args(args)
        // Exporting off: no network in tests.
        .env("OTEL_SDK_DISABLED", "true")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("kf starts");
    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(CHART.as_bytes())
        .expect("the chart is written");
    child.wait_with_output().expect("kf exits")
}

#[test]
fn parse_prints_the_chart_structure() {
    let out = kf(&["parse", "-"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "exit {:?}: {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("Smoke Test"), "{stdout}");
}

#[test]
fn svg_renders_the_chart() {
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("kf-starts.svg");
    let out = kf(&["svg", "-", "-o", path.to_str().expect("a UTF-8 path")]);
    assert!(
        out.status.success(),
        "exit {:?}: {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    let svg = std::fs::read_to_string(&path).expect("the SVG was written");
    assert!(svg.contains("<svg"), "not an SVG");
}

#[test]
fn a_chart_is_written_for_other_programs_and_read_back() {
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    let (score, song) = (folder.join("kf-export.musicxml"), folder.join("kf-export.mid"));
    for (command, path) in [("export-musicxml", &score), ("export-midi", &song)] {
        let out = kf(&[command, "-", "-o", path.to_str().expect("a UTF-8 path")]);
        assert!(out.status.success(), "{command}: {}", String::from_utf8_lossy(&out.stderr));
    }
    assert!(std::fs::read(&song).expect("the MIDI file was written").starts_with(b"MThd"));
    let back = kf(&["musicxml-kf", score.to_str().expect("a UTF-8 path")]);
    let text = String::from_utf8_lossy(&back.stdout);
    assert!(text.contains("Smoke Test") && text.contains("VS\nG  C  Em  D"), "{text}");
}

#[test]
fn a_bad_command_fails() {
    let out = kf(&["no-such-command"]);
    assert!(!out.status.success());
}
