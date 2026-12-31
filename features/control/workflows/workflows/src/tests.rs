use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use architect_surface::{Class, Effect, Fault, Op, Surface};
use serde_json::{Value, json};

use crate::{Check, Must, Run, WorkflowError, kept, lens::Workflows, shipped, words};

/// A song that answers what it's told to, and notes what it was asked.
struct Song {
    ops: Vec<Op>,
    file: PathBuf,
    loudness: Mutex<f64>,
    asked: Mutex<Vec<String>>,
}

impl Surface for Song {
    fn ops(&self) -> &[Op] {
        &self.ops
    }

    fn call(&self, op: &str, args: Value) -> Result<Value, Fault> {
        self.asked.lock().unwrap().push(format!("{op} {args}"));
        Ok(match op {
            "project_file_read.get_song_file" => json!({ "song_file": { "title": "Made up", "file": self.file } }),
            "listen.measure_mix" => {
                let lufs = *self.loudness.lock().unwrap();
                json!({ "rows": [{ "figures": { "loudness": { "integrated_lufs": lufs, "true_peak_dbtp": -3.0 } } }] })
            }
            // Every microphone where it should be.
            "listen.align_mics" => json!({ "mics": [{ "track": 3, "chosen": null }] }),
            "edit_read.events" => json!({ "events": [{ "id": 1 }] }),
            "project_file_read.list_versions" => json!({ "versions": { "versions": [], "unsaved": false } }),
            _ => Value::Null,
        })
    }
}

fn song(dir: &Path) -> (Arc<Song>, Workflows) {
    let song = Arc::new(Song {
        ops: vec![Op::new("listen.measure_mix", Effect::Reads, "Measure.", json!({}))],
        file: dir.join("Made up.session"),
        loudness: Mutex::new(-12.0),
        asked: Mutex::default(),
    });
    (song.clone(), Workflows::new(song, || 1_000))
}

fn kit() -> Value {
    json!({
        "name": "mix-a-kit",
        "args": { "kit": 1, "pieces": [{ "sum": 1, "mics": [2, 3], "hits": [0.5] }, { "sum": 1, "mics": [4, 5], "hits": [1.0] }], "span": { "from": 0.0, "to": 8.0 } },
    })
}

#[test]
fn every_shipped_folder_reads_and_says_how_each_of_its_steps_is_done() {
    for workflow in shipped() {
        let name = &workflow.name;
        assert!(!words::opening(&workflow.guide).is_empty(), "{name}'s guide opens with nothing");
        let headings: Vec<&str> = workflow.guide.lines().filter_map(|line| line.strip_prefix("## ")).collect();
        let steps: Vec<&str> = workflow.steps.iter().map(|step| step.name.as_str()).collect();
        assert_eq!(headings, steps, "{name}: a section of the guide for each step, in order");
        for step in &workflow.steps {
            assert!(!step.checks.is_empty(), "{name}: {} has no check", step.name);
            for check in &step.checks {
                let named = format!("{} {}", check.with, serde_json::to_string(&check.must).unwrap());
                for arg in named.split("{\"arg\":\"").skip(1).map(|rest| rest.split('"').next().unwrap()) {
                    let known = workflow.args.iter().any(|known| known.name == arg);
                    assert!(known || check.each.is_some(), "{name}: {} is told no {arg}", step.name);
                }
            }
        }
    }
}

