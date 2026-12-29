//! The setlists every app has, in the rig screen's sidebar: opened,
//! changed and gone back from there.

use std::time::Duration;

use setlist::EntryId;
use setlist_conformance::everywhere::{self, Person as _};
use signal_pages::Mode;

use crate::common::{Run, desktop, library};

const SOON: Duration = Duration::from_secs(10);

/// The songs the sidebar lists.
fn listed(run: &Run) -> usize {
    run.values("data-signal-setlist-mark").len()
}

fn picture(run: &mut Run, name: &str) {
    if let Some(folder) = std::env::var_os("SETLIST_PICTURES") {
        let folder = std::path::PathBuf::from(folder);
        std::fs::create_dir_all(&folder).expect("the pictures' folder");
        // Pages slide in: taken at rest.
        let now = run.now();
        run.window
            .settle_until_quiet(now, Duration::from_millis(300), Duration::from_secs(3));
        headless_window::write_png(&folder.join(format!("signal-{name}.png")), &run.window.pixels()).expect("written");
    }
}

/// The set's page's row of the song `title` pressed.
fn tap_song(run: &mut Run, title: &str) {
    let tree = run.window.tree();
    let called = |(name, value): &(String, String)| name == "data-home-song" && value == title;
    let row = tree
        .elements
        .iter()
        .find(|element| element.attrs.iter().any(called))
        .expect("the song's row");
    let (x, y, _, height) = row.shown;
    // Its title, clear of the grip and the buttons at its ends.
    let at = (x + 110.0, y + height / 2.0);
    let now = run.now();
    run.window.move_to(at, false, now);
    run.window.down(at, now);
    run.window.up(at, now + 16.0);
    run.frame();
}

/// The sidebar's list has the song `title` as the one now.
fn is_up(run: &Run, title: &str) -> bool {
    let tree = run.window.tree();
    let has = |attrs: &[(String, String)], name: &str, value: &str| attrs.iter().any(|(n, v)| n == name && v == value);
    let up = |attrs: &[(String, String)]| has(attrs, "data-signal-setlist-mark", "now") && has(attrs, "data-signal-setlist-song", title);
    tree.elements.iter().any(|element| up(&element.attrs))
}

#[test]
fn a_set_is_opened_and_changed_from_the_sidebar_and_a_song_pressed_is_up() {
    let root = tempfile::tempdir().expect("a folder");
    let library = library(root.path());
    let store = signal_assembly::setlist_store(&library.songs, &library.setlists);
    let on_disk = || store.setlists().setlists().next().expect("the set").clone();
    let songs = || on_disk().entries.iter().filter(|entry| entry.song().is_some()).count();
    std::fs::create_dir_all(root.path().join("signal-home")).expect("Signal's home");
    let (host, _rigs) = desktop(root.path(), &library, Mode::Standalone, None);
    let mut run = Run::open(host, (1280, 900));
    run.opened();
    run.tap("[data-side-tab=Setlist]");
    run.until("the set", SOON, |run| run.has("[data-signal-setlist=set]"));
    let before = listed(&run);
    assert_eq!(before, songs());
    picture(&mut run, "sidebar");

    run.step = "its name pressed";
    run.press("[data-signal-setlist-sets]");
    run.until("the sets", SOON, |run| run.has("[data-signal-setlist=pages] [data-home-setlist]"));
    picture(&mut run, "sets");
    run.press("[data-signal-setlist=pages] [data-home-setlist]");
    run.until("the set's page", SOON, |run| run.has("[data-set-edit]"));
    picture(&mut run, "set");

    run.step = "its first song taken out";
    let EntryId(first) = library.entries[0].0;
    run.press(&format!("[data-set-edit=\"{first}\"]"));
    run.until("the song's sheet", SOON, |run| run.has("[data-set-press=take-out]"));
    picture(&mut run, "entry");
    run.press("[data-set-press=take-out]");
    run.until("it's kept", SOON, |_| songs() == before - 1);
    assert!(on_disk().entry(EntryId(first)).is_none());

    run.step = "the next song pressed";
    let title = library.entries[1].1.clone();
    run.until("the song's sheet gone", SOON, |run| !run.has("[data-set-sheet]"));
    tap_song(&mut run, &title);
    run.until("the sidebar's own list again", SOON, |run| run.has("[data-signal-setlist=set]"));
    assert_eq!(listed(&run), before - 1);
    run.until("it's up", SOON, |run| is_up(run, &title));
}

