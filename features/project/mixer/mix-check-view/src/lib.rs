//! **Mix Check**: what in the mix is silent, doubled, left over or wrongly
//! routed, the worst first, each with why it's listed. A finding's tracks are
//! gone to, it's marked as intended and stays quiet, or, where one press puts
//! it right without guessing, that press is there. Nothing is changed but by
//! a press.
//!
//! What was found, and what the presses do, are its host's.

use std::rc::Rc;

use dioxus::prelude::*;
use mix_checking::{Finding, Kind, Report};
use render::Span;
use track::TrackId;
use window_parts::{Button, Choices, ListHead, Parts, Tone, matches};

const STYLE: &str = include_str!("mix_check.css");

/// The longest stretch listened to at once, seconds.
pub const LONGEST: f64 = 120.0;

/// What the engine last said.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Said {
    /// What's found in the song as it is.
    pub report: Option<Rc<Report>>,
    /// What only listening finds, and the stretch it was found in.
    pub heard: Option<(Span, Rc<Vec<Finding>>)>,
    /// The stretch being listened to.
    pub listening: Option<Span>,
    /// Why it couldn't.
    pub refused: Option<String>,
}

impl Said {
    /// `report` in, which listened to `span` when it's one that did. What was
    /// heard before is kept until the next listening.
    pub fn take(&mut self, span: Option<Span>, report: Report) {
        if let Some(span) = span {
            let heard = report.findings.iter().filter(|one| is_heard(one.kind)).cloned().collect();
            self.heard = Some((span, Rc::new(heard)));
            self.listening = None;
        }
        self.refused = None;
        self.report = Some(Rc::new(report));
    }

    /// Everything found, the worst first, each `intended` as the song has it
    /// now.
    #[must_use]
    pub fn findings(&self, intended: impl Fn(&str) -> bool) -> Vec<Finding> {
        let read = self
            .report
            .iter()
            .flat_map(|report| &report.findings)
            .filter(|one| !is_heard(one.kind));
        let heard = self.heard.iter().flat_map(|(_, heard)| heard.iter());
        let mut all: Vec<Finding> = read
            .chain(heard)
            .map(|one| Finding {
                intended: intended(&one.key),
                ..one.clone()
            })
            .collect();
        all.sort_by_key(|one| one.kind);
        all
    }
}

/// Whether only listening finds it.
fn is_heard(kind: Kind) -> bool {
    match kind {
        Kind::SilencedByEffects | Kind::Cancelling => true,
        Kind::SoloOn
        | Kind::NotHeard
        | Kind::NotForTheMix
        | Kind::Doubled
        | Kind::SampleLevel
        | Kind::Key
        | Kind::HeldByAutomation
        | Kind::IdleEffect
        | Kind::BypassedEffects => false,
    }
}

fn label(kind: Kind) -> &'static str {
    match kind {
        Kind::SoloOn => "Solo is on",
        Kind::NotHeard => "Not heard",
        Kind::SilencedByEffects => "Silenced by its effects",
        Kind::NotForTheMix => "Not meant for the mix",
        Kind::Doubled => "Heard twice",
        Kind::Cancelling => "Cancelling",
        Kind::SampleLevel => "Sample level",
        Kind::Key => "Key",
        Kind::HeldByAutomation => "Held by automation",
        Kind::IdleEffect => "Changes nothing",
        Kind::BypassedEffects => "Bypassed",
    }
}

/// What a press asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Wish {
    /// Its tracks picked, and the effect's chain shown when it's one.
    Show { tracks: Vec<TrackId>, effect: bool },
    /// Its fix's actions, one step.
    Fix(Vec<serde_json::Value>),
    /// Marked as intended, or not any more, by its key.
    Intend { key: String, intended: bool },
    /// Listen to this stretch.
    Listen(Span),
}

/// What can be listened to of what's selected, or what to select.
fn to_hear(selected: Option<Span>) -> Result<Span, String> {
    match selected {
        Some(span) if span.to - span.from > LONGEST => Err(format!("Select {:.0} minutes at most to listen to.", LONGEST / 60.0)),
        Some(span) if span.to > span.from => Ok(span),
        _ => Err("Select 10 to 30 seconds where everything plays to listen to it too.".to_owned()),
    }
}

fn clock(seconds: f64) -> String {
    let whole = seconds.max(0.0).round();
    format!("{:.0}:{:02.0}", (whole / 60.0).floor(), whole % 60.0)
}

fn from_to(span: Span) -> String {
    format!("{} to {}", clock(span.from), clock(span.to))
}

