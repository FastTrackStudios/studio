//! Signal's window, in process, as the owner set its navigation
//! (`docs/apps.md`): it opens on the set's Overview (the songs and each
//! one's rig; none of Session's pages, no swipe, no Listen); Open goes into
//! Signal's view (Signal · Switches · Macros · Browser); Back comes out. No
//! rig plays until Load is pressed. On the made-up library, a phone's
//! width (the launcher's pages) and a desktop's (the rig's whole screen:
//! top bar, sidebar, foot bar).

mod common;

use std::time::Duration;

use common::{Run, SONG_RIG, desktop, library};
use signal_pages::Mode;

/// An iPhone 16 Pro's screen, points; and the desktop window's.
const PHONE: (u32, u32) = (402, 874);
const DESKTOP: (u32, u32) = (1280, 820);

fn walk(size: (u32, u32), wide: bool) {
    let root = tempfile::tempdir().expect("a folder");
    let library = library(root.path());
    let (host, rigs) = desktop(root.path(), &library, Mode::Standalone, None);
    let mut run = Run::open(host, size);

    run.step = "the rig chooser";
    run.until("the rig chooser", Duration::from_secs(20), |run| run.has("[data-signal-rigs-back]"));
    assert!(run.has("[data-signal-rig-choice=\"Worship Guitar\"]") || run.values("data-signal-rig-choice").iter().any(|(name, _)| name == "Worship Guitar"), "the starters are offered");
    run.tap("[data-signal-rigs-back]");

    run.step = "the set's Overview";
    run.until("the Overview", Duration::from_secs(20), |run| run.showing("Overview"));
    assert!(run.has("[data-signal-mode=standalone]"), "the mode bar says Standalone");
    assert!(
        run.has("[data-signal-rig=none]") && run.has("[data-signal-press=load]"),
        "no rig until Load"
    );
    assert!(rigs.borrow().is_empty(), "nothing was made");
    assert!(!run.has("[data-home-sets]"), "no set dots: nothing to swipe to");
    for tab in ["Chart", "Lyrics", "Teams", "Notes", "More", "Session", "Ignition"] {
        assert!(!run.has(&format!("[data-home-tab={tab}]")), "no {tab}: not Signal's");
    }
    assert!(!run.has("[data-home-press=play-the-set]"), "no Listen: Signal plays no tracks");
    assert!(run.has("[data-home-press=open-view]"), "Open Signal, beside the pill");
    run.until("each song's rig", Duration::from_secs(10), |run| {
        run.has("[data-home-song] [data-song-rig]")
    });
    let chips = run.values("data-song-rig");
    let rigged: Vec<&(String, String)> = chips.iter().filter(|(kind, _)| kind == "rig").collect();
    assert_eq!(rigged.len(), 1, "song two's session alone holds a rig: {chips:?}");
    assert!(
        rigged[0].1.contains(SONG_RIG),
        "its chip names the rig and its patches: {:?}",
        rigged[0].1
    );
    assert_eq!(
        chips.iter().filter(|(kind, _)| kind == "none").count(),
        library.entries.len() - 1,
        "every other song's has none"
    );

    run.step = "Open Signal";
    run.tap("[data-home-press=open-view]");
    run.until("Signal's page", Duration::from_secs(10), |run| run.has("[data-signal-page=signal]"));
    if wide {
        // The rig's whole screen: top bar, sidebar, foot bar; the launcher's
        // pill and its pages are the phone's.
        assert!(run.has("[data-signal-live=screen]"), "the rig's screen");
        assert!(run.has("[data-signal-mode=standalone]"), "the top bar says the mode");
        assert!(!run.has("[data-home-tab=Switches]"), "no pill: the foot bar has the switches");

        run.step = "the sidebar opens on the set";
        run.until("the set in the sidebar", Duration::from_secs(10), |run| run.has("[data-signal-setlist=set]"));
        for (_, title, _) in &library.entries {
            assert!(run.has_value("data-signal-setlist-song", title), "the set's song {title} is listed");
        }
        run.tap("[data-side-tab=Profile]");
        run.until("the profile", Duration::from_secs(10), |run| !run.has("[data-signal-setlist=set]"));
        assert!(run.has("[data-signal-rig-row=controller]"), "Load is in the sidebar");

        run.step = "Load";
        run.tap("[data-signal-load-badge]");
        // The rig's pages are made again on the rig, on the set's tab.
        run.until("the pages made again", Duration::from_secs(10), |run| run.has("[data-signal-setlist=set]"));
        run.tap("[data-side-tab=Profile]");
        run.until("the rig playing", Duration::from_secs(10), |run| run.has("[data-signal-rig-row=loaded]"));
        assert_eq!(*rigs.borrow(), ["Worship Guitar"], "Load made the library's rig, once");
        assert!(run.has("[data-signal-page=signal]"), "the page made again on the rig");

        run.step = "Rigs";
        run.tap("[data-foot=way-out]");
        run.until("the rig chooser", Duration::from_secs(10), |run| run.has("[data-signal-rigs]"));
        assert!(run.values("data-signal-rig-choice").iter().any(|(name, text)| name == "Worship Guitar" && text.contains("LOADED")), "the rig playing is marked");
        run.tap("[data-signal-rigs-back]");
        run.until("back in the rig", Duration::from_secs(10), |run| run.has("[data-signal-page=signal]"));
        run.step = "Unload";
        run.tap("[data-side-tab=Profile]");
        run.until("the profile", Duration::from_secs(10), |run| run.has("[data-signal-unload]"));
        run.tap("[data-signal-unload]");
        run.until("no rig", Duration::from_secs(10), |run| run.has("[data-signal-load-badge]"));
        return;
    } else {
        assert!(run.showing("Signal"));
        for tab in ["Switches", "Macros", "Browser"] {
            assert!(run.has(&format!("[data-home-tab={tab}]")), "Signal's view has {tab}");
        }
        assert!(
            !run.has("[data-home-tab=Overview]") && !run.has("[data-home-sets]"),
            "one set of tabs, no dots"
        );

        run.step = "Switches";
        run.tap("[data-home-tab=Switches]");
        run.until("Switches", Duration::from_secs(10), |run| {
            run.showing("Switches") && run.has("[data-signal-page=switches]")
        });

        run.step = "Load";
        run.tap("[data-signal-press=load]");
        run.until("the rig playing", Duration::from_secs(10), |run| {
            run.has("[data-signal-rig=playing]")
        });
        assert_eq!(*rigs.borrow(), ["Worship Guitar"], "Load made the library's rig, once");
        assert!(run.has("[data-signal-page=switches]"), "the page made again on the rig");

        run.step = "Back";
        run.tap("[data-home-press=back]");
    }
    run.until("the Overview again", Duration::from_secs(10), |run| run.showing("Overview"));
    assert!(run.has("[data-signal-rig=playing]"), "the rig plays on at the Overview");

    run.step = "Unload";
    run.tap("[data-signal-press=unload]");
    run.until("no rig", Duration::from_secs(10), |run| run.has("[data-signal-rig=none]"));
}

#[test]
fn on_a_phone_it_opens_on_the_overview_and_open_goes_into_signals_view() {
    walk(PHONE, false);
}

#[test]
fn on_a_desktop_open_is_the_rigs_whole_screen() {
    walk(DESKTOP, true);
}
