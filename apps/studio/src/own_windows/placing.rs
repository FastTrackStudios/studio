//! Putting a window on the display and desktop it was on, where the program
//! can't itself: Wayland lets no window say where it goes, so niri is asked
//! through its own command (`niri msg`), and KWin is handed a script.
//! Elsewhere the window opens at its place by itself, or where the desktop
//! puts it. What is asked is worked out here ([`niri`], [`kwin`]) and run by
//! [`Desktop::place`], on a thread of its own: a window opens meanwhile.

use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use dock_model::own_window::WindowPlace;
use serde_json::Value;

/// How often, and how many times, a window that's opening is looked for.
const LOOKS: (Duration, usize) = (Duration::from_millis(100), 50);

/// How often niri is asked where a window is.
const WATCHED_EVERY: Duration = Duration::from_secs(5);

/// What places windows here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Desktop {
    Niri,
    Kde,
    /// The window asks for its place as it opens.
    Itself,
}

impl Desktop {
    /// From the environment the program runs in.
    #[must_use]
    pub fn of(env: &dyn Fn(&str) -> Option<String>) -> Desktop {
        if env("NIRI_SOCKET").is_some() {
            Desktop::Niri
        } else if env("WAYLAND_DISPLAY").is_some() && crate::stage::on_kde(env("XDG_CURRENT_DESKTOP").as_deref()) {
            Desktop::Kde
        } else {
            Desktop::Itself
        }
    }

    /// Put this process's window titled `title` at `place`, once it's there.
    pub fn place(self, title: String, place: WindowPlace) {
        if self == Desktop::Itself {
            return;
        }
        let run = move || {
            let placed = match self {
                Desktop::Niri => place_on_niri(&title, &place),
                Desktop::Kde => {
                    let dir = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, Into::into);
                    crate::stage::run_once(
                        &format!("studio-window-{}", title.to_lowercase()),
                        &kwin(&title, std::process::id(), &place),
                        &dir,
                    )
                }
                Desktop::Itself => Ok(()),
            };
            if let Err(why) = placed {
                tracing::warn!(%why, "a panel's window is where the desktop put it");
            }
        };
        if let Err(why) = std::thread::Builder::new().name("window-place".into()).spawn(run) {
            tracing::warn!(%why, "a panel's window is where the desktop put it");
        }
    }

    /// Where this process's window titled `title` stands, kept up to date by
    /// asking niri on a thread of its own; none where the window knows as
    /// much itself.
    #[must_use]
    pub fn watch(self, title: String) -> Option<Watched> {
        if self != Desktop::Niri {
            return None;
        }
        let place = Arc::new(Mutex::new(None));
        let told = Arc::downgrade(&place);
        let run = move || {
            // Until the window that asked is gone.
            while let Some(place) = told.upgrade() {
                if let Some(found) = found(&title) {
                    *place.lock().unwrap_or_else(PoisonError::into_inner) = Some(found);
                }
                drop(place);
                std::thread::sleep(WATCHED_EVERY);
            }
        };
        if let Err(why) = std::thread::Builder::new().name("window-watch".into()).spawn(run) {
            tracing::warn!(%why, "where a panel's window is isn't followed");
        }
        Some(Watched(place))
    }
}

/// Where a window stands, as niri last said ([`Desktop::watch`]).
pub struct Watched(Arc<Mutex<Option<WindowPlace>>>);

