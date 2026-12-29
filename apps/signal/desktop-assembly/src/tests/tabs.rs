//! Several rigs open, each in a tab: which one is heard as the player goes
//! between them, what a tab keeps, and what comes back at the next start.
//! The rigs are fakes, each made when the test lets it be.

use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use signal_pages::new_rig::NewRig;
use signal_pages::open_rigs::TabId;
use signal_pages::{Mode, RigNow, SignalHost as _};
use signal_performance::{LiveRig, Profile, Template};
use signal_performance_fake::FakeRig;

use crate::{Desktop, Made, Plan};

pub(crate) const GUITAR: &str = "Worship Guitar";
pub(crate) const BASS: &str = "Worship Bass";

/// The rigs made, in order, and whether more may be.
#[derive(Default)]
pub(crate) struct Bench {
    made: Mutex<Vec<(String, Arc<FakeRig>)>>,
    shut: Mutex<bool>,
    /// The interface unplugged: no rig can be made.
    gone: std::sync::atomic::AtomicBool,
    opened: Condvar,
}

impl Bench {
    /// Rig `name`, as last made.
    pub(crate) fn rig(&self, name: &str) -> Arc<FakeRig> {
        let made = self.made.lock().expect("the rigs");
        made.iter()
            .rev()
            .find(|(each, _)| each == name)
            .unwrap_or_else(|| panic!("{name} isn't made"))
            .1
            .clone()
    }

    fn count(&self) -> usize {
        self.made.lock().expect("the rigs").len()
    }

    fn sounds(&self, name: &str) -> bool {
        self.rig(name).sounds()
    }

    fn shut(&self, shut: bool) {
        *self.shut.lock().expect("the gate") = shut;
        self.opened.notify_all();
    }
}

fn open(home: &Path, load: bool) -> (Desktop, Arc<Bench>) {
    let bench = Arc::new(Bench::default());
    let kept = bench.clone();
    let desktop = Desktop::open(Plan {
        mode: Mode::Standalone,
        songs: home.join("songs"),
        setlists: home.join("setlists"),
        home: home.join("signal-home"),
        profile: GUITAR.to_owned(),
        setlist: None,
        make_rig: Arc::new(move |profile: &Profile| {
            let shut = kept.shut.lock().expect("the gate");
            drop(kept.opened.wait_while(shut, |shut| *shut).expect("the gate"));
            if kept.gone.load(std::sync::atomic::Ordering::Relaxed) {
                return Err(signal_performance::RigError::NoDevice {
                    why: "the interface isn't plugged in".to_owned(),
                });
            }
            let rig = Arc::new(FakeRig::new(&profile.rig_patches()));
            kept.made.lock().expect("the rigs").push((profile.name.clone(), rig.clone()));
            Ok(Made {
                rig,
                device: "Test rig".to_owned(),
                block: 128,
            })
        }),
        session_pass: None,
        song: None,
        rig_pass_file: home.join("rig-link.pass"),
        rig_pass: None,
        rig_port: 0,
        load,
        into_rig: load,
    })
    .expect("Signal opens");
    (desktop, bench)
}

pub(crate) fn until(desktop: &Desktop, what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        desktop.tick();
        if done() {
            return;
        }
        assert!(Instant::now() < end, "never: {what}");
        std::thread::yield_now();
    }
}

pub(crate) fn plays(desktop: &Desktop, name: &str) -> bool {
    matches!(desktop.rig(), RigNow::Playing { profile, .. } if profile == name)
}

/// The guitar and the bass open and made, the player on the bass.
pub(crate) fn both(home: &Path) -> (Desktop, Arc<Bench>, TabId, TabId) {
    let (desktop, bench) = open(home, true);
    until(&desktop, "the guitar", || plays(&desktop, GUITAR));
    desktop.load_rig(BASS);
    until(&desktop, "the bass", || plays(&desktop, BASS));
    let rigs = desktop.open_rigs();
    let (guitar, bass) = (rigs.named(GUITAR).expect("its tab"), rigs.named(BASS).expect("its tab"));
    (desktop, bench, guitar, bass)
}

