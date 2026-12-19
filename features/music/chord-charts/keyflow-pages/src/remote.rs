//! What an agent sends the window (`keyflow do …`, the control socket):
//! one line, the same actions as the buttons and keys.
//!
//! ```text
//! do <action>              an action by its name (`note.quarter`, `panel.inspector`)
//! key <name> [ctrl] [alt] [shift]
//!                          a key, as the window takes it (`ArrowRight`, `n`, `?`)
//! actions                  every action: name, key, label
//! select <bar> [<beat>]    a bar (or a beat of it) selected on the chart
//! state                    the space, the input mode, the selection, the status
//! text                     the chart's text
//! ```

use dioxus::prelude::ReadableExt;

use crate::actions::Action;
use crate::state::Keyflow;

/// A command read from its line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Do(String),
    Key { name: String, ctrl: bool, alt: bool, shift: bool },
    Actions,
    Select { bar: u32, beat: Option<u32> },
    State,
    Text,
}

impl Command {
    /// `line` read.
    ///
    /// # Errors
    ///
    /// It isn't a command, said as the reply.
    pub fn read(line: &str) -> Result<Command, String> {
        let mut words = line.split_whitespace();
        match words.next() {
            Some("do") => words
                .next()
                .map(|name| Command::Do(name.to_owned()))
                .ok_or_else(|| "do what? (`actions` lists them)".to_owned()),
            Some("key") => {
                let name = words.next().ok_or("key what?")?.to_owned();
                let held: Vec<&str> = words.collect();
                Ok(Command::Key {
                    name,
                    ctrl: held.contains(&"ctrl"),
                    alt: held.contains(&"alt"),
                    shift: held.contains(&"shift"),
                })
            }
            Some("actions") => Ok(Command::Actions),
            Some("select") => {
                let bar = words.next().and_then(|w| w.parse().ok()).ok_or("select which bar?")?;
                Ok(Command::Select { bar, beat: words.next().and_then(|w| w.parse().ok()) })
            }
            Some("state") => Ok(Command::State),
            Some("text") => Ok(Command::Text),
            Some(other) => Err(format!("no command {other}: do, key, select, actions, state, text")),
            None => Err("an empty line".to_owned()),
        }
    }
}

/// Every action as `actions` lists it: one a line.
#[must_use]
pub fn listed() -> String {
    Action::all()
        .into_iter()
        .map(|action| format!("{}\t{}\t{}", action.id(), action.key(), action.label()))
        .collect::<Vec<_>>()
        .join("\n")
}

impl Keyflow {
    /// `line` run on the window; the reply.
    pub fn command(self, line: &str) -> Result<String, String> {
        match Command::read(line)? {
            Command::Do(name) => {
                let action = Action::named(&name).ok_or_else(|| format!("no action {name} (`actions` lists them)"))?;
                self.run(action);
                self.said.peek().clone().map_or(Ok("ok".to_owned()), Err)
            }
            Command::Key { name, ctrl, alt, shift } => {
                if self.press(&name, ctrl, alt, shift) {
                    self.said.peek().clone().map_or(Ok("ok".to_owned()), Err)
                } else {
                    Err(format!("{name} does nothing here"))
                }
            }
            Command::Actions => Ok(listed()),
            Command::Select { bar, beat } => {
                use notation_view::gesture::Selected;
                let selected = beat.map_or(Selected::Bar(bar), |beat| Selected::Beat { bar, beat });
                self.keys().select(selected).map(|()| "ok".to_owned())
            }
            Command::State => {
                let page = self.page.peek().clone();
                Ok(format!(
                    "space {}\nmode {:?}\nselected {:?}\nhovered {:?}\nstatus {}\nrevision {}",
                    self.space().id(),
                    page.input.mode,
                    page.selected,
                    page.hovered,
                    page.status,
                    self.chart.peek().revision
                ))
            }
            Command::Text => Ok(self.chart.peek().text.clone()),
        }
    }
}