impl Watched {
    /// None until it was asked and had the window.
    #[must_use]
    pub fn place(&self) -> Option<WindowPlace> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

fn found(title: &str) -> Option<WindowPlace> {
    let windows = niri_says("windows").ok()?;
    place_of(window_of(&windows, title, std::process::id())?, &niri_says("workspaces").ok()?)
}

fn place_on_niri(title: &str, place: &WindowPlace) -> Result<(), String> {
    let (every, times) = LOOKS;
    let id = (0..times)
        .find_map(|_| {
            let windows = niri_says("windows").ok()?;
            let id = window_of(&windows, title, std::process::id()).and_then(|window| window["id"].as_u64());
            if id.is_none() {
                std::thread::sleep(every);
            }
            id
        })
        .ok_or("niri never had the window")?;
    for asked in niri(id, place) {
        let done = Command::new("niri")
            .args(["msg", "action"])
            .args(&asked)
            .output()
            .map_err(|why| why.to_string())?;
        if !done.status.success() {
            return Err(format!("niri's {}: {}", asked[0], String::from_utf8_lossy(&done.stderr).trim()));
        }
    }
    Ok(())
}

fn niri_says(what: &str) -> Result<Value, String> {
    let said = Command::new("niri")
        .args(["msg", "-j", what])
        .output()
        .map_err(|why| why.to_string())?;
    serde_json::from_slice(&said.stdout).map_err(|why| why.to_string())
}

/// Process `pid`'s window titled `title`, of niri's `windows`.
fn window_of<'a>(windows: &'a Value, title: &str, pid: u32) -> Option<&'a Value> {
    windows
        .as_array()?
        .iter()
        .find(|window| window["title"].as_str() == Some(title) && window["pid"].as_u64() == Some(u64::from(pid)))
}

/// Where niri has `window`, of its `workspaces`. A desktop with no name of
/// its own goes by its number on its display.
fn place_of(window: &Value, workspaces: &Value) -> Option<WindowPlace> {
    let on = window["workspace_id"].as_u64()?;
    let workspace = workspaces.as_array()?.iter().find(|each| each["id"].as_u64() == Some(on))?;
    let pair = |value: &Value| Some((value[0].as_f64()? as f32, value[1].as_f64()? as f32));
    Some(WindowPlace {
        display: workspace["output"].as_str()?.to_owned(),
        desktop: workspace["name"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| workspace["idx"].as_u64().map(|number| number.to_string())),
        tiled: !window["is_floating"].as_bool()?,
        at: pair(&window["layout"]["tile_pos_in_workspace_view"]),
        size: pair(&window["layout"]["window_size"])?,
    })
}

/// What puts niri's window `id` at `place`: its display first (a desktop's
/// number is its display's), then its desktop, then how it sits there.
fn niri(id: u64, place: &WindowPlace) -> Vec<Vec<String>> {
    let id = id.to_string();
    let words = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>();
    let mut asked = vec![words(&["move-window-to-monitor", "--id", &id, &place.display])];
    if let Some(desktop) = &place.desktop {
        asked.push(words(&[
            "move-window-to-workspace",
            "--window-id",
            &id,
            "--focus",
            "false",
            desktop,
        ]));
    }
    let (width, height) = (place.size.0.round().to_string(), place.size.1.round().to_string());
    if place.tiled {
        asked.push(words(&["move-window-to-tiling", "--id", &id]));
    } else {
        asked.push(words(&["move-window-to-floating", "--id", &id]));
    }
    asked.push(words(&["set-window-width", "--id", &id, &width]));
    asked.push(words(&["set-window-height", "--id", &id, &height]));
    if let Some((x, y)) = place.at.filter(|_| !place.tiled) {
        let (x, y) = (format!("--x={}", x.round()), format!("--y={}", y.round()));
        asked.push(words(&["move-floating-window", "--id", &id, &x, &y]));
    }
    asked
}