fn slower(desktop: &Desktop) {
    let live = desktop.live();
    let mut profile = live.document.profile().expect("a profile");
    profile.tempo_bpm = 61.0;
    live.document.edit(&profile).expect("edited");
}

#[test]
fn only_the_tab_the_player_is_on_is_heard() {
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, bench, guitar, _) = both(home.path());
    assert!(bench.sounds(BASS) && !bench.sounds(GUITAR));
    desktop.show_rig(guitar);
    assert!(bench.sounds(GUITAR) && !bench.sounds(BASS), "switched at once");
    assert!(plays(&desktop, GUITAR));
    assert_eq!(bench.count(), 2, "nothing is made again");
}

#[test]
fn the_rig_before_plays_on_until_the_next_is_made() {
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, bench) = open(home.path(), true);
    until(&desktop, "the guitar", || plays(&desktop, GUITAR));
    bench.shut(true);
    desktop.load_rig(BASS);
    desktop.tick();
    assert!(matches!(desktop.rig(), RigNow::Loading { .. }));
    assert!(bench.sounds(GUITAR), "no gap while the bass loads");
    bench.shut(false);
    until(&desktop, "the bass", || plays(&desktop, BASS));
    assert!(bench.sounds(BASS) && !bench.sounds(GUITAR));
}

#[test]
fn a_pinned_rig_is_heard_beside_the_others() {
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, bench, guitar, bass) = both(home.path());
    desktop.pin_rig(guitar, true);
    assert!(bench.sounds(GUITAR) && bench.sounds(BASS));
    desktop.pin_rig(guitar, false);
    assert!(!bench.sounds(GUITAR));
    desktop.close_rig(bass);
    assert!(!bench.sounds(BASS), "closed, it isn't heard");
    assert!(plays(&desktop, GUITAR) && bench.sounds(GUITAR), "the player is on the one left");
}

#[test]
fn a_panic_reaches_a_pinned_rig_and_no_silent_one() {
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, bench, guitar, _) = both(home.path());
    desktop.panic_others();
    assert!(bench.rig(GUITAR).told().panics.is_empty(), "not heard: left alone");
    desktop.pin_rig(guitar, true);
    desktop.panic_others();
    let rig = bench.rig(GUITAR);
    assert_eq!(rig.told().panics, [vec![rig.told().playing]]);
    assert!(bench.rig(BASS).told().panics.is_empty(), "the one on is the page's own");
}

#[test]
fn a_tab_gone_back_to_is_as_it_was_left() {
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, _bench, guitar, bass) = both(home.path());
    let left = desktop.live();
    slower(&desktop);
    desktop.show_rig(guitar);
    assert_ne!(
        desktop.live().document.profile().expect("a profile").tempo_bpm,
        61.0,
        "the guitar's own"
    );
    desktop.show_rig(bass);
    assert!(std::rc::Rc::ptr_eq(&left, &desktop.live()), "its undo with it");
    let rigs = desktop.open_rigs();
    assert!(rigs.get(bass).expect("its tab").unsaved && !rigs.get(guitar).expect("its tab").unsaved);
    desktop.save_rig(bass).expect("saved");
    assert!(!desktop.open_rigs().get(bass).expect("its tab").unsaved);
}

#[test]
fn the_tabs_and_their_changes_come_back_at_the_next_start() {
    let home = tempfile::tempdir().expect("a folder");
    {
        let (desktop, _bench) = open(home.path(), true);
        desktop
            .new_rig(&NewRig {
                name: "Sunday".into(),
                template: Template::Guitar,
            })
            .expect("made");
        desktop
            .new_rig(&NewRig {
                name: "Low end".into(),
                template: Template::Bass,
            })
            .expect("made");
        assert!(
            desktop
                .new_rig(&NewRig {
                    name: "Sunday".into(),
                    template: Template::Bass
                })
                .is_err(),
            "never over another"
        );
        desktop.load_rig("Sunday");
        desktop.load_rig("Low end");
        until(&desktop, "the last", || plays(&desktop, "Low end"));
        slower(&desktop);
        let rigs = desktop.open_rigs();
        desktop.pin_rig(rigs.named("Sunday").expect("its tab"), true);
        desktop.tick();
    }
    let (desktop, bench) = open(home.path(), true);
    until(&desktop, "every rig made", || bench.count() >= 2);
    let rigs = desktop.open_rigs();
    assert!(rigs.get(rigs.named("Sunday").expect("its tab")).expect("a rig").pinned);
    assert!(
        rigs.get(rigs.named("Low end").expect("its tab")).expect("a rig").unsaved,
        "its dot is back"
    );
}

