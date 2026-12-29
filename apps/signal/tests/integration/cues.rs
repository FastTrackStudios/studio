//! Signal standalone with a cue sheet in its home (`cues.json`): it opens
//! on the set's first song and its first section's patch, and a song
//! chosen is that song's first section. (The pedal's stepping is
//! `signal-cues`' tests: no MIDI here, the sheet names no pedal.)

use super::common;

use std::time::Duration;

use common::{Gate, Run, desktop, desktop_with, library};
use signal_pages::Mode;

const DESKTOP: (u32, u32) = (1280, 820);

/// Whether the mode bar says song `title` is on, at `cue`.
fn shows(run: &Run, title: &str, cue: &str) -> bool {
    run.values("data-signal-following")
        .iter()
        .any(|(on, text)| on == title && text.contains(cue))
        || run
            .values("data-signal-on")
            .iter()
            .any(|(on, _)| on.starts_with(title) && on.contains(cue))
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
    run.opened();

    run.step = "opened";
    run.until("song one's first cue", Duration::from_secs(20), |run| {
        shows(run, &one.1, "Intro · Clean Verb (1/2)")
    });
    assert!(rigs.borrow().is_empty(), "no rig without Load or --load");

    run.step = "a section on";
    run.tap("[data-signal-strip-section=on]");
    run.until("song one's second cue", Duration::from_secs(10), |run| {
        shows(run, &one.1, "Chorus · Drive (2/2)")
    });
    run.step = "past the song's last: the next song";
    run.tap("[data-signal-strip-section=on]");
    run.until("song two's first cue", Duration::from_secs(10), |run| {
        shows(run, &two.1, "Verse · crunch (1/1)")
    });
    run.step = "back undoes on";
    run.tap("[data-signal-strip-section=back]");
    run.until("song one's last cue", Duration::from_secs(10), |run| {
        shows(run, &one.1, "Chorus · Drive (2/2)")
    });

    run.step = "song two chosen";
    chooser.0.choose(two.0);
    run.until("song two's cue", Duration::from_secs(10), |run| {
        shows(run, &two.1, "Verse · crunch (1/1)")
    });
}

/// The sidebar's marks, in order: each element's `name` value.
fn marks(run: &Run, name: &str) -> Vec<String> {
    run.values(name).into_iter().map(|(mark, _)| mark).collect()
}

/// The rig screen's Setlist tab is old Signal's setlist sidebar: the song
/// up open on its sections, the one on lit and the next marked; a section
/// tapped plays it, a song tapped plays its first.
#[test]
fn the_setlist_sidebar_lists_the_sections_marks_the_one_on_and_a_tap_plays_one() {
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
    let (host, _rigs) = desktop(root.path(), &library, Mode::Standalone, None);
    // Tall: song two's row in view under the open song's sections and stacks.
    let mut run = Run::open(host, (1280, 1180));
    run.opened();

    run.step = "the sidebar's Setlist tab";
    run.until("the rig's screen", Duration::from_secs(10), |run| {
        run.has("[data-signal-live=screen]")
    });
    run.tap("[data-side-tab=Setlist]");
    run.until("song one's sections", Duration::from_secs(10), |run| {
        run.has("[data-signal-section=Chorus]")
    });
    let songs = marks(&run, "data-signal-setlist-mark");
    assert_eq!(&songs[..2], ["now", "next"], "song one up, song two next: {songs:?}");
    assert_eq!(marks(&run, "data-signal-section-mark"), ["now", "next"], "Intro on, Chorus next");
    assert!(run.has_value("data-signal-patch", "Clean Verb"), "each section's patch beside it");
    assert!(run.has("[data-signal-section=Intro]"), "the sections listed");

    run.step = "a section tapped";
    run.tap("[data-signal-section=Chorus] button");
    run.until("Chorus on", Duration::from_secs(10), |run| {
        shows(run, &one.1, "Chorus · Drive (2/2)")
    });
    run.until("Chorus marked", Duration::from_secs(10), |run| {
        marks(run, "data-signal-section-mark") == ["done", "now"]
    });

    run.step = "the next song tapped";
    run.tap("[data-signal-setlist-mark=next] button");
    run.until("song two's cue", Duration::from_secs(10), |run| {
        shows(run, &two.1, "Verse · crunch (1/1)")
    });
    run.until("song two open", Duration::from_secs(10), |run| {
        run.has("[data-signal-section=Verse]")
    });
    let songs = marks(&run, "data-signal-setlist-mark");
    assert_eq!(&songs[..2], ["done", "now"], "song one played, song two up: {songs:?}");
    assert_eq!(marks(&run, "data-signal-section-mark"), ["now"], "Verse on");
    assert!(!run.has("[data-signal-section=Chorus]"), "song one folded");
}