/// The KWin script that puts process `pid`'s window titled `title` at
/// `place`, now or as it opens.
fn kwin(title: &str, pid: u32, place: &WindowPlace) -> String {
    let quoted = |text: &str| Value::from(text).to_string();
    let corner = place.at.map_or_else(|| "null".to_owned(), |(x, y)| format!("[{x}, {y}]"));
    let desktop = place.desktop.as_deref().map_or_else(|| "null".to_owned(), quoted);
    format!(
        r#"const TITLE = {title}, PID = {pid}, OUTPUT = {output}, DESKTOP = {desktop}, AT = {corner}, SIZE = [{width}, {height}];
function place(window) {{
    if (window.caption !== TITLE || window.pid !== PID) {{
        return false;
    }}
    const screen = workspace.screens.find((s) => s.name === OUTPUT);
    if (!screen) {{
        return true;
    }}
    workspace.sendClientToScreen(window, screen);
    const desktop = workspace.desktops.find((d) => d.name === DESKTOP);
    if (desktop) {{
        window.desktops = [desktop];
    }}
    const room = screen.geometry, now = window.frameGeometry;
    window.frameGeometry = {{
        x: AT ? room.x + AT[0] : now.x,
        y: AT ? room.y + AT[1] : now.y,
        width: SIZE[0],
        height: SIZE[1],
    }};
    return true;
}}
if (!workspace.windowList().some(place)) {{
    workspace.windowAdded.connect((window) => {{
        place(window);
        window.captionChanged.connect(() => place(window));
    }});
}}
"#,
        title = quoted(title),
        output = quoted(&place.display),
        width = place.size.0,
        height = place.size.1,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn right() -> WindowPlace {
        WindowPlace {
            display: "DP-3".into(),
            desktop: Some("music-right".into()),
            tiled: false,
            at: Some((-20.4, 40.0)),
            size: (900.0, 600.0),
        }
    }

    #[test]
    fn who_places_windows_is_read_from_the_environment() {
        let of = |set: &[(&str, &str)]| Desktop::of(&|name| set.iter().find(|(each, _)| *each == name).map(|(_, to)| (*to).to_owned()));
        assert_eq!(of(&[("NIRI_SOCKET", "/run/niri"), ("WAYLAND_DISPLAY", "w")]), Desktop::Niri);
        assert_eq!(of(&[("WAYLAND_DISPLAY", "w"), ("XDG_CURRENT_DESKTOP", "KDE")]), Desktop::Kde);
        assert_eq!(
            of(&[("XDG_CURRENT_DESKTOP", "KDE")]),
            Desktop::Itself,
            "on X11 a window says where it goes"
        );
        assert_eq!(of(&[]), Desktop::Itself);
    }

    #[test]
    fn niri_is_asked_for_the_display_then_the_desktop_then_the_place_on_it() {
        let asked = niri(7, &right());
        let said: Vec<String> = asked.iter().map(|words| words.join(" ")).collect();
        assert_eq!(
            said,
            [
                "move-window-to-monitor --id 7 DP-3",
                "move-window-to-workspace --window-id 7 --focus false music-right",
                "move-window-to-floating --id 7",
                "set-window-width --id 7 900",
                "set-window-height --id 7 600",
                "move-floating-window --id 7 --x=-20 --y=40",
            ]
        );
        let tiled = niri(7, &WindowPlace { tiled: true, ..right() });
        assert!(tiled.iter().any(|words| words[0] == "move-window-to-tiling"));
        assert!(tiled.iter().all(|words| words[0] != "move-floating-window"), "niri lays it out");
    }

    #[test]
    fn a_window_is_found_where_niri_says_it_is() {
        let windows = json!([
            {"id": 1, "title": "Mixer", "pid": 4, "workspace_id": 9},
            {"id": 2, "title": "Mixer", "pid": 5, "workspace_id": 3, "is_floating": true,
             "layout": {"tile_pos_in_workspace_view": [12.0, 34.0], "window_size": [900, 600]}},
        ]);
        let workspaces = json!([{"id": 3, "idx": 2, "name": null, "output": "DP-3"}]);
        let mine = window_of(&windows, "Mixer", 5).expect("this process's");
        assert_eq!(mine["id"], 2, "another program's of the same title isn't");
        let place = place_of(mine, &workspaces).expect("it's on a desktop");
        assert_eq!(
            place,
            WindowPlace {
                desktop: Some("2".into()),
                at: Some((12.0, 34.0)),
                ..right()
            }
        );
        assert_eq!(place_of(&windows[0], &workspaces), None, "its desktop has gone");
    }

    #[test]
    fn kwin_is_told_the_window_by_title_and_process() {
        let script = kwin("Mixer \"loud\"", 5, &right());
        assert!(script.contains(r#"TITLE = "Mixer \"loud\"", PID = 5, OUTPUT = "DP-3""#), "{script}");
        assert!(script.contains("AT = [-20.4, 40], SIZE = [900, 600]"), "{script}");
        assert!(
            kwin(
                "Mixer",
                5,
                &WindowPlace {
                    at: None,
                    desktop: None,
                    ..right()
                }
            )
            .contains("DESKTOP = null, AT = null")
        );
    }
}