#[test]
fn closed_with_no_tab_it_opens_on_home() {
    let home = tempfile::tempdir().expect("a folder");
    {
        let (desktop, _bench, guitar, bass) = both(home.path());
        desktop.close_rig(bass);
        desktop.close_rig(guitar);
        assert!(matches!(desktop.rig(), RigNow::None { failed: None }));
        desktop.tick();
    }
    let (desktop, _bench) = open(home.path(), true);
    assert_eq!(desktop.open_rigs().active(), None);
}

#[test]
fn an_open_starter_comes_back_with_the_others() {
    let home = tempfile::tempdir().expect("a folder");
    {
        let (desktop, ..) = both(home.path());
        desktop.tick();
    }
    let (desktop, _bench) = open(home.path(), true);
    let rigs = desktop.open_rigs();
    assert_eq!(rigs.rigs().iter().map(|rig| rig.name.as_str()).collect::<Vec<_>>(), [GUITAR, BASS]);
}

#[test]
fn a_rig_copied_renamed_and_deleted_comes_back() {
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, bench, guitar, _) = both(home.path());
    slower(&desktop);
    let copy = desktop.duplicate_rig(BASS).expect("copied");
    assert_eq!(copy, "Worship Bass 2");
    assert!(desktop.rename_rig(BASS, &copy).is_err(), "never over another");
    desktop.rename_rig(&copy, "École").expect("renamed");
    assert!(desktop.rename_rig(BASS, "école").is_err(), "the same file on a Mac's disk");
    desktop.rename_rig(BASS, "Low end").expect("renamed");
    desktop.tick();
    assert!(plays(&desktop, "Low end"), "its tab is called so");
    assert_eq!(bench.count(), 2, "and plays on");
    let open = desktop.open_rigs();
    assert!(open.active_rig().expect("a rig").unsaved, "its changes with it");
    assert!(!desktop.rigs().contains(&BASS.to_owned()));

    let deleted = desktop.delete_rig("Low end").expect("deleted");
    assert!(!desktop.rigs().contains(&"Low end".to_owned()));
    assert_eq!(desktop.open_rigs().active(), Some(guitar), "its tab closed");
    desktop.undelete_rig(&deleted).expect("back");
    desktop.load_rig("Low end");
    assert!(desktop.open_rigs().active_rig().expect("a rig").unsaved, "and its changes");
}

#[test]
fn a_starter_deleted_stays_deleted_and_the_last_opened_is_first() {
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, ..) = both(home.path());
    assert!(desktop.library()[0].opened.is_some());
    assert!(!desktop.library()[0].stacks.is_empty());
    let deleted = desktop.delete_rig(BASS).expect("deleted");
    assert_eq!(desktop.rigs(), [GUITAR]);
    desktop.undelete_rig(&deleted).expect("back");
    assert_eq!(desktop.rigs(), [GUITAR, BASS]);
}

