//! The stage desk (`studio --stage-desk`): old Studio's three-window Stage
//! (`apps/studio/src/stage.rs` at `6985ad98f`), one person on the one
//! engine, each window full-screen on its own monitor:
//!
//! - **middle**, "Studio — <set>": the song's progress bar across the top,
//!   the arrangement with the mixer beside it on a wide display (1070
//!   points wide) or under it (0.62) when narrower: the Session screenset;
//! - **left**, "Chart — <set>": the chart over the lyrics (0.67), both
//!   following the song: Chart and Lyrics;
//! - **right**, "Lighting — <set>": Ignition.
//!
//! A **studio project** (a setlist of kind `record`, old `# kind: studio`:
//! an album being made, not a show) has no lighting: its middle window is
//! the progress bar over the arrangement alone (Score), and the right one,
//! "Mixer — <set>", the mixer.
//!
//! On KDE, Studio places them itself: [`Placement::load`] hands KWin a
//! script over D-Bus ([`kwin_script`]) that sends each window, by its title
//! and this process's id, to its monitor and makes it full-screen, now and
//! whenever it opens again; the script goes when Studio does.

use std::path::PathBuf;
use std::process::Command;

use crate::studio::{CHART_AND_LYRICS, IGNITION, MIXER_ALONE, SCORE};

/// The monitors, as this desk names them (`kscreen-doctor -o`).
pub mod monitor {
    /// Portrait, 1440×2560.
    pub const LEFT: &str = "DP-5";
    /// 5120×1440.
    pub const MIDDLE: &str = "DP-4";
    /// 2560×1440.
    pub const RIGHT: &str = "DP-3";
}

/// The shipped screenset the middle window shows for a show.
pub const SESSION: &str = "Session";

/// One of the stage desk's windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageWindow {
    /// What the desktop knows it by, and places it by.
    pub title: String,
    pub screenset: &'static str,
    /// The monitor it goes on.
    pub monitor: &'static str,
}

/// The stage desk for the setlist named `set`, of `kind`: its windows, the
/// main (middle) one first.
#[must_use]
pub fn desk(set: &str, kind: setlist::Kind) -> [StageWindow; 3] {
    let record = kind == setlist::Kind::Studio;
    let window = |name: &str, screenset, monitor| StageWindow {
        title: format!("{name} — {set}"),
        screenset,
        monitor,
    };
    [
        window("Studio", if record { SCORE } else { SESSION }, monitor::MIDDLE),
        window("Chart", CHART_AND_LYRICS, monitor::LEFT),
        if record {
            window("Mixer", MIXER_ALONE, monitor::RIGHT)
        } else {
            window("Lighting", IGNITION, monitor::RIGHT)
        },
    ]
}

/// The name the script is loaded under: one stage desk's at a time.
pub const SCRIPT: &str = "studio-stage-desk";

/// The KWin (6) script that puts each of `windows`, a window of process
/// `pid` titled as it is, full-screen on its monitor: now, when it opens,
/// and when its title is set after it opens. A window whose monitor isn't
/// connected is left where it is.
///
/// KWin 6 refuses `frameGeometry = screen.geometry` (a `Rect` for a
/// `RectF`) and has no `Qt.rect`: the window is sent to the monitor
/// (`workspace.sendClientToScreen`), then made full-screen there.
#[must_use]
pub fn kwin_script(windows: &[StageWindow], pid: u32) -> String {
    let places: Vec<String> = windows
        .iter()
        .map(|window| format!("    {}: {},", quoted(&window.title), quoted(window.monitor)))
        .collect();
    format!(
        r#"// Studio's stage desk: each window to its monitor, full-screen
// (written by Studio for process {pid}, unloaded when it ends).
const PID = {pid};
const PLACES = {{
{places}
}};

function place(window) {{
    const output = PLACES[window.caption];
    if (!output || window.pid !== PID) {{
        return;
    }}
    const screen = workspace.screens.find((s) => s.name === output);
    if (!screen) {{
        print("stage desk: no monitor " + output + " for " + window.caption + ": left where it is");
        return;
    }}
    if (window.output === screen && window.fullScreen) {{
        return;
    }}
    window.fullScreen = false;
    workspace.sendClientToScreen(window, screen);
    window.fullScreen = true;
    print("stage desk: " + window.caption + " on " + output);
}}

function watch(window) {{
    place(window);
    window.captionChanged.connect(() => place(window));
}}

workspace.windowList().forEach(watch);
workspace.windowAdded.connect(watch);
"#,
        places = places.join("\n"),
    )
}

