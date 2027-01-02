//! Somebody listens, said from the phone's own pages: to the engine here,
//! and to the computer the song is on.

use std::sync::{Arc, Weak};

use home_machine::desk::{Listening, News, Say};

use super::*;

/// Home, which keeps what it's told and says it back.
struct Keeps {
    engine: Weak<studio_engine::Engine>,
    now: Arc<Mutex<Listening>>,
}

impl studio_engine::Away for Keeps {
    fn say(&self, say: Say) -> bool {
        if let Say::Listening { on } = say {
            let now = {
                let mut now = self.now.lock().unwrap();
                now.on = on.filter(|_| now.may).unwrap_or(now.on);
                *now
            };
            let engine = self.engine.clone();
            // As it comes over the line: later, and on another thread.
            std::thread::spawn(move || engine.upgrade().map(|engine| engine.home_says(News::Listening(now))));
        }
        true
    }
    fn look_at(&self, _: &media::MediaId) {}
    fn look_into(&self, _: home_machine::effects::Question) {}
}

const WITHIN: Duration = Duration::from_secs(5);

/// The switch in More pressed, until the top bar says `on`.
fn switched(run: &mut Run, on: bool) {
    run.tap("[data-touch=more]");
    run.until("the switch", WITHIN, |run| run.has("[data-listening]"));
    run.run_for(Duration::from_millis(300));
    run.tap("[data-listening]");
    run.until("it's switched", WITHIN, |run| run.has(&format!("[data-listening={on}]")));
    assert_eq!(run.has("[data-touch=listening]"), on, "the top bar says so");
    run.run_for(Duration::from_millis(300));
    run.shot(if on { "listening-phone-on" } else { "listening-phone-off" });
    run.tap("[data-touch=sheet-away]");
    run.run_for(Duration::from_millis(300));
}

#[test]
#[ignore = "uses the phone window's process environment, run alone"]
fn listening_is_switched_from_more_here_and_where_the_song_is() {
    let root = tempfile::tempdir().expect("a folder");
    let (folders, setlist) = library(root.path(), None);
    let mut run = Run::open(root.path(), &folders, &setlist);
    run.go(&format!("setlist={setlist},set=session,tab=mixer,song=0"));
    run.until("the master", Duration::from_secs(20), |run| run.has("[data-touch-master]"));
    let engine = run.harness.engine.clone();
    switched(&mut run, true);
    let here = engine.show_mode().listening.expect("the phone's own engine");
    assert!(!here.by_agent, "it's the owner's");
    switched(&mut run, false);
    assert_eq!(engine.show_mode().listening, None);

    // The song on another computer: that one's told, and not the engine here.
    let now = Arc::new(Mutex::new(Listening { on: false, may: true }));
    engine.go_elsewhere(Arc::new(Keeps {
        engine: Arc::downgrade(&engine),
        now: now.clone(),
    }));
    switched(&mut run, true);
    assert!(now.lock().unwrap().on && engine.show_mode().listening.is_none());

    // Ended in its window, it's off here too; on again, the bar says so.
    for on in [false, true] {
        engine.home_says(News::Listening(Listening { on, may: true }));
        run.until("the bar follows", WITHIN, |run| run.has("[data-touch=listening]") == on);
    }

    // A device that may only listen sees it, and has nothing to press.
    *now.lock().unwrap() = Listening { on: true, may: false };
    engine.home_says(News::Listening(Listening { on: true, may: false }));
    run.run_for(Duration::from_millis(500));
    run.tap("[data-touch=listening]");
    run.until("More", WITHIN, |run| run.has("[data-listening=true]"));
    run.tap("[data-listening]");
    run.run_for(Duration::from_millis(500));
    assert!(now.lock().unwrap().on && run.has("[data-listening=true]"));
    engine.come_home();
}