#[test]
fn a_patch_added_plays_once_the_rig_is_made_again_and_a_knob_makes_nothing() {
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, bench) = open(home.path(), true);
    until(&desktop, "the rig plays", || plays(&desktop, GUITAR));
    let made = bench.count();
    slower(&desktop);
    until(&desktop, "the edit is kept", || {
        desktop.open_rigs().rigs().iter().any(|rig| rig.unsaved)
    });
    assert_eq!(bench.count(), made, "a value is only told");

    let live = desktop.live();
    let mut profile = live.document.profile().expect("its profile");
    let stack = profile.stacks[0].id.clone();
    profile
        .edit(signal_performance::ProfileEdit::NewPatch {
            stack,
            name: "Bridge".into(),
            from: signal_performance::PatchFrom::Empty,
        })
        .expect("a patch");
    live.document.edit(&profile).expect("kept");
    let ids: Vec<String> = profile.rig_patches().patches.into_iter().map(|(id, _)| id).collect();
    until(&desktop, "the rig has the patch", || bench.rig(GUITAR).patches() == ids);
    assert_eq!(bench.count(), made + 1, "made once more");
}

/// The interface unplugged in the middle of a song: the screen says so, and
/// once it's plugged in again the rig plays, on the patch it was on.
#[test]
fn a_rig_whose_interface_comes_back_plays_again_by_itself() {
    use std::sync::atomic::Ordering::Relaxed;
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, bench) = open(home.path(), true);
    until(&desktop, "the rig plays", || plays(&desktop, GUITAR));
    let rig = bench.rig(GUITAR);
    let patch = rig.patches().last().expect("a patch").clone();
    assert!(rig.play(&patch));
    let made = bench.count();
    bench.gone.store(true, Relaxed);
    rig.unplug();
    let says_so = |now: RigNow| matches!(now, RigNow::None { failed: Some(why) } if why.contains("isn't plugged in"));
    until(&desktop, "it's said", || says_so(desktop.rig()));
    let end = Instant::now() + Duration::from_millis(100);
    while Instant::now() < end {
        let before = desktop.tick();
        assert!(says_so(desktop.rig()), "said until it's back");
        drop(before);
    }
    bench.gone.store(false, Relaxed);
    until(&desktop, "it plays again", || plays(&desktop, GUITAR));
    assert_eq!(bench.count(), made + 1);
    assert!(bench.sounds(GUITAR));
    assert_eq!(bench.rig(GUITAR).playing(), patch, "on the patch it was on");
}

/// Signal opened before the interface is plugged in: once it is, it plays.
#[test]
fn a_rig_loaded_with_no_interface_plays_once_theres_one() {
    use std::sync::atomic::Ordering::Relaxed;
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, bench) = open(home.path(), false);
    bench.gone.store(true, Relaxed);
    desktop.load_rig(GUITAR);
    until(&desktop, "it's said", || matches!(desktop.rig(), RigNow::None { failed: Some(_) }));
    bench.gone.store(false, Relaxed);
    until(&desktop, "it plays", || plays(&desktop, GUITAR));
}

/// Another interface chosen on the screen: every rig open goes to it, on the
/// patch it was on, and the choice is there at the next start. None plugged
/// in that was saved, one is chosen all the same.
#[test]
fn the_rigs_go_to_an_interface_chosen_and_come_back_on_it() {
    use std::sync::atomic::Ordering::Relaxed;
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, bench, ..) = both(home.path());
    assert!(
        !desktop.chooses_interface() && desktop.interfaces().is_empty(),
        "nothing to choose of"
    );
    assert!(desktop.play_through("Desk").is_err());
    let listed = || ["Speakers", "Desk"].map(String::from).to_vec();
    let desktop = desktop.choosing_of(Arc::new(listed));
    let on = |name: &str| ["Speakers", "Desk"].map(|each| (each.to_owned(), each == name)).to_vec();
    assert!(desktop.interfaces().iter().all(|(_, on)| !on), "none of those saved is there");
    let patch = bench.rig(BASS).patches().last().expect("a patch").clone();
    assert!(bench.rig(BASS).play(&patch));

    desktop.play_through("Desk").expect("chosen");
    assert_eq!(desktop.interfaces(), on("Desk"));
    until(&desktop, "both made again", || bench.count() == 4 && plays(&desktop, BASS));
    assert_eq!(bench.rig(BASS).playing(), patch, "on the patch it was on");
    assert!(bench.sounds(BASS) && !bench.sounds(GUITAR));

    // The one it's on, pressed again: nothing stops.
    desktop.play_through("Desk").expect("chosen");
    for _ in 0..20 {
        desktop.tick();
    }
    assert_eq!(bench.count(), 4);

    // The interface gone, another is chosen: it plays.
    bench.gone.store(true, Relaxed);
    bench.rig(BASS).unplug();
    until(&desktop, "it's said", || matches!(desktop.rig(), RigNow::None { failed: Some(_) }));
    bench.gone.store(false, Relaxed);
    desktop.play_through("Speakers").expect("chosen");
    until(&desktop, "it plays", || plays(&desktop, BASS));
    drop(desktop);
    let (again, _) = open(home.path(), false);
    assert_eq!(again.choosing_of(Arc::new(listed)).interfaces(), on("Speakers"), "kept");
}