/// `text` as a JavaScript string.
fn quoted(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

/// Whether this desktop is KDE's (KWin places the windows).
#[must_use]
pub fn on_kde(current_desktop: Option<&str>) -> bool {
    current_desktop.is_some_and(|desktops| desktops.split(':').any(|desktop| desktop.eq_ignore_ascii_case("KDE")))
}

/// The placement script loaded into KWin: unloaded, and its file removed,
/// when dropped (Studio closing).
#[derive(Debug)]
pub struct Placement {
    file: PathBuf,
}

impl Placement {
    /// Write `script` to the runtime folder `dir` and load it into KWin
    /// over D-Bus as [`SCRIPT`] (one loaded before, a stage desk that
    /// didn't close, is unloaded first), then run it.
    ///
    /// # Errors
    ///
    /// The file couldn't be written, or KWin didn't take the script.
    pub fn load(script: &str, dir: &std::path::Path) -> Result<Placement, String> {
        let file = dir.join(format!("{SCRIPT}-{}.js", std::process::id()));
        std::fs::write(&file, script).map_err(|why| format!("{}: {why}", file.display()))?;
        let placement = Placement { file };
        // A stage desk left loaded (one that crashed) goes first: KWin keeps one script a name.
        let _ = scripting("unloadScript", &[SCRIPT]);
        let path = placement.file.to_string_lossy().into_owned();
        scripting("loadScript", &[&path, SCRIPT])?;
        scripting("start", &[])?;
        // A panic ends the app without dropping this (the window's loop
        // aborts): the script goes then too.
        let file = placement.file.clone();
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let _ = scripting("unloadScript", &[SCRIPT]);
            let _ = std::fs::remove_file(&file);
            before(info);
        }));
        Ok(placement)
    }
}

impl Drop for Placement {
    fn drop(&mut self) {
        if let Err(why) = scripting("unloadScript", &[SCRIPT]) {
            eprintln!("studio: the stage desk's placement stayed loaded in KWin: {why}");
        }
        let _ = std::fs::remove_file(&self.file);
    }
}

/// `script` handed to KWin as `name` and run, then taken out again once a
/// window that was still opening has had its time.
///
/// # Errors
///
/// The file couldn't be written, or KWin didn't take the script.
pub(crate) fn run_once(name: &str, script: &str, dir: &std::path::Path) -> Result<(), String> {
    const OPENS_WITHIN: std::time::Duration = std::time::Duration::from_secs(5);
    let file = dir.join(format!("{name}-{}.js", std::process::id()));
    std::fs::write(&file, script).map_err(|why| format!("{}: {why}", file.display()))?;
    // One left from the window's last time goes first.
    let _ = scripting("unloadScript", &[name]);
    let ran = scripting("loadScript", &[&file.to_string_lossy(), name]).and_then(|()| scripting("start", &[]));
    if ran.is_ok() {
        std::thread::sleep(OPENS_WITHIN);
        let _ = scripting("unloadScript", &[name]);
    }
    let _ = std::fs::remove_file(&file);
    ran
}