#[test]
fn a_step_cannot_be_marked_done_while_its_check_fails() {
    let dir = tempfile::tempdir().unwrap();
    let (song, workflows) = song(dir.path());
    let begun = workflows.call("workflow.begin", kit()).unwrap();
    assert_eq!((&begun["run"], &begun["next"]["step"]), (&json!(1), &json!("find")));
    assert!(begun["next"]["guide"].as_str().unwrap().contains("read.get_tracks"));
    let done = |step: &str| workflows.call("workflow.step_done", json!({ "run": 1, "step": step }));

    let skipped = done("align").unwrap_err();
    assert_eq!(skipped.class, Class::Conflict);
    assert!(skipped.message.contains("find is"), "{skipped}");
    done("find").unwrap();
    done("align").unwrap();
    done("even").unwrap();

    let loud = done("stage").unwrap_err();
    assert_eq!(loud.class, Class::Conflict);
    assert_eq!(
        loud.message,
        "stage isn't done: the kit is at its level. listen.measure_mix has -12.0 at `rows/*/figures/loudness/integrated_lufs`, and must be within 0.5 of -23.0"
    );
    assert_eq!(
        workflows.call("workflow.status", json!({})).unwrap()["next"]["step"],
        "stage",
        "still the one to do"
    );
    *song.loudness.lock().unwrap() = -23.2;
    let on = done("stage").unwrap();
    assert_eq!(on["next"]["step"], "gate");
    assert_eq!(on["done"][3]["read"], json!(["the kit is at its level: -23.2"]));

    // One read for each drum, with that drum's own.
    let asked = song.asked.lock().unwrap();
    let aligned: Vec<&String> = asked.iter().filter(|asked| asked.starts_with("listen.align_mics")).collect();
    assert_eq!(aligned.len(), 2, "{aligned:?}");
    assert!(aligned[1].contains("[4,5]"), "{aligned:?}");
    // A way back before it and after each step.
    let marks: Vec<&String> = asked
        .iter()
        .filter(|asked| asked.starts_with("project_history.mark_history"))
        .collect();
    assert_eq!(marks.len(), 5, "{marks:?}");
    assert!(marks[0].contains("mix-a-kit 1: before"), "{marks:?}");
}

#[test]
fn a_run_is_gone_on_with_by_another_agent_another_day() {
    let dir = tempfile::tempdir().unwrap();
    {
        let (_, workflows) = song(dir.path());
        workflows.call("workflow.begin", kit()).unwrap();
        workflows
            .call(
                "workflow.step_done",
                json!({ "run": 1, "step": "find", "leave_out": "known already" }),
            )
            .unwrap();
    }
    let (_, workflows) = song(dir.path());
    let status = workflows.call("workflow.status", json!({})).unwrap();
    assert_eq!((&status["run"], &status["next"]["step"]), (&json!(1), &json!("align")));
    assert_eq!(status["done"][0]["left_out"], "known already");
    let second = workflows.call("workflow.begin", kit()).unwrap();
    assert_eq!(second["run"], 2, "another beside it");
    let runs = workflows.call("workflow.list", json!({})).unwrap()["runs"].clone();
    assert_eq!((&runs[0]["next"], &runs[1]["next"]), (&json!("find"), &json!("align")));
}

#[test]
fn a_run_given_up_goes_back_only_when_asked_and_is_over() {
    let dir = tempfile::tempdir().unwrap();
    let (song, workflows) = song(dir.path());
    workflows.call("workflow.begin", kit()).unwrap();
    let over = workflows.call("workflow.abandon", json!({ "run": 1, "restore": true })).unwrap();
    assert_eq!((&over["abandoned"], &over["next"]), (&json!(true), &Value::Null));
    let last = song.asked.lock().unwrap().last().unwrap().clone();
    assert_eq!(
        last,
        r#"project_history.restore_history {"to":{"mark":{"name":"mix-a-kit 1: before"}}}"#
    );
    let again = workflows
        .call("workflow.step_done", json!({ "run": 1, "step": "find" }))
        .unwrap_err();
    assert_eq!(again.message, "run 1 is over");
}