/// A rig closed with changes not saved, copied: the copy has them.
#[test]
fn a_copy_of_a_rig_closed_unsaved_has_its_changes() {
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, _bench, _, bass) = both(home.path());
    slower(&desktop);
    desktop.close_rig(bass);
    let copy = desktop.duplicate_rig(BASS).expect("copied");
    desktop.load_rig(&copy);
    until(&desktop, "the copy", || plays(&desktop, &copy));
    assert_eq!(desktop.live().document.profile().expect("a profile").tempo_bpm, 61.0);
}

/// A cue sheet that doesn't read (a comma too many, by hand) is left as it
/// is by an edit, which says why.
#[test]
fn a_cue_sheet_that_doesnt_read_is_never_saved_over() {
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, _bench) = open(home.path(), false);
    let sheet = home.path().join("signal-home").join("cues.json");
    std::fs::create_dir_all(sheet.parent().expect("its folder")).expect("a folder");
    std::fs::write(&sheet, "{\"songs\":{,}}").expect("written");
    let edit = signal_cues::OverrideEdit::Set {
        scope: signal_cues::Scope::Song,
        block: "delay".into(),
        param: "mix".into(),
        value: 0.4,
    };
    let why = desktop.edit_song_overrides("Washed", &edit).expect_err("refused");
    assert!(why.contains("doesn't read"), "{why}");
    assert_eq!(std::fs::read_to_string(&sheet).expect("there"), "{\"songs\":{,}}");
}

/// The set edited while song 2 is on: it stays on wherever it goes.
#[test]
fn a_set_edited_while_its_played_stays_on_its_song() {
    use setlist::EntryId;
    let entry = EntryId;
    let songs = |of: &[u64]| of.iter().map(|n| (entry(*n), format!("Song {n}"))).collect::<Vec<_>>();
    let at = signal_cues::Place { song: 1, cue: 2 };
    let on = Some(entry(2));
    let still = |of: &[u64]| crate::host::still_at(at, on, &songs(of));
    assert_eq!(still(&[2, 1, 3]), signal_cues::Place { song: 0, cue: 2 });
    assert_eq!(still(&[4, 1, 2, 3]), signal_cues::Place { song: 2, cue: 2 });
    assert_eq!(still(&[1, 3]), signal_cues::Place { song: 1, cue: 0 }, "gone: what took its place");
    assert_eq!(still(&[1]), signal_cues::Place { song: 0, cue: 0 });
}

/// An agent's edit of a rig closed with changes never saved: they stay, with
/// the edit in them. A patch it adds has an id of its own whatever its name.
#[test]
fn an_agents_edit_of_a_closed_rig_keeps_its_unsaved_changes() {
    use signal_live::{LiveAction, PatchFrom};
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, _bench, _, bass) = both(home.path());
    slower(&desktop);
    let first = desktop.live().document.profile().expect("a profile");
    let from = first.playing_patch().name.clone();
    desktop.close_rig(bass);
    desktop.tick();
    for name in ["Lead 1", "Lead-1"] {
        desktop
            .edit_profile(&LiveAction::ProfilePutPatch {
                profile: BASS.into(),
                stack: "Agent".into(),
                patch: name.into(),
                from: PatchFrom {
                    profile: BASS.into(),
                    patch: from.clone(),
                },
                modules: Vec::new(),
                colour: None,
                simple: false,
                bypass: Vec::new(),
            })
            .expect("added");
    }
    desktop.load_rig(BASS);
    until(&desktop, "the bass again", || plays(&desktop, BASS));
    let now = desktop.live().document.profile().expect("a profile");
    assert_eq!(now.tempo_bpm, 61.0, "the change nobody saved");
    let ids: Vec<&str> = now
        .stacks
        .iter()
        .find(|stack| stack.name == "Agent")
        .expect("its stack")
        .patches
        .iter()
        .map(|patch| patch.id.0.as_str())
        .collect();
    assert_eq!(ids, ["lead-1", "lead-1-2"]);
}