/// `edit_cues`, the one way the cue sheet is edited: the sheet saved in
/// Signal's home with the one it replaces kept, and the section on played
/// again when its patch changed.
#[test]
fn an_edit_of_the_cues_is_saved_with_a_backup_and_replays_the_section_on() {
    let root = tempfile::tempdir().expect("a folder");
    let library = library(root.path());
    let one = library.entries[0].clone();
    let home = root.path().join("signal-home");
    std::fs::create_dir_all(&home).expect("Signal's home");
    let sheet = serde_json::json!({
        "pedal": "",
        "songs": { one.1.clone(): [{"section": "Intro", "patch": "Clean Verb"}, {"section": "Chorus", "patch": "Drive"}] }
    });
    std::fs::write(home.join(signal_assembly::CUE_SHEET), sheet.to_string()).expect("the sheet written");
    let (host, _rigs) = desktop(root.path(), &library, Mode::Standalone, None);
    let editor = host.clone();
    let mut run = Run::open(host, DESKTOP);
    run.opened();
    run.until("song one's first cue", Duration::from_secs(20), |run| {
        shows(run, &one.1, "Intro · Clean Verb (1/2)")
    });

    run.step = "the section on given another patch";
    editor
        .0
        .edit_cues(
            one.0,
            signal_cues::CueEdit::SetPatch {
                section: 0,
                patch: "crunch".into(),
            },
        )
        .expect("the edit");
    run.until("the new patch on", Duration::from_secs(10), |run| {
        shows(run, &one.1, "Intro · crunch (1/2)")
    });
    let saved = std::fs::read_to_string(home.join(signal_assembly::CUE_SHEET)).expect("the sheet");
    assert!(saved.contains("crunch"), "saved: {saved}");
    let backups: Vec<String> = std::fs::read_dir(&home)
        .expect("the home")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("cues.json.bak-"))
        .collect();
    assert_eq!(backups.len(), 1, "the sheet it replaced kept: {backups:?}");
    let backup = std::fs::read_to_string(home.join(&backups[0])).expect("the backup");
    assert!(backup.contains("Clean Verb"), "the backup is the old sheet");

    run.step = "a refused edit";
    let why = editor
        .0
        .edit_cues(one.0, signal_cues::CueEdit::Delete { section: 9 })
        .expect_err("refused");
    assert!(why.contains("no section 10"), "{why}");
}

