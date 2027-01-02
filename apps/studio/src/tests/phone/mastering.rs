//! The song's mastering section on the phone: reached from More, an effect
//! added, and heard at one press.

use super::*;

#[test]
#[ignore = "sets the phone window's process environment, run alone"]
fn mastering_is_filled_and_heard_from_more() {
    let root = tempfile::tempdir().expect("a folder");
    let (folders, setlist) = library(root.path(), None);
    let mut run = Run::open(root.path(), &folders, &setlist);
    run.go(&format!("setlist={setlist},set=session,tab=mixer,song=0"));
    run.until("the master", Duration::from_secs(20), |run| run.has("[data-touch-master]"));
    run.tap("[data-touch=more]");
    run.until("More", Duration::from_secs(5), |run| run.has("[data-touch-option=Mastering]"));
    run.run_for(Duration::from_millis(300));
    run.shot("mastering-phone-more");
    run.tap("[data-touch-option=Mastering]");
    run.until("the section", Duration::from_secs(5), |run| run.has("[data-touch-mastering=false]"));
    run.run_for(Duration::from_millis(300));
    run.shot("mastering-phone-empty");
    run.tap("[data-touch-to=Limiter]");
    run.until("the limiter in it", Duration::from_secs(5), |run| {
        run.has("[data-touch-mastered-by]")
    });
    run.tap("[data-touch-switch=Hear\u{a0}mastering]");
    run.until("it's heard", Duration::from_secs(5), |run| {
        run.has("[data-touch-mastering=true]") && run.harness.engine.mastering_heard().is_some_and(|heard| heard.on)
    });
    run.run_for(Duration::from_millis(300));
    run.shot("mastering-phone-heard");
}
