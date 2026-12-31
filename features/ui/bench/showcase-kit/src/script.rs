//! A showcase script: who is in the session, and a list of timed steps,
//! each one thing a person does. Read from Styx.
//!
//! ```styx
//! name everything
//! seconds 15
//! clients ({name Cody, theme studio, screenset Edit})
//! steps (
//!     {at 0.2, who Cody, group tracks, does key, key "ctrl+t", says "a new track"}
//!     {at 1.0, who Cody, group mixer, does drag, on "the fader of track Drums", by "0 -40"}
//!     {at 2.0, who Cody, group tempo, does action, name "tempo.add_point", args "{\"seconds\": 4.0, \"bpm\": 140}"}
//! )
//! ```
//!
//! `does` is one of: `click`, `double_click`, `drag` (from `on` to `to`, or
//! by `by` pixels "dx dy"), `wheel` (on `on`, `by` lines), `key` (`key`,
//! with modifiers as "ctrl+shift+z"), `type` (`text`, a key per
//! character), `screenset` (`name`: through its number key), `panel`
//! (`name`, `open` or `close`), `action` (`name`, `args` as JSON: the named
//! action behind the UI's back, shown with a badge and counted), `wait`.

use facet::Facet;

/// One client: a person, a window, a look.
#[derive(Debug, Clone, PartialEq, Facet)]
pub struct Client {
    pub name: String,
    /// The theme by name (`studio`, `ableton`, `pro-tools`, …).
    pub theme: String,
    /// The screenset the window opens on.
    pub screenset: String,
    /// The window's size, pixels (a phone's `390` by `844`); unsaid, the
    /// room's own.
    #[facet(default)]
    pub width: Option<u32>,
    #[facet(default)]
    pub height: Option<u32>,
    /// Whether they lead the session.
    #[facet(default)]
    pub leads: Option<bool>,
    /// They come once a step has their `line` up.
    #[facet(default)]
    pub late: Option<bool>,
}

impl Client {
    /// `name` in `theme` on `screenset`, in a window of the room's size.
    pub fn new(name: &str, theme: &str, screenset: &str) -> Client {
        Client {
            name: name.into(),
            theme: theme.into(),
            screenset: screenset.into(),
            width: None,
            height: None,
            leads: None,
            late: None,
        }
    }
}

/// One step, as written.
#[derive(Debug, Clone, PartialEq, Facet)]
pub struct Step {
    /// When it starts, seconds from the start.
    pub at: f64,
    /// Which client does it (the first when left out).
    pub who: Option<String>,
    /// The named group it belongs to: one small clip per group (`--steps`).
    pub group: Option<String>,
    pub does: String,
    /// What it's done on, by name ("the fader of track Drums").
    pub on: Option<String>,
    /// Where a drag ends, by name.
    pub to: Option<String>,
    /// A drag's or a wheel's amount: "dx dy" pixels, or lines.
    pub by: Option<String>,
    pub key: Option<String>,
    pub text: Option<String>,
    pub name: Option<String>,
    /// An action's arguments, as JSON.
    pub args: Option<String>,
    /// How long a gesture takes, seconds (a drag's default: 0.4).
    pub lasts: Option<f64>,
    /// What the caption says while it happens.
    pub says: Option<String>,
    /// Modifiers held through the gesture: "ctrl", "ctrl+shift", "alt".
    pub hold: Option<String>,
    /// Modifiers held from halfway through a drag on ("ctrl+alt": alt pressed while dragging).
    pub then_hold: Option<String>,
    /// The step may change nothing (a wait for others, a look).
    pub quiet: Option<bool>,
    /// The window must refuse it (a guest's fader): refused, it did what
    /// it's there to show; taken, it failed.
    #[facet(default)]
    pub refused: Option<bool>,
    /// When the UI can't do it yet: this named action instead, with
    /// `or_args` (JSON), shown with the badge and counted as via action.
    pub or_action: Option<String>,
    pub or_args: Option<String>,
}

/// A script, as written.
#[derive(Debug, Clone, PartialEq, Facet)]
pub struct Script {
    pub name: String,
    /// How long the clip runs.
    pub seconds: f64,
    /// The fixture or template every client opens ("golden", "empty", "song").
    pub opens: Option<String>,
    pub clients: Vec<Client>,
    pub steps: Vec<Step>,
}