/// Old Signal's sidebar, the rest of it: the stacks under the section on
/// (a tap plays one), a section's ⋯ (Play from here, Patch… opening the
/// patch sheet), and the set's name opening the library's sets.
#[test]
fn the_sidebar_has_the_stacks_the_section_menus_and_the_sets() {
    let root = tempfile::tempdir().expect("a folder");
    let library = library(root.path());
    let one = library.entries[0].clone();
    let home = root.path().join("signal-home");
    std::fs::create_dir_all(&home).expect("Signal's home");
    let sheet = serde_json::json!({
        "pedal": "",
        "songs": { one.1.clone(): [{"section": "Intro", "patch": "Clean Verb"}, {"section": "Chorus", "patch": "Drive"}] }
    });
    std::fs::write(home.join(signal_assembly::CUE_SHEET), sheet.to_string()).expect("the sheet written");
    let (host, _rigs) = desktop(root.path(), &library, Mode::Standalone, None);
    let mut run = Run::open(host, DESKTOP);
    run.opened();
    run.until("the rig's screen", Duration::from_secs(10), |run| {
        run.has("[data-signal-live=screen]")
    });
    run.tap("[data-side-tab=Setlist]");

    run.step = "the stacks under the section on";
    run.until("the stacks", Duration::from_secs(10), |run| {
        run.has("[data-signal-stacks] [data-signal-stack]")
    });
    let stacks = run.values("data-signal-stack");
    assert!(stacks.len() >= 2, "the profile's stacks: {stacks:?}");
    let off = run
        .values("data-signal-stack-on")
        .into_iter()
        .position(|(on, _)| on == "off")
        .expect("a stack not playing");
    let name = stacks[off].0.clone();
    run.tap(&format!("[data-signal-stack={name}]"));
    run.until("that stack playing", Duration::from_secs(10), |run| {
        run.values("data-signal-stack-on").get(off).is_some_and(|(on, _)| on == "on")
    });

    run.step = "a section's ⋯: Play from here";
    run.tap("[data-signal-section-menu=next]");
    run.until("its menu", Duration::from_secs(10), |run| run.has("[data-menu-item=go]"));
    run.tap("[data-menu-item=go]");
    run.until("Chorus on", Duration::from_secs(10), |run| {
        shows(run, &one.1, "Chorus · Drive (2/2)")
    });

    run.step = "a section's ⋯: Patch… opens the patch sheet";
    run.tap("[data-signal-section-menu=now]");
    run.until("its menu", Duration::from_secs(10), |run| run.has("[data-menu-item=patch]"));
    run.tap("[data-menu-item=patch]");
    run.until("the patch sheet", Duration::from_secs(10), |run| {
        run.has("[data-signal-sheet] [data-signal-patch-cell]")
    });
    assert!(
        run.values("data-signal-patch-cell").len() > stacks.len(),
        "keep, then every stack's patches"
    );
    // Its first cell: Keep what plays (the section's patch emptied).
    run.tap("[data-signal-patch-cell]");
    run.until("the sheet closed", Duration::from_secs(10), |run| !run.has("[data-signal-sheet]"));
    let saved = std::fs::read_to_string(home.join(signal_assembly::CUE_SHEET)).expect("the sheet");
    assert!(!saved.contains("\"Drive\""), "Chorus keeps what plays now: {saved}");
    assert!(run.has("[data-signal-section=Chorus]"), "still listed");

    run.step = "the set's name opens the sets";
    run.tap("[data-signal-setlist-sets]");
    run.until("the sets", Duration::from_secs(10), |run| run.has("[data-signal-setlist=pages]"));
    run.until("the library's set listed", Duration::from_secs(10), |run| {
        run.has_value("data-home-setlist", library_bundle::MADE_UP_SET)
    });
}

/// The song strip under the top bar: the song on, ⏮ ⏭ step the set, and
/// a tap on its bar (Session's progress bar) plays the section there.
#[test]
fn the_song_strip_steps_the_set_and_its_bar_plays_a_section() {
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
    let (host, _rigs) = desktop(root.path(), &library, Mode::Standalone, None);
    let mut run = Run::open(host, DESKTOP);
    run.opened();
    run.until("the strip", Duration::from_secs(10), |run| run.has("[data-signal-strip=song]"));
    assert!(
        run.text("[data-signal-strip-title]").contains(&format!("1. {}", one.1)),
        "song one: {}",
        run.text("[data-signal-strip-title]")
    );
    assert!(run.has("[data-signal-strip] [data-progress-song]"), "Session's progress bar in it");

    run.step = "⏭";
    run.tap("[data-signal-strip-step=on]");
    run.until("song two", Duration::from_secs(10), |run| {
        shows(run, &two.1, "Verse · crunch (1/1)")
    });
    run.until("its title", Duration::from_secs(10), |run| {
        run.text("[data-signal-strip-title]").contains(&format!("2. {}", two.1))
    });
    run.step = "⏮";
    run.tap("[data-signal-strip-step=back]");
    run.until("song one", Duration::from_secs(10), |run| {
        shows(run, &one.1, "Intro · Clean Verb (1/2)")
    });

    run.step = "a tap on a later section of the bar";
    let bar = run.window.find("[data-progress-song]").expect("the bar");
    // Past the song's first two sections (its session's, or the sheet's).
    let end = (bar.0 + bar.2 * 0.7, bar.1 + bar.3 / 2.0);
    let now = run.now();
    run.window.move_to(end, false, now);
    run.window.down(end, now);
    run.window.up(end, now + 16.0);
    run.frame();
    run.until("the section there on", Duration::from_secs(10), |run| {
        shows(run, &one.1, "Chorus · Drive (2/2)")
    });
}

