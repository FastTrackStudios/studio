//! The block library in Signal's Browser: a module's presets listed by
//! preset and variation, one applied to the playing patch (its delay and
//! reverb take the preset's values, kept with the rig open until it's saved),
//! and a block preset of a kind the patch hasn't adds that block.

use super::common;

use std::path::Path;
use std::time::Duration;

use common::{Run, desktop, library};
use signal_pages::Mode;

const DESKTOP: (u32, u32) = (1280, 820);

/// The playing patch of the rig open, as Signal's home `home` keeps its
/// changes.
fn playing(home: &Path) -> Option<signal_performance::Patch> {
    let text = std::fs::read(home.join("open/Worship Guitar.json")).ok()?;
    let kept: serde_json::Value = serde_json::from_slice(&text).ok()?;
    let profile: signal_performance::Profile = serde_json::from_value(kept["profile"].clone()).ok()?;
    Some(profile.playing_patch().clone())
}

fn block<'a>(patch: &'a signal_performance::Patch, id: &str) -> Option<&'a signal::Block> {
    patch.chain.lanes.iter().flat_map(|l| &l.blocks).find(|b| b.id == id)
}

fn write(path: &Path, value: &serde_json::Value) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("the folder");
    std::fs::write(path, value.to_string()).expect("written");
}

/// Tap `selector`, in the list `over` is in: scrolled to first.
fn tap_in(run: &mut Run, over: &str, selector: &str) {
    let at = run.window.middle(over).expect("the list");
    let turn = |run: &mut Run| {
        let now = run.now();
        run.window.wheel(at, 2.0, now);
        run.frame();
    };
    if run.window.middle(selector).is_none() {
        while run.window.middle(selector).is_none() && run.now() < 60_000.0 {
            turn(run);
        }
        // Its edge is in: once more, and its middle is.
        turn(run);
    }
    run.tap(selector);
}

#[test]
fn a_time_preset_from_the_browser_sets_the_patchs_delay_and_reverb() {
    let root = tempfile::tempdir().expect("a folder");
    let library = library(root.path());
    let home = root.path().join("signal-home");
    // A Time preset (as `signal import-old` writes them) and a block preset.
    let hall = serde_json::json!({"blocks": [
        {"id": "delay", "kind": {"signal": "delay"}, "name": "DLY 1", "params": {"mix": 0.55, "feedback": 0.44}, "bypass": false},
        {"id": "verb", "kind": {"signal": "reverb"}, "name": "VERB 1", "params": {"mix": 0.66, "decay": 0.7}, "bypass": false},
    ]});
    write(&home.join("presets/modules/Time/Ambience · Hall.json"), &hall);
    write(
        &home.join("presets/modules/Time/Lead · Quarter.json"),
        &serde_json::json!({"blocks": []}),
    );
    write(
        &home.join("presets/blocks/flanger/Jet.json"),
        &serde_json::json!({"params": {"rate": 0.3}, "bypass": false}),
    );
    let (host, _rigs) = desktop(root.path(), &library, Mode::Standalone, None);
    let mut run = Run::open(host, DESKTOP);
    run.opened();
    run.until("the rig's screen", Duration::from_secs(10), |run| {
        run.has("[data-signal-live=screen]")
    });

    run.step = "the Browser, on Time";
    run.tap("[data-foot=browser]");
    run.until("the Time kind", Duration::from_secs(10), |run| run.has("[data-browser-kind=Time]"));
    assert!(run.has("[data-browser-kind=block-flanger]"), "each block kind listed");
    run.tap("[data-browser-kind=Time]");
    run.until("Time's presets", Duration::from_secs(10), |run| {
        run.has("[data-browser-preset=ambience]")
    });
    assert!(run.has("[data-browser-preset=lead]"), "each preset of the module");
    run.tap("[data-browser-preset=ambience]");
    run.until("Ambience's variations", Duration::from_secs(10), |run| {
        run.has("[data-browser-thing=ambience-hall]")
    });

    run.step = "Ambience · Hall applied";
    let before = playing(&home)
        .or_else(|| Some(signal_performance::worship_guitar("captures").playing_patch().clone()))
        .expect("a patch");
    assert_ne!(block(&before, "delay").and_then(|b| b.params.get("mix")), Some(&0.55));
    run.tap("[data-browser-thing=ambience-hall]");
    run.until("it marked playing", Duration::from_secs(10), |run| {
        run.has("[data-browser-thing=ambience-hall][data-browser-playing=true]")
    });
    run.until("the patch's delay and reverb, kept", Duration::from_secs(10), |_| {
        playing(&home).is_some_and(|p| {
            block(&p, "delay").is_some_and(|b| b.params.get("mix") == Some(&0.55) && b.params.get("feedback") == Some(&0.44) && !b.bypass)
                && block(&p, "verb").is_some_and(|b| b.params.get("mix") == Some(&0.66) && !b.bypass)
        })
    });

    run.step = "a block preset of a kind the patch hasn't";
    tap_in(&mut run, "[data-browser-kind]", "[data-browser-kind=block-flanger]");
    run.until("the flanger presets", Duration::from_secs(10), |run| {
        run.has("[data-browser-thing=jet]")
    });
    run.tap("[data-browser-thing=jet]");
    run.until("a flanger added", Duration::from_secs(10), |_| {
        playing(&home).is_some_and(|p| {
            p.chain.lanes[0]
                .blocks
                .iter()
                .any(|b| b.kind == signal::BlockKind::Signal("flanger".into()) && b.params.get("rate") == Some(&0.3))
        })
    });
}

/// A new block from the browser, then another in its place: Replace shows
/// blocks only, and the chain is as long as it was.
#[test]
fn a_new_block_is_added_and_another_put_in_its_place() {
    let root = tempfile::tempdir().expect("a folder");
    let library = library(root.path());
    let home = root.path().join("signal-home");
    let (host, _rigs) = desktop(root.path(), &library, Mode::Standalone, None);
    let mut run = Run::open(host, DESKTOP);
    run.opened();
    run.until("the rig's screen", Duration::from_secs(10), |run| {
        run.has("[data-signal-live=screen]")
    });
    run.tap("[data-foot=browser]");
    run.until("the new blocks", Duration::from_secs(10), |run| run.has("[data-browser-kind=new]"));
    run.tap("[data-browser-kind=new]");
    run.until("a chorus", Duration::from_secs(10), |run| run.has("[data-browser-thing=chorus]"));
    let names = |home: &Path| {
        playing(home)
            .map(|patch| {
                patch.chain.lanes[0]
                    .blocks
                    .iter()
                    .map(|block| block.name.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    let count = |home: &Path, name: &str| names(home).iter().filter(|each| *each == name).count();
    run.tap("[data-browser-thing=chorus]");
    run.until("one more than the rig's own", Duration::from_secs(10), |_| {
        count(&home, "Chorus") == 2
    });
    let (long, tremolos) = (names(&home).len(), count(&home, "Tremolo"));

    run.step = "another in its place";
    run.tap("[data-foot=routing]");
    run.frame();
    let now = run.now();
    run.window.press("alt+r", now);
    run.until("blocks, and nothing else", Duration::from_secs(10), |run| {
        run.has("[data-browser-kind=new]") && !run.has("[data-browser-kind=patches]")
    });
    tap_in(&mut run, "[data-browser-thing]", "[data-browser-thing=trem]");
    run.until("the tremolo", Duration::from_secs(10), |_| count(&home, "Tremolo") == tremolos + 1);
    assert_eq!(count(&home, "Chorus"), 1);
    assert_eq!(names(&home).len(), long);
}
