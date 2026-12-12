//! Signal standalone with a cue sheet in its home (`cues.json`): it opens
//! on the set's first song and its first section's patch, and a song
//! chosen is that song's first section. (The pedal's stepping is
//! `signal-cues`' tests: no MIDI here, the sheet names no pedal.)

mod common;

use std::time::Duration;

use common::{Run, desktop, library};
use signal_pages::Mode;

const DESKTOP: (u32, u32) = (1280, 820);

/// Whether the mode bar says song `title` is on, at `cue`.
fn shows(run: &Run, title: &str, cue: &str) -> bool {
    run.values("data-signal-following").iter().any(|(on, text)| on == title && text.contains(cue))
}

#[test]
fn it_opens_on_the_first_songs_first_cue_and_a_chosen_song_is_its_first() {
    let root = tempfile::tempdir().expect("a folder");
    let library = library(root.path());
    let (one, two) = (library.entries[0].clone(), library.entries[1].clone());
    let home = root.path().join("signal-home");
    std::fs::create_dir_all(&home).expect("Signal's home");
    let sheet = serde_json::json!({
        "pedal": "",
        "songs": {
            one.1.clone(): [{"section": "Intro", "patch": "Clean Verb"}, {"section": "Chorus", "patch": "Drive"}],
            two.1.clone(): [{"section": "Verse", "patch": "crunch"}],
        }
    });
    std::fs::write(home.join(signal_assembly::CUE_SHEET), sheet.to_string()).expect("the sheet written");
    let (host, rigs) = desktop(root.path(), &library, Mode::Standalone, None);
    let chooser = host.clone();
    let mut run = Run::open(host, DESKTOP);

    run.step = "opened";
    run.until("song one's first cue", Duration::from_secs(20), |run| {
        shows(run, &one.1, "Intro · Clean Verb (1/2)")
    });
    assert!(rigs.borrow().is_empty(), "no rig without Load or --load");

    run.step = "a section on";
    run.tap("[data-signal-step=on]");
    run.until("song one's second cue", Duration::from_secs(10), |run| shows(run, &one.1, "Chorus · Drive (2/2)"));
    run.step = "past the song's last: the next song";
    run.tap("[data-signal-step=on]");
    run.until("song two's first cue", Duration::from_secs(10), |run| shows(run, &two.1, "Verse · crunch (1/1)"));
    run.step = "back undoes on";
    run.tap("[data-signal-step=back]");
    run.until("song one's last cue", Duration::from_secs(10), |run| shows(run, &one.1, "Chorus · Drive (2/2)"));

    run.step = "song two chosen";
    chooser.0.choose(two.0);
    run.until("song two's cue", Duration::from_secs(10), |run| {
        shows(run, &two.1, "Verse · crunch (1/1)")
    });
}