/// A phone has them as its Overview: the set's page, changed the same way.
#[test]
fn a_phone_changes_the_set_on_its_overview() {
    let root = tempfile::tempdir().expect("a folder");
    let library = library(root.path());
    let store = signal_assembly::setlist_store(&library.songs, &library.setlists);
    let titles = || -> Vec<String> {
        let sets = store.setlists();
        let set = sets.setlists().next().expect("the set");
        set.songs().map(|entry| entry.piece.title()).collect()
    };
    std::fs::create_dir_all(root.path().join("signal-home")).expect("Signal's home");
    let (host, _rigs) = desktop(root.path(), &library, Mode::Standalone, None);
    let mut run = Run::open(host, (390, 844));
    run.until("the way back", SOON, |run| run.has("[data-home-press=back]"));
    run.press("[data-home-press=back]");
    run.until("the set's page", SOON, |run| run.has("[data-set-edit]"));
    picture(&mut run, "phone-set");
    let was = titles();
    let EntryId(second) = library.entries[1].0;
    run.press(&format!("[data-set-edit=\"{second}\"]"));
    run.until("the song's sheet", SOON, |run| run.has("[data-set-press=up]"));
    picture(&mut run, "phone-entry");
    run.press("[data-set-press=up]");
    run.until("it's kept", SOON, |_| titles() != was);
    assert_eq!(titles()[..2], [was[1].clone(), was[0].clone()]);
}

impl everywhere::Person for Run {
    fn press(&mut self, selector: &str) {
        self.until(selector, SOON, |run| run.window.middle(selector).is_some());
        // Where it rests, once a sheet is up.
        let now = self.now();
        self.window
            .settle_until_quiet(now, Duration::from_millis(100), Duration::from_secs(2));
        self.tap(selector);
    }

    fn press_song(&mut self, title: &str) {
        self.until(title, SOON, |run| run.has_value("data-home-song", title));
        tap_song(self, title);
    }

    fn key(&mut self, name: &str) {
        let now = self.now();
        self.window.key(name, now);
        self.frame();
    }

    fn has(&self, selector: &str) -> bool {
        Run::has(self, selector)
    }
}

/// Signal's window on the library in `root`, its sidebar on every set.
fn every_set(root: &std::path::Path, library: &crate::common::Library) -> Run {
    std::fs::create_dir_all(root.join("signal-home")).expect("Signal's home");
    let (host, _rigs) = desktop(root, library, Mode::Standalone, None);
    let mut run = Run::open(host, (1280, 900));
    run.opened();
    run.press("[data-side-tab=Setlist]");
    run.press("[data-signal-setlist-sets]");
    run
}

#[test]
fn a_setlist_made_in_signal_is_the_file_every_app_writes() {
    let root = tempfile::tempdir().expect("a folder");
    let library = library(root.path());
    let mut run = every_set(root.path(), &library);
    run.press("[data-home-press=new-set]");
    everywhere::name_it(&mut run);
    everywhere::fill_it(&mut run);
    let text = || std::fs::read_to_string(library.setlists.join(everywhere::FILE)).unwrap_or_default();
    run.until("the key, kept", SOON, |_| text().contains("key D"));
    everywhere::is_it(&text());
}

#[test]
fn a_setlist_another_app_made_opens_in_signal_on_its_song() {
    let root = tempfile::tempdir().expect("a folder");
    let library = library(root.path());
    std::fs::write(library.setlists.join(everywhere::FILE), everywhere::TEXT).expect("written");
    let mut run = every_set(root.path(), &library);
    run.press(&format!("[data-home-setlist={}]", everywhere::NAME));
    let (_, second) = everywhere::SONGS[1];
    run.press_song(second);
    run.until("its song, up", SOON, |run| is_up(run, second));
    assert!(run.text("[data-signal-setlist-name]").contains(everywhere::NAME));
}