#[test]
fn what_cant_be_begun_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let (_, workflows) = song(dir.path());
    let begin = |name: &str, args: Value| workflows.call("workflow.begin", json!({ "name": name, "args": args })).unwrap_err();
    assert_eq!(begin("knit-a-hat", json!({})).class, Class::NotFound);
    let waits = begin("chart-from-recording", json!({ "title": "Made up", "bars": 8 }));
    assert_eq!(waits.class, Class::Unavailable);
    assert!(waits.message.contains("chords"), "{waits}");
    assert!(
        begin("mix-a-kit", json!({ "kit": 1 }))
            .message
            .starts_with("it has to be told pieces")
    );
    assert_eq!(begin("mix-a-kit", json!({ "drums": 1 })).message, "it isn't told drums");
    let nowhere = Workflows::new(self::song(&dir.path().join("gone")).0, || 0);
    assert_eq!(
        nowhere.call("workflow.begin", kit()).unwrap_err().see,
        ["project_file.save_session"]
    );
}

#[test]
fn a_check_looks_at_each_of_a_list_and_a_missing_answer_never_holds() {
    let check = |at: &str, must: Must| Check {
        says: "it holds".into(),
        read: "read".into(),
        with: Value::Null,
        each: None,
        at: at.into(),
        must,
    };
    let answer = json!({ "rows": [{ "db": 1.0 }, { "db": 3.0 }], "none": [] });
    let holds = |at: &str, must: Must| check(at, must).holds("step", &answer, &Default::default()).is_ok();
    assert!(holds("rows/*/db", Must::AtLeast(json!(1))));
    assert!(!holds("rows/*/db", Must::AtMost(json!(2))), "the second is over");
    assert!(holds("rows/1/db", Must::Be(json!(3))));
    assert!(!holds("rows/*/loud", Must::AtMost(json!(2))) && !holds("none/*/db", Must::Be(json!(1))));
    assert!(holds("none", Must::BeEmpty(true)) && holds("gone", Must::BeEmpty(true)));
    assert!(holds("rows", Must::BeEmpty(false)) && !holds("none", Must::BeEmpty(false)) && !holds("gone", Must::BeEmpty(false)));
}

#[test]
fn what_is_no_run_is_passed_over() {
    let dir = tempfile::tempdir().unwrap();
    let run = Run {
        run: 3,
        workflow: "mix-a-kit".into(),
        args: Default::default(),
        begun: 0,
        done: Vec::new(),
        abandoned: None,
    };
    kept::write(dir.path(), &run).unwrap();
    std::fs::write(dir.path().join("workflows/4.json"), "{").unwrap();
    std::fs::write(dir.path().join("workflows/notes.txt"), "").unwrap();
    std::fs::copy(dir.path().join("workflows/3.json"), dir.path().join("workflows/5.json")).unwrap();
    assert_eq!(kept::runs(dir.path()), [run.clone()]);
    assert_eq!(
        run.due(&shipped()[0], "leave").unwrap_err(),
        WorkflowError::OutOfOrder {
            step: "leave".into(),
            next: "find".into()
        }
    );
}

/// The prompt, the skill and the page say the same, each from the folder;
/// the pages are in the tree (`UPDATE_WORKFLOWS=1` writes them).
#[test]
fn the_exported_skill_and_the_prompt_are_generated_from_the_same_folder() {
    let pages = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../docs/workflows");
    for workflow in shipped() {
        let (prompt, skill, page) = (words::prompt(workflow), words::skill(workflow), words::page(workflow));
        for step in &workflow.steps {
            assert!(
                [&prompt, &skill, &page].iter().all(|text| text.contains(&step.goal)),
                "{}",
                step.name
            );
            assert!(skill.contains(words::section(&workflow.guide, &step.name)));
        }
        assert!(skill.starts_with(&format!("---\nname: {}\ndescription: \"", workflow.name)));
        let file = pages.join(format!("{}.md", workflow.name));
        if std::env::var_os("UPDATE_WORKFLOWS").is_some() {
            std::fs::create_dir_all(&pages).unwrap();
            std::fs::write(&file, &page).unwrap();
        }
        let there = std::fs::read_to_string(&file).unwrap_or_default();
        assert!(
            there == page,
            "{} is stale: UPDATE_WORKFLOWS=1 cargo test -p workflows",
            file.display()
        );
    }
}
