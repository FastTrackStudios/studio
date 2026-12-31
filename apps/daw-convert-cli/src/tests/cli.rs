//! The command line, end to end, on a Logic Pro bundle (a session from
//! LogicProFormatWriter, see the `logic` crate's `NOTICE`: its `ProjectData`
//! and the two plists the reader needs).

use crate::{CliError, Command, parse, run};

fn args(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

fn bundle() -> String {
    format!("{}/tests/fixtures/midi_notes.logicx", env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn convert_takes_an_input_and_an_output() {
    assert_eq!(
        parse(args("convert in.logicx out.rpp")).unwrap(),
        Command::Convert {
            input: "in.logicx".into(),
            output: "out.rpp".into(),
            audio_base: None
        }
    );
    assert_eq!(
        parse(args("convert in.logicx out.rpp --audio-base /Volumes/Session")).unwrap(),
        Command::Convert {
            input: "in.logicx".into(),
            output: "out.rpp".into(),
            audio_base: Some("/Volumes/Session".into())
        }
    );
}

#[test]
fn what_it_does_not_know_is_a_usage_error_that_says_how_to_use_it() {
    for line in [
        "frobnicate",
        "convert only-one.logicx",
        "convert a b c",
        "convert a.logicx b.rpp --nope",
        "convert a b --audio-base",
    ] {
        let err = parse(args(line)).unwrap_err();
        assert!(matches!(err, CliError::Usage(_)), "{line}");
        assert!(err.to_string().contains("usage: daw-convert convert"), "{line}: {err}");
    }
    assert_eq!(parse(args("")).unwrap(), Command::Help);
    assert_eq!(parse(args("--help")).unwrap(), Command::Help);
}

#[test]
fn a_logic_bundle_converts_to_an_rpp_file() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("song.rpp");
    let command = parse(vec!["convert".into(), bundle(), out.to_string_lossy().into_owned()]).unwrap();
    let said = run(&command).expect("converts");
    assert!(said.ends_with("song.rpp"), "{said}");
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(text.starts_with("<REAPER_PROJECT"));
    assert!(text.contains("<SOURCE MIDI"), "the MIDI region's notes are in the project");
}

#[test]
fn a_bundle_path_with_a_trailing_slash_converts_too() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("song.rpp");
    let command = parse(vec!["convert".into(), format!("{}/", bundle()), out.to_string_lossy().into_owned()]).unwrap();
    run(&command).expect("converts");
    assert!(out.exists());
}

#[test]
fn an_audio_base_goes_to_the_converters_that_take_one_and_is_refused_by_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("song.rpp");
    let with_base = |input: &str| Command::Convert {
        input: input.into(),
        output: out.clone(),
        audio_base: Some("/Volumes/Session".into()),
    };
    run(&with_base(&bundle())).expect("Logic Pro takes an audio base");
    let err = run(&with_base("set.als")).unwrap_err();
    assert!(matches!(err, CliError::Usage(_)), "{err}");
}

#[test]
fn the_output_must_be_an_rpp_and_a_failed_conversion_says_which_input() {
    let dir = tempfile::tempdir().unwrap();
    let to = |input: &str, output: &str| Command::Convert {
        input: input.into(),
        output: dir.path().join(output),
        audio_base: None,
    };
    assert!(run(&to(&bundle(), "song.als")).unwrap_err().to_string().contains("must be a .rpp"));
    let err = run(&to("missing.logicx", "song.rpp")).unwrap_err();
    assert!(matches!(err, CliError::Convert(_)));
    assert!(err.to_string().contains("missing.logicx"), "{err}");
    assert!(!dir.path().join("song.rpp").exists(), "nothing is written for a failed conversion");
}

fn song(name: &str) -> String {
    format!(
        "<REAPER_PROJECT 0.1 \"7.0\" 0\n  TEMPO 120 4 4 0\n  MARKER 1 0 \"Top\" 0\n  <TRACK\n    NAME {name}\n    <ITEM\n      POSITION 0\n      LENGTH 4\n      NAME it\n      <SOURCE WAVE\n        FILE \"{name}.wav\"\n      >\n    >\n  >\n>\n"
    )
}

#[test]
fn a_reaper_project_is_summed_up() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("One.rpp");
    std::fs::write(&file, song("Bass")).unwrap();
    let said = crate::run(&crate::parse(["summary".to_owned(), file.display().to_string()]).unwrap()).unwrap();
    for line in [
        "tempo 120 4/4",
        "tracks 1",
        "  1 Bass (1 items, 0 effects)",
        "markers 1",
        "regions 0",
    ] {
        assert!(said.lines().any(|it| it == line), "{line}: {said}");
    }
}

#[test]
fn a_list_of_projects_is_made_one() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["One", "Two"] {
        std::fs::write(dir.path().join(format!("{name}.rpp")), song(name)).unwrap();
    }
    let (list, output) = (dir.path().join("Set.rpl"), dir.path().join("Set.rpp"));
    std::fs::write(&list, "One.rpp\nTwo.rpp\n").unwrap();
    let args = ["combine", &list.display().to_string(), &output.display().to_string(), "--gap", "1"].map(str::to_owned);
    let said = crate::run(&crate::parse(args).unwrap()).unwrap();
    assert!(
        said.contains("Two from 6.000 s for 4.000 s"),
        "a measure at 120 after four seconds: {said}"
    );
    let made = rpp::parse_project_text(&std::fs::read_to_string(&output).unwrap()).unwrap();
    assert_eq!(made.tracks.iter().map(|track| track.items.len()).sum::<usize>(), 2);
    assert!(crate::parse(["combine", "Set.rpl"].map(str::to_owned)).is_err());
    assert!(crate::parse(["combine", "Set.rpl", "Set.rpp", "--gap", "some"].map(str::to_owned)).is_err());
}
