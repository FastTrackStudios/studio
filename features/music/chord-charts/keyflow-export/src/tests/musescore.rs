//! Every export opened in MuseScore, which reads a wrong bar without a word:
//! what it made of each is saved as its own file and looked through.
//!
//! `cargo test -p keyflow-export -- --ignored musescore`, with `mscore` (or
//! the program `MUSESCORE` names) on the path. It runs with folders of its
//! own: nobody's settings are read or written. The pictures are left in the
//! folder it names, to be looked at.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use roxmltree::Document;

use super::{charts::CASES, xml};

/// MuseScore's own reading of a score, and what is wrong with it.
fn wrong_in(text: &str) -> Vec<String> {
    let score = Document::parse(text).expect("MuseScore's file is XML");
    let mut out = Vec::new();
    for (nth, bar) in score.descendants().filter(|node| node.has_tag_name("Measure")).enumerate() {
        // A bar that isn't as long as its meter carries its own length; so
        // does the one a long rest is drawn in.
        let long_rest = bar.children().any(|node| node.has_tag_name("multiMeasureRest"));
        if let Some(length) = bar.attribute("len").filter(|_| !long_rest) {
            out.push(format!("bar {} is {length} long", nth + 1));
        }
    }
    if !score.descendants().any(|node| node.has_tag_name("Measure")) {
        out.push("no bars".to_owned());
    }
    out
}

/// Runs MuseScore over `jobs`, all in one go.
fn convert(folder: &Path, jobs: &[(String, String)]) {
    let list: Vec<String> = jobs
        .iter()
        .map(|(from, to)| format!("{{\"in\":{from:?},\"out\":{to:?}}}"))
        .collect();
    let job = folder.join("job.json");
    std::fs::write(&job, format!("[{}]", list.join(","))).expect("the job is written");
    let program = std::env::var("MUSESCORE").unwrap_or_else(|_| "mscore".to_owned());
    let mut command = Command::new(&program);
    for (name, own) in [
        ("HOME", "home"),
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_CACHE_HOME", "cache"),
    ] {
        let own = folder.join(own);
        std::fs::create_dir_all(&own).expect("a folder of its own");
        command.env(name, own);
    }
    let said = std::fs::File::create(folder.join("said.txt")).expect("a file for what it says");
    command
        .env("QT_QPA_PLATFORM", "offscreen")
        .args(["-r", "90", "-j"])
        .arg(&job)
        .stdin(Stdio::null())
        .stdout(said.try_clone().expect("the same file"))
        .stderr(said);
    let mut child = command.spawn().unwrap_or_else(|why| panic!("{program} should start: {why}"));
    // Four minutes, looked at five times a second.
    for _ in 0..1200 {
        if let Some(status) = child.try_wait().expect("it can be asked") {
            assert!(
                status.success(),
                "{program} ended with {status}: {}",
                folder.join("said.txt").display()
            );
            return;
        }
        std::thread::park_timeout(Duration::from_millis(200));
    }
    child.kill().expect("it can be stopped");
    panic!("{program} took more than four minutes");
}

#[test]
#[ignore = "integration: needs MuseScore 4 (`mscore`)"]
fn musescore_opens_every_export_with_every_bar_whole() {
    let folder = std::env::temp_dir().join(format!("keyflow-export-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("a folder for the files");
    let mut names: Vec<String> = CASES.iter().map(|case| case.name.to_owned()).collect();
    for case in CASES {
        std::fs::write(folder.join(format!("{}.musicxml", case.name)), xml(case.text)).expect("the export is written");
    }
    // One with a beat missing: this must be seen.
    let short = xml(CASES.iter().find(|case| case.name == "header").expect("the chart").text);
    let note = short.rfind("<note>").expect("a note");
    let ends = note + short[note..].find("</note>").expect("its end") + "</note>".len();
    std::fs::write(folder.join("broken.musicxml"), format!("{}{}", &short[..note], &short[ends..])).expect("the broken one is written");
    names.push("broken".to_owned());

    let path = |name: &str, kind: &str| folder.join(format!("{name}.{kind}")).display().to_string();
    let jobs: Vec<(String, String)> = names
        .iter()
        .flat_map(|name| ["mscx", "png"].map(|kind| (path(name, "musicxml"), path(name, kind))))
        .collect();
    convert(&folder, &jobs);

    let said = std::fs::read_to_string(folder.join("said.txt"))
        .expect("what it said")
        .to_lowercase();
    assert!(!said.contains("corrupt") && !said.contains("incomplete"), "{said}");
    let mut wrong = Vec::new();
    for name in &names {
        let made = std::fs::read_to_string(path(name, "mscx")).unwrap_or_else(|why| panic!("{name} opens: {why}"));
        let found = wrong_in(&made);
        if name == "broken" {
            assert!(!found.is_empty(), "a bar with a beat missing is seen");
            continue;
        }
        assert!(folder.join(format!("{name}-1.png")).exists(), "{name} has a page");
        wrong.extend(found.into_iter().map(|found| format!("{name}: {found}")));
    }
    assert!(wrong.is_empty(), "{}\nthe files: {}", wrong.join("\n"), folder.display());
    println!("the pictures: {}", folder.display());
}