/// What the foot says of listening.
fn of_listening(said: &Said, selected: Option<Span>) -> String {
    if let Some(span) = said.listening {
        return format!("Listening to {}…", from_to(span));
    }
    let heard = said
        .heard
        .as_ref()
        .map(|(span, _)| format!("Listened to {}, as it was then.", from_to(*span)));
    let next = match to_hear(selected) {
        Ok(_) => "Listening finds gates that never open and microphones that cancel.".to_owned(),
        Err(why) => why,
    };
    heard.map_or_else(|| next.clone(), |heard| format!("{heard} {next}"))
}

fn counted(said: &Said, open: usize, meant: usize) -> String {
    if said.report.is_none() {
        return if said.refused.is_some() {
            String::new()
        } else {
            "Checking…".to_owned()
        };
    }
    let meant = if meant == 0 {
        String::new()
    } else {
        format!(" · {meant} intended")
    };
    format!("{open} to look at{meant}")
}

#[component]
pub fn MixCheck(
    said: Said,
    /// [`Said::findings`], as the song has them.
    findings: Vec<Finding>,
    /// The time selected in the arrangement.
    selected: Option<Span>,
    wish: EventHandler<Wish>,
) -> Element {
    let mut words = use_signal(String::new);
    let mut intended = use_signal(|| false);
    let meant = findings.iter().filter(|one| one.intended).count();
    let count = counted(&said, findings.len() - meant, meant);
    let of_page = findings.iter().filter(|one| one.intended == intended());
    let shown: Vec<Finding> = of_page
        .filter(|one| matches(&words.read(), &[label(one.kind), one.what.as_str()]))
        .cloned()
        .collect();
    let nothing = match (&said.refused, &said.report) {
        (Some(why), _) => why.as_str(),
        (None, None) => "Checking…",
        _ if !words.read().is_empty() => "Nothing matches",
        _ if intended() => "Nothing is marked as intended",
        _ => "Nothing found",
    };
    let hear = to_hear(selected).ok().filter(|_| said.listening.is_none());
    let foot = of_listening(&said, selected);
    let listed = shown.len();
    let notes = said
        .report
        .as_ref()
        .filter(|_| !intended())
        .map(|report| report.notes.clone())
        .unwrap_or_default();

    rsx! {
        Parts {}
        style { {STYLE} }
        div { class: "fts-w-panel", "data-mix-check": "{listed}",
            ListHead { title: "Mix Check", mark: "mix-check", hint: "Filter by track or kind", words: words(), onwords: move |typed| words.set(typed), count,
                Choices {
                    mark: "mix-check",
                    names: vec!["To look at".to_owned(), "Intended".to_owned()],
                    lit: vec![usize::from(intended())],
                    onpick: move |n: usize| intended.set(n == 1),
                }
            }
            div { class: "fts-w-lines",
                if shown.is_empty() {
                    div { class: "fts-w-none", "{nothing}" }
                }
                for finding in shown {
                    Row { key: "{finding.key}", finding: finding.clone(), wish }
                }
                for (n, note) in notes.into_iter().enumerate() {
                    div { key: "note-{n}", class: "fts-w-none", "data-note": "{n}", "{note}" }
                }
            }
            div { class: "fts-mc-foot",
                span { class: "text", "{foot}" }
                Button {
                    bar: true,
                    disabled: hear.is_none(),
                    onpress: move |()| if let Some(span) = hear { wish.call(Wish::Listen(span)) },
                    "data-press": "listen",
                    "Listen to Selection"
                }
            }
        }
    }
}

#[component]
fn Row(finding: Finding, wish: EventHandler<Wish>) -> Element {
    let Finding {
        key,
        kind,
        tracks,
        slot,
        what,
        why,
        fix,
        intended,
    } = finding;
    let (effect, somewhere, one) = (slot.is_some(), !tracks.is_empty(), tracks.len() == 1);
    let mark = key.clone();
    rsx! {
        div { class: if intended { "fts-mc-row meant" } else { "fts-mc-row" }, "data-finding": "{mark}",
            div { class: "fts-mc-said",
                span { class: "fts-mc-kind", {label(kind)} }
                span { class: "fts-mc-what", "{what}" }
                span { class: "fts-mc-why", "{why}" }
            }
            div { class: "fts-mc-acts",
                if let Some(mix_checking::Fix { does, actions }) = fix.filter(|_| !intended) {
                    Button { bar: true, tone: Tone::Main, onpress: move |()| wish.call(Wish::Fix(actions.clone())), "data-press": "fix", "{does}" }
                }
                if somewhere {
                    Button {
                        bar: true,
                        onpress: move |()| wish.call(Wish::Show { tracks: tracks.clone(), effect }),
                        "data-press": "show",
                        if one { "Show Track" } else { "Show Tracks" }
                    }
                }
                Button {
                    bar: true,
                    tone: Tone::Quiet,
                    onpress: move |()| wish.call(Wish::Intend { key: key.clone(), intended: !intended }),
                    "data-press": "intend",
                    if intended { "Not Intended" } else { "Mark as Intended" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