/// The top bar's status icons at its right: Engine Status (what it
/// follows), the engine warning, MIDI and audio, each a press that says
/// what's wrong.
#[test]
fn the_status_icons_say_what_runs_and_what_is_wrong() {
    let root = tempfile::tempdir().expect("a folder");
    let library = library(root.path());
    let (host, _rigs) = desktop(root.path(), &library, Mode::Standalone, None);
    let mut run = Run::open(host, DESKTOP);
    run.opened();
    run.until("the icons", Duration::from_secs(10), |run| run.has("[data-signal-icon=audio]"));
    for icon in ["engine", "midi", "audio"] {
        assert!(run.has(&format!("[data-signal-icon={icon}]")), "the {icon} icon");
    }
    // The warning only while something is wrong (the Audio light says a
    // clean engine).
    assert!(!run.has("[data-signal-icon=warning]"), "nothing wrong: no warning");
    assert!(
        run.has("[data-signal-icon=audio][data-signal-icon-state=down]"),
        "no rig runs: audio down"
    );
    assert!(
        run.has("[data-signal-icon=engine][data-signal-icon-state=own]"),
        "standalone: Signal's own"
    );
    // Program is put away unless the player shows it (the View menu).
    assert!(!run.has("[data-signal-program]"), "Program put away");

    run.step = "the audio light pressed";
    run.tap("[data-signal-icon=audio]");
    run.until("its panel", Duration::from_secs(10), |run| {
        run.has("[data-signal-status-panel=Audio]")
    });
    let notes = run.values("data-signal-status-note");
    assert!(
        notes
            .iter()
            .any(|(label, text)| label == "AUDIO" && text.contains("No rig is running")),
        "says no rig runs: {notes:?}"
    );
}

/// The MIDI light's panel: every input of the computer, one switched on by
/// a press, the panel open for the next.
#[test]
fn the_midi_light_lists_every_input_and_a_press_switches_one() {
    let root = tempfile::tempdir().expect("a folder");
    let library = library(root.path());
    let (host, _rigs) = desktop_with(root.path(), &library, Mode::Standalone, None, true, Gate::default());
    let mut run = Run::open(host, DESKTOP);
    run.opened();
    run.until("the rig", Duration::from_secs(20), |run| {
        run.has("[data-signal-icon=audio][data-signal-icon-state=ok]")
    });
    // The page may still be made again on the rig, and close what was open.
    let press = |run: &mut Run| {
        if !run.has("[data-signal-status-panel=MIDI]") {
            run.tap("[data-signal-icon=midi]");
        }
    };
    run.until_with("its inputs", Duration::from_secs(20), press, |run| {
        run.has("[data-signal-play-from=Faders]")
    });
    assert!(run.has("[data-signal-play-from=Keys][data-signal-choice-on=true]"));
    assert!(run.has("[data-signal-play-from=Faders][data-signal-choice-on=false]"));
    run.tap("[data-signal-play-from=Faders]");
    run.until("the faders on", Duration::from_secs(10), |run| {
        run.has("[data-signal-play-from=Faders][data-signal-choice-on=true]")
    });
}