/// KWin's scripting `method` called with `args` over the session bus.
fn scripting(method: &str, args: &[&str]) -> Result<(), String> {
    let output = Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            "org.kde.KWin",
            "--object-path",
            "/Scripting",
            "--method",
        ])
        .arg(format!("org.kde.kwin.Scripting.{method}"))
        .args(args)
        .output()
        .map_err(|why| format!("gdbus: {why}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!("KWin's {method}: {}", String::from_utf8_lossy(&output.stderr).trim()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::{CHART_OVER_THE_LYRICS, Holds, MIXER_BESIDE, OVER_THE_MIXER, holds, layout, wide_layout};
    use dock_model::dockspace::{Dockspace, Node, Share, Side};

    /// Every panel kind a layout holds, and where: `(kind, edge)`, the
    /// centre's edge `None`.
    fn kinds(space: &Dockspace) -> Vec<(String, Option<Side>)> {
        let mut out: Vec<(String, Option<Side>)> = Vec::new();
        let named = |id| {
            space
                .panels
                .iter()
                .find(|panel| panel.id == id)
                .map(|panel| panel.kind.0.clone())
                .expect("a panel of the layout")
        };
        if let Some(centre) = &space.center {
            out.extend(
                centre
                    .stacks()
                    .into_iter()
                    .flat_map(|stack| stack.tabs.clone())
                    .map(|id| (named(id), None)),
            );
        }
        for side in [Side::Top, Side::Bottom, Side::Left, Side::Right] {
            if let Some(root) = &space.edges.get(side).root {
                out.extend(
                    root.stacks()
                        .into_iter()
                        .flat_map(|stack| stack.tabs.clone())
                        .map(|id| (named(id), Some(side))),
                );
            }
        }
        out
    }

    fn shown(screenset: &str) -> Holds {
        holds(screenset).unwrap_or_else(|| panic!("{screenset} is a screenset this window shows"))
    }

    #[test]
    fn a_shows_desk_is_old_studios_stage_studio_chart_and_lighting() {
        let [middle, left, right] = desk("JT's Senior Recital", setlist::Kind::Show);
        assert_eq!(
            middle,
            StageWindow {
                title: "Studio — JT's Senior Recital".into(),
                screenset: SESSION,
                monitor: monitor::MIDDLE
            }
        );
        assert_eq!(
            left,
            StageWindow {
                title: "Chart — JT's Senior Recital".into(),
                screenset: CHART_AND_LYRICS,
                monitor: monitor::LEFT
            }
        );
        assert_eq!(
            right,
            StageWindow {
                title: "Lighting — JT's Senior Recital".into(),
                screenset: IGNITION,
                monitor: monitor::RIGHT
            }
        );
    }

    #[test]
    fn a_studio_projects_desk_has_no_lighting_its_right_window_is_the_mixer() {
        let [middle, left, right] = desk("Days to Praise", setlist::Kind::Studio);
        assert_eq!((middle.title.as_str(), middle.screenset), ("Studio — Days to Praise", SCORE));
        assert_eq!((left.title.as_str(), left.screenset), ("Chart — Days to Praise", CHART_AND_LYRICS));
        assert_eq!(
            (right.title.as_str(), right.screenset, right.monitor),
            ("Mixer — Days to Praise", MIXER_ALONE, monitor::RIGHT)
        );
        let mixer = layout(shown(MIXER_ALONE));
        assert_eq!(kinds(&mixer), vec![("mixer".to_owned(), None)], "the mixer alone");
        let score = layout(shown(SCORE));
        assert_eq!(
            kinds(&score),
            vec![
                ("arrangement".to_owned(), None),
                ("transport".to_owned(), Some(Side::Top)),
                ("midi editor".to_owned(), Some(Side::Bottom)),
                ("fx-row".to_owned(), Some(Side::Bottom)),
                ("mixer".to_owned(), Some(Side::Bottom)),
                ("browser".to_owned(), Some(Side::Left)),
                ("inspector".to_owned(), Some(Side::Left)),
            ],
            "the progress bar over the arrangement alone, its groups shut under and beside it"
        );
    }

    #[test]
    fn every_window_of_either_desk_shows_a_screenset_this_window_has() {
        for kind in [setlist::Kind::Show, setlist::Kind::Studio] {
            for window in desk("Set", kind) {
                let _ = shown(window.screenset);
                assert!(
                    crate::studio::starting_workspace()
                        .screensets()
                        .iter()
                        .any(|set| set.name == window.screenset),
                    "{} is in the workspace",
                    window.screenset
                );
            }
        }
    }

    #[test]
    fn the_chart_window_is_the_chart_over_the_lyrics_at_two_thirds() {
        let holds = shown(CHART_AND_LYRICS);
        assert!(!holds.transport, "no progress bar on the music stand");
        assert_eq!((holds.centre, holds.under), ("chart", Some(("lyrics", 0.67))));
        assert_eq!(CHART_OVER_THE_LYRICS, 0.67);
        let space = layout(holds);
        assert_eq!(kinds(&space), vec![("chart".to_owned(), None), ("lyrics".to_owned(), None)]);
        let Some(Node::Split { share, .. }) = &space.center else {
            panic!("the chart and the lyrics split the centre: {:?}", space.center)
        };
        assert_eq!(*share, Share::Ratio(0.67), "the chart takes 0.67 of the height");
        assert_eq!(kinds(&wide_layout(holds)), kinds(&space), "the same on any display");
    }

    #[test]
    fn the_studio_window_opens_on_the_arrangement_alone_the_mixer_shut() {
        // The arrangement first, the mixer shut and the progress bar hidden
        // (the owner, 2026-12-15); X brings the mixer in, under it on a
        // desk, beside it on a wide display (`tests/layout.rs`).
        let holds = shown(SESSION);
        assert_eq!((holds.centre, holds.under), ("arrangement", None));
        assert_eq!(OVER_THE_MIXER, 0.62, "where the mixer comes under");
        assert_eq!(MIXER_BESIDE, 1070.0, "how wide it comes beside");
        let wide = wide_layout(holds);
        assert!(
            !matches!(wide.center, Some(Node::Split { .. })),
            "the arrangement alone: {:?}",
            wide.center
        );
        // The middle monitor, 5120×1440, is wide; the right one, 2560×1440, isn't.
        assert_eq!(
            dock_model::screenset::FormClass::desk_window(5120.0, 1440.0),
            dock_model::screenset::FormClass::Wide
        );
        assert_eq!(
            dock_model::screenset::FormClass::desk_window(2560.0, 1440.0),
            dock_model::screenset::FormClass::Desk
        );
    }

    #[test]
    fn the_lighting_window_is_ignition() {
        let holds = shown(IGNITION);
        assert!(holds.centre.ends_with("stage"), "Ignition's visualizer: {}", holds.centre);
        assert!(holds.beside.is_some_and(|(kind, _)| kind == "cue editor"), "the cues on its right");
    }

    #[test]
    fn the_script_places_each_window_of_this_process_by_its_title() {
        let windows = desk("JT's \"Senior\" Recital", setlist::Kind::Show);
        let script = kwin_script(&windows, 4242);
        assert!(script.contains("const PID = 4242;"));
        assert!(script.contains(r#"    "Studio — JT's \"Senior\" Recital": "DP-4","#), "{script}");
        assert!(script.contains(r#"    "Chart — JT's \"Senior\" Recital": "DP-5","#));
        assert!(script.contains(r#"    "Lighting — JT's \"Senior\" Recital": "DP-3","#));
        assert!(
            script.contains("workspace.sendClientToScreen(window, screen);\n    window.fullScreen = true;"),
            "sent, then full-screen"
        );
        assert!(!script.contains("frameGeometry"), "KWin 6 refuses a Rect for a RectF");
        assert!(script.contains("window.pid !== PID"), "nobody else's windows");
    }

    #[test]
    fn kde_is_named_in_the_current_desktop() {
        assert!(on_kde(Some("KDE")));
        assert!(on_kde(Some("ubuntu:KDE")));
        assert!(!on_kde(Some("niri")));
        assert!(!on_kde(None));
    }
}