/// What a step does, checked.
#[derive(Debug, Clone, PartialEq)]
pub enum Does {
    Click {
        on: String,
        double: bool,
    },
    Drag {
        on: String,
        to: Target,
    },
    Wheel {
        on: String,
        lines: f64,
    },
    Key {
        chord: String,
    },
    Type {
        text: String,
    },
    Screenset {
        name: String,
    },
    Panel {
        name: String,
        open: bool,
    },
    /// The named action, not through the UI: badged and counted.
    Action {
        name: String,
        args: String,
    },
    /// A theme pack's file written while the windows run (`name`: its path
    /// in the themes folder; `text`: what it holds, empty to take it
    /// away): live reload, filmed. Every file a run writes is taken away
    /// when it ends.
    Edit {
        file: String,
        text: String,
    },
    /// Their line to the others goes, or is there again (`name`: down or
    /// up): not a person's doing, so it's no gesture and changes nothing by
    /// itself.
    Line {
        up: bool,
    },
    Wait,
}

/// Where a drag ends.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Named(String),
    By(f32, f32),
}

/// A step ready to run.
#[derive(Debug, Clone, PartialEq)]
pub struct Planned {
    pub index: usize,
    pub at: f64,
    pub lasts: f64,
    pub client: usize,
    pub group: String,
    pub does: Does,
    pub says: String,
    pub hold: String,
    pub then_hold: Option<String>,
    /// It must change the document, the person's presence or the window's view.
    pub must_change: bool,
    /// The window must refuse it.
    pub refused: bool,
    /// The named action (and its JSON arguments) run when the UI fails.
    pub fallback: Option<(String, String)>,
}

impl Planned {
    pub fn via_action(&self) -> bool {
        matches!(self.does, Does::Action { .. })
    }
}

/// Why a script can't be run.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ScriptError {
    #[error("the script doesn't read: {0}")]
    Read(String),
    #[error("step {step}: {why}")]
    Step { step: usize, why: String },
}

impl Script {
    pub fn parse(text: &str) -> Result<Script, ScriptError> {
        facet_styx::from_str(text).map_err(|why| ScriptError::Read(why.to_string()))
    }

    /// Every step, checked and in time order.
    pub fn plan(&self) -> Result<Vec<Planned>, ScriptError> {
        let mut planned = Vec::with_capacity(self.steps.len());
        for (index, step) in self.steps.iter().enumerate() {
            let bad = |why: &str| ScriptError::Step {
                step: index + 1,
                why: why.to_owned(),
            };
            let need = |field: &Option<String>, what: &str| field.clone().ok_or_else(|| bad(&format!("`{}` needs `{what}`", step.does)));
            let client = match &step.who {
                None => 0,
                Some(who) => self
                    .clients
                    .iter()
                    .position(|c| c.name.eq_ignore_ascii_case(who))
                    .ok_or_else(|| bad(&format!("no client named {who}")))?,
            };
            let does = match step.does.as_str() {
                "click" | "double_click" => Does::Click {
                    on: need(&step.on, "on")?,
                    double: step.does == "double_click",
                },
                "drag" => {
                    let to = match (&step.to, &step.by) {
                        (Some(to), _) => Target::Named(to.clone()),
                        (None, Some(by)) => {
                            let mut parts = by.split_whitespace().map(str::parse::<f32>);
                            match (parts.next(), parts.next()) {
                                (Some(Ok(dx)), Some(Ok(dy))) => Target::By(dx, dy),
                                _ => return Err(bad("`by` is \"dx dy\" in pixels")),
                            }
                        }
                        (None, None) => return Err(bad("a drag needs `to` or `by`")),
                    };
                    Does::Drag {
                        on: need(&step.on, "on")?,
                        to,
                    }
                }
                "wheel" => Does::Wheel {
                    on: need(&step.on, "on")?,
                    lines: need(&step.by, "by")?.trim().parse().map_err(|_| bad("`by` is a number of lines"))?,
                },
                "key" => Does::Key {
                    chord: need(&step.key, "key")?,
                },
                "type" => Does::Type {
                    text: need(&step.text, "text")?,
                },
                "screenset" => Does::Screenset {
                    name: need(&step.name, "name")?,
                },
                "open" | "close" => Does::Panel {
                    name: need(&step.name, "name")?,
                    open: step.does == "open",
                },
                "action" => Does::Action {
                    name: need(&step.name, "name")?,
                    args: step.args.clone().unwrap_or_else(|| "{}".into()),
                },
                "wait" => Does::Wait,
                "line" => Does::Line {
                    up: match step.name.as_deref() {
                        Some("up") => true,
                        Some("down") => false,
                        _ => return Err(bad("`line` needs `name`: up or down")),
                    },
                },
                "edit" => Does::Edit {
                    file: need(&step.name, "name")?,
                    text: step.text.clone().unwrap_or_default(),
                },
                other => return Err(bad(&format!("`does {other}` isn't something a person does here"))),
            };
            let lasts = step.lasts.unwrap_or(match does {
                Does::Drag { .. } => 0.4,
                Does::Type { .. } => 0.3,
                _ => 0.0,
            });
            let says = step.says.clone().unwrap_or_else(|| describe(&does));
            // An edit changes the look, not the document, the presence or the view.
            let must_change = !matches!(does, Does::Wait | Does::Line { .. } | Does::Action { .. } | Does::Edit { .. })
                && step.quiet != Some(true)
                && step.refused != Some(true);
            planned.push(Planned {
                fallback: step
                    .or_action
                    .clone()
                    .map(|name| (name, step.or_args.clone().unwrap_or_else(|| "{}".into()))),
                hold: step.hold.clone().unwrap_or_default(),
                then_hold: step.then_hold.clone(),
                must_change,
                refused: step.refused == Some(true),
                index: index + 1,
                at: step.at,
                lasts,
                client,
                group: step.group.clone().unwrap_or_else(|| "everything".into()),
                does,
                says,
            });
        }
        planned.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.index.cmp(&b.index)));
        Ok(planned)
    }
}