/// Old Signal's foot bar: Perform · Build · Edit | Chart · Routing ·
/// Browser · Arrangement · Macros | the chart's controls | Switches · FX ·
/// Setup. The middle opens on the song's chart; each of its four views
/// takes it in turn.
#[test]
fn the_foot_bar_has_old_signals_views_routing_first_and_the_chart_a_press_away() {
    let root = tempfile::tempdir().expect("a folder");
    let library = library(root.path());
    let (host, _rigs) = desktop(root.path(), &library, Mode::Standalone, None);
    // A desktop's width: the chart's controls whole beside the views.
    let mut run = Run::open(host, (1440, 900));
    run.opened();
    run.until("the foot bar", Duration::from_secs(10), |run| run.has("[data-foot=perform]"));
    // Edit comes back when it has a view of its own.
    for foot in [
        "perform",
        "build",
        "chart",
        "routing",
        "browser",
        "arrangement",
        "macros",
        "switches",
        "fx",
    ] {
        assert!(run.has(&format!("[data-foot={foot}]")), "the {foot} button");
    }
    // Routing first; the chart a press away.
    run.until("the routing in the middle", Duration::from_secs(10), |run| {
        run.has("[data-signal-middle=routing]")
    });
    run.tap("[data-foot=chart]");
    run.until("the chart in the middle", Duration::from_secs(10), |run| {
        run.has("[data-signal-middle=chart]")
    });
    assert!(run.has("[data-signal-chart-foot]"), "the chart's controls in the foot bar");
    run.tap("[data-signal-chart-zoom=in]");
    run.until("zoomed", Duration::from_secs(10), |run| run.has("[data-signal-chart-zoomed=110]"));
    run.tap("[data-signal-chart-fit]");
    run.until("fitted", Duration::from_secs(10), |run| run.has("[data-signal-chart-zoomed=100]"));
    run.tap("[data-foot=routing]");
    run.until("the routing", Duration::from_secs(10), |run| {
        run.has("[data-signal-middle=routing]")
    });
    assert!(!run.has("[data-signal-chart-foot]"), "the chart's controls go with it");
    run.tap("[data-foot=arrangement]");
    run.until("the arrangement's place", Duration::from_secs(10), |run| {
        run.has("[data-signal-middle=arrangement]")
    });
    run.tap("[data-foot=chart]");
    run.until("the chart again", Duration::from_secs(10), |run| {
        run.has("[data-signal-middle=chart]")
    });
}

/// A Song switch (old Signal's 8: held, the next song) names the song on,
/// is lit while a set is open, and a press is the set's next song.
#[test]
fn a_song_switch_goes_to_the_next_song() {
    let root = tempfile::tempdir().expect("a folder");
    let library = library(root.path());
    let (one, two) = (library.entries[0].clone(), library.entries[1].clone());
    let home = root.path().join("signal-home");
    let mut profile = signal_performance::worship_guitar("captures");
    profile.name = "Worship Guitar".to_owned();
    profile.switches.hold[2] = signal_performance::Switch::Song;
    // Where Signal's home keeps it (signal-performance-store's `profiles/<name>.json`).
    let path = home.join("profiles").join(format!("{}.json", profile.name));
    std::fs::create_dir_all(path.parent().expect("its folder")).expect("Signal's home");
    std::fs::write(&path, serde_json::to_vec(&profile).expect("a profile")).expect("the profile written");
    let (host, _rigs) = desktop(root.path(), &library, Mode::Standalone, None);
    let mut run = Run::open(host, DESKTOP);
    run.opened();
    run.until("the Song switch", Duration::from_secs(10), |run| {
        run.has("[data-switch-title=Song]")
    });
    assert!(
        run.values("data-switch-title")
            .iter()
            .any(|(title, text)| title == "Song" && text.contains(&one.1)),
        "it names the song on: {:?}",
        run.values("data-switch-title")
    );
    assert!(run.has("[data-switch-title=Song][data-switch-lit=true]"), "lit: a set is open");
    assert!(shows(&run, &one.1, ""), "song one on");
    // The set's place known (the progress bar names the song): the switch's
    // next is counted from it.
    run.until("the set at song one", Duration::from_secs(10), |run| {
        run.text("[data-signal-strip-title]").contains(&format!("1. {}", one.1))
    });
    run.tap("[data-switch-title=Song]");
    // The set moved on: the progress bar (the set's place) names song two.
    run.until("song two on", Duration::from_secs(10), |run| {
        run.text("[data-signal-strip-title]").contains(&format!("2. {}", two.1))
    });
}
