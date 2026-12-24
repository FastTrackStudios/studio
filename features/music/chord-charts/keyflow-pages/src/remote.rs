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
    Key {
        name: String,
        ctrl: bool,
        alt: bool,
        shift: bool,
    },
    Actions,
    Select {
        bar: u32,
        beat: Option<u32>,
    },
    /// Bars `from` to `to` (`select 9-12`).
    SelectBars {
        from: u32,
        to: u32,
    },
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
                let first = words.next().ok_or("select which bar?")?;
                if let Some((from, to)) = first.split_once('-') {
                    let bar = |w: &str| w.parse().map_err(|_| format!("`{w}` isn't a bar"));
                    return Ok(Command::SelectBars {
                        from: bar(from)?,
                        to: bar(to)?,
                    });
                }
                let bar = first.parse().map_err(|_| "select which bar?")?;
                Ok(Command::Select {
                    bar,
                    beat: words.next().and_then(|w| w.parse().ok()),
                })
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
    /// What the last action came to: refused (what it said), or done
    /// (`ok`, and what's worth saying about it).
    fn reply(self) -> Result<String, String> {
        match (self.said.peek().clone(), self.note.peek().clone()) {
            (Some(refused), _) => Err(refused),
            (None, Some(note)) => Ok(format!("ok: {note}")),
            (None, None) => Ok("ok".to_owned()),
        }
    }

    /// `line` run on the window; the reply.
    pub fn command(self, line: &str) -> Result<String, String> {
        // Run in the window's scope, which owns the signals read and
        // written: from the app's root they'd be used outside their owner.
        dioxus::core::Runtime::current().in_scope(self.scope, || self.run_command(line))
    }

    fn run_command(self, line: &str) -> Result<String, String> {
        match Command::read(line)? {
            Command::Do(name) => {
                let action = Action::named(&name).ok_or_else(|| format!("no action {name} (`actions` lists them)"))?;
                // No one is there to be asked for its name.
                if action == Action::NewChart {
                    self.new_chart(crate::naming::UNNAMED)?;
                } else {
                    self.run(action);
                }
                self.reply()
            }
            Command::Key { name, ctrl, alt, shift } => {
                if self.press(&name, ctrl, alt, shift) {
                    self.reply()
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
            Command::SelectBars { from, to } => self
                .keys()
                .select(notation_view::gesture::Selected::Bars { from, to })
                .map(|()| "ok".to_owned()),
            Command::State => {
                let page = self.page.peek().clone();
                // Everyone else on the chart: where each is.
                let others: String = self
                    .others
                    .peek()
                    .iter()
                    .map(|other| {
                        format!(
                            "\nsomeone {}: {:?}, caret {:?}",
                            other.name, other.chart.selected, other.chart.caret
                        )
                    })
                    .collect();
                Ok(format!(
                    "space {}\nmode {:?}\nselected {:?}\nhovered {:?}\nstatus {}\nrevision {}\nplayhead {:.2} {:?}{others}",
                    self.space().id(),
                    page.input.mode,
                    page.selected,
                    page.hovered,
                    page.status,
                    self.chart.peek().revision,
                    // Seconds, -1 stopped; whose it is.
                    *self.playhead.peek(),
                    *self.follows.peek(),
                ))
            }
            Command::Text => Ok(self.chart.peek().text.clone()),
        }
    }
}