/// An agent edits a file copied by hand, twice at once: the rig it was
/// copied from is as it was, and so is the first of the backups.
#[test]
fn an_agents_edits_of_a_copied_file_are_the_copys() {
    use signal_live::LiveAction;
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, _bench) = open(home.path(), false);
    let at = |name: &str| signal_performance_store::profile_path_in(&home.path().join("signal-home"), name);
    let own = signal_performance_store::starter_named(&home.path().join("signal-home"), GUITAR);
    signal_performance_store::save_profile(at(GUITAR), &own).expect("saved");
    std::fs::copy(at(GUITAR), at("Mine")).expect("copied");
    let before = std::fs::read(at(GUITAR)).expect("read");
    for gain_db in [-3.0, -6.0] {
        let edit = LiveAction::ProfileSetLevel {
            profile: "Mine".into(),
            patch: own.stacks[0].patches[0].name.clone(),
            gain_db,
        };
        desktop.edit_profile(&edit).expect("edited");
    }
    assert_eq!(std::fs::read(at(GUITAR)).expect("read"), before);
    let mut kept: Vec<_> = std::fs::read_dir(at("Mine").parent().expect("its folder"))
        .expect("the folder")
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("Mine.json.bak-"))
        .map(|entry| std::fs::read(entry.path()).expect("read"))
        .collect();
    assert_eq!(kept.len(), 2);
    kept.retain(|kept| *kept == before);
    assert_eq!(kept.len(), 1, "as it was copied");
}

/// An agent renames a rig as the library does: never over another, never to a
/// name that isn't a file's.
#[test]
fn an_agent_renames_no_rig_over_another() {
    use signal_live::{LiveAction, NewProfileFrom, StackEdit};
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, _bench, _, _) = both(home.path());
    let rename = |to: &str| {
        desktop.edit_profile(&LiveAction::ProfileEdit {
            profile: BASS.into(),
            edit: StackEdit::RenameProfile { name: to.into() },
        })
    };
    assert!(rename(GUITAR).is_err(), "never over another");
    assert!(rename("a/b").is_err(), "nor out of its folder");
    rename("Low end").expect("renamed");
    desktop.tick();
    assert!(plays(&desktop, "Low end"));
    let new = LiveAction::ProfileNew {
        profile: "../x".into(),
        from: NewProfileFrom::Factory,
    };
    assert!(desktop.edit_profile(&new).is_err());
}

/// A knob dragged over a song keeps one backup of the sheet, not ten of the
/// drag.
#[test]
fn a_knob_dragged_leaves_the_cue_sheets_backups() {
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, _bench) = open(home.path(), false);
    let folder = home.path().join("signal-home");
    std::fs::create_dir_all(&folder).expect("a folder");
    let old: Vec<_> = (1..=9).map(|n| folder.join(format!("cues.json.bak-{n}"))).collect();
    for path in &old {
        std::fs::write(path, "{}").expect("written");
    }
    for n in 0..30 {
        let edit = signal_cues::OverrideEdit::Set {
            scope: signal_cues::Scope::Song,
            block: "delay".into(),
            param: "mix".into(),
            value: f64::from(n) / 30.0,
        };
        desktop.edit_song_overrides("Washed", &edit).expect("kept");
    }
    assert!(old.iter().all(|path| path.exists()));
}