/// A step in words, for a caption and a report.
pub fn describe(does: &Does) -> String {
    match does {
        Does::Click { on, double: false } => format!("click {on}"),
        Does::Click { on, double: true } => format!("double-click {on}"),
        Does::Drag { on, to: Target::Named(to) } => format!("drag {on} to {to}"),
        Does::Drag {
            on,
            to: Target::By(dx, dy),
        } => format!("drag {on} by {dx},{dy}"),
        Does::Wheel { on, lines } => format!("wheel {lines} on {on}"),
        Does::Key { chord } => format!("key {chord}"),
        Does::Type { text } => format!("type \"{text}\""),
        Does::Screenset { name } => format!("screenset {name}"),
        Does::Panel { name, open: true } => format!("open the {name}"),
        Does::Panel { name, open: false } => format!("close the {name}"),
        Does::Action { name, .. } => format!("{name} (via action)"),
        Does::Wait => "wait".into(),
        Does::Line { up: true } => "the line is there".into(),
        Does::Line { up: false } => "the line goes".into(),
        Does::Edit { file, .. } => format!("edit {file}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCRIPT: &str = r#"
name small
seconds 2
clients (
    {name Cody, theme studio, screenset Edit}
    {name Ana, theme ableton, screenset Session}
)
steps (
    {at 1.0, who Ana, does drag, on "the fader of track Drums", by "0 -40", group mixer}
    {at 0.5, does key, key "ctrl+t"}
    {at 0.7, does action, name "song_key.change_song_key", args "{}"}
)
"#;

    #[test]
    fn a_script_reads_and_plans_in_time_order() {
        let script = Script::parse(SCRIPT).expect("it reads");
        assert_eq!(script.clients.len(), 2);
        let plan = script.plan().expect("it plans");
        assert_eq!(plan.iter().map(|p| p.index).collect::<Vec<_>>(), [2, 3, 1]);
        assert_eq!(plan[2].client, 1);
        assert_eq!(
            plan[2].does,
            Does::Drag {
                on: "the fader of track Drums".into(),
                to: Target::By(0.0, -40.0)
            }
        );
        assert_eq!(plan[2].lasts, 0.4);
        assert!(plan[1].via_action());
        assert_eq!(plan[0].group, "everything");
    }

    #[test]
    fn a_step_missing_what_it_needs_is_refused_by_number() {
        let script =
            Script::parse("name x\nseconds 1\nclients ({name A, theme studio, screenset Edit})\nsteps ({at 0, does drag, on \"x\"})")
                .unwrap();
        assert_eq!(
            script.plan(),
            Err(ScriptError::Step {
                step: 1,
                why: "a drag needs `to` or `by`".into()
            })
        );
        let script =
            Script::parse("name x\nseconds 1\nclients ({name A, theme studio, screenset Edit})\nsteps ({at 0, who Bo, does wait})")
                .unwrap();
        assert!(matches!(script.plan(), Err(ScriptError::Step { step: 1, .. })));
    }
}
