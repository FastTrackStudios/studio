//! What the envelope manager lists and what each gesture sends, as plain
//! values: a line for each track and each of its parameters ([`lines`]),
//! and the actions a switch asks for, on one or on all that's listed
//! ([`switched`]).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use actions::Action;
use automation::{AutomationAction, Envelope, EnvelopeId, Mode, ModeOwner};
use effect_chains::{BlockId, Owner};
use mixer::StripId;
use mixer_view_model::originals;
use parameters::{Address, Holder, Parameter, strip};
use project::ProjectState;
use timeline::TimelineAction;
use timeline_view_model::envelope::{lane_track, reveal};
use timeline_view_model::envelope_name;

/// What to list.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Asked {
    /// Words a line's track, effect and parameter have between them.
    pub words: String,
    /// Everything that can be automated, not only what is.
    pub all: bool,
    /// The tracks folded or unfolded by hand: with only what's automated
    /// listed a track is open till it's pressed, else it's closed.
    pub turned: BTreeSet<StripId>,
}

/// One line of the list.
#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    Track(Heading),
    Control(Control),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Heading {
    pub strip: StripId,
    pub name: String,
    /// `0xRRGGBB`, or none (the theme's).
    pub colour: Option<u32>,
    pub mode: Mode,
    /// How many of its parameters are automated.
    pub automated: usize,
    pub open: bool,
}

/// One parameter, with what its envelope is doing.
#[derive(Debug, Clone, PartialEq)]
pub struct Control {
    pub strip: StripId,
    pub address: Address,
    pub name: String,
    pub envelope: Option<EnvelopeId>,
    pub points: usize,
    /// Automation items play on it.
    pub items: bool,
    pub shown: bool,
    pub armed: bool,
    pub bypassed: bool,
}

/// What a press in a line does to its envelope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Switch {
    Show,
    Arm,
    Bypass,
    /// Every point taken out; the lane stays.
    Clear,
}

impl Switch {
    /// In the order of the list's columns.
    pub const ALL: [Switch; 4] = [Switch::Show, Switch::Arm, Switch::Bypass, Switch::Clear];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Switch::Show => "show",
            Switch::Arm => "arm",
            Switch::Bypass => "bypass",
            Switch::Clear => "clear",
        }
    }

    /// Whether it's on for `control`: what's cleared has no points.
    #[must_use]
    pub fn of(self, control: &Control) -> bool {
        match self {
            Switch::Show => control.shown,
            Switch::Arm => control.armed,
            Switch::Bypass => control.bypassed,
            Switch::Clear => control.points == 0,
        }
    }

    /// Whether there's anything of `control` for it to do.
    #[must_use]
    pub fn can(self, control: &Control) -> bool {
        match self {
            // What isn't automated gets a lane, armed.
            Switch::Show | Switch::Arm => true,
            Switch::Bypass => control.envelope.is_some(),
            Switch::Clear => control.points > 0,
        }
    }

    fn set(self, id: EnvelopeId, on: bool) -> AutomationAction {
        match self {
            Switch::Show => AutomationAction::ShowEnvelope { id, visible: on },
            Switch::Arm => AutomationAction::SetEnvelopeArmed { id, armed: on },
            Switch::Bypass => AutomationAction::SetEnvelopeBypassed { id, bypassed: on },
            Switch::Clear => AutomationAction::ClearEnvelope { id },
        }
    }
}

/// The parameters of an effect, where they're known (`None`: a plug-in of
/// somebody else's, which has only what's automated listed).
pub type Listed<'a> = &'a dyn Fn(BlockId) -> Option<Rc<Vec<Parameter>>>;

/// The lines `asked` for: each track that has any, in the song's order, the
/// master last, and its parameters: the strip's, its sends', its effects'.
/// The automation of an original that ours took the place of is kept with
/// it, off and out of the list.
#[must_use]
pub fn lines(project: &ProjectState, asked: &Asked, listed: Listed) -> Vec<Line> {
    let words: Vec<String> = asked.words.split_whitespace().map(str::to_lowercase).collect();
    let kept: BTreeSet<String> = originals::all(project).iter().map(|one| one.block.id.clone()).collect();
    let mut on: BTreeMap<StripId, Vec<&Envelope>> = BTreeMap::new();
    for envelope in project.automation.envelopes() {
        let of_an_original = matches!(envelope.target.holder, Holder::Slot(block) if kept.contains(&block.to_string()));
        if !of_an_original && let Some(strip) = lane_track(project, envelope) {
            on.entry(strip).or_default().push(envelope);
        }
    }
    let strips = project.tracks.all().iter().map(|track| StripId::Track(track.id));
    let mut lines = Vec::new();
    for id in strips.chain([StripId::MASTER]) {
        let envelopes = on.get(&id).map_or(&[][..], Vec::as_slice);
        let automated = envelopes.iter().filter(|envelope| is_automated(project, envelope)).count();
        if automated == 0 && !asked.all {
            continue;
        }
        let heading = Heading {
            strip: id,
            name: name_of(project, id),
            colour: match id {
                StripId::Track(track) => project.mixer.look(track).color,
                StripId::Master(_) => None,
            },
            mode: project.automation.mode_of(match id {
                StripId::Track(track) => ModeOwner::Track(track),
                StripId::Master(_) => ModeOwner::Master,
            }),
            automated,
            // Searched, what's found is in sight.
            open: !words.is_empty() || asked.all == asked.turned.contains(&id),
        };
        if !heading.open {
            lines.push(Line::Track(heading));
            continue;
        }
        let found = Found {
            project,
            strip: id,
            envelopes,
            // The words its track has are met for all of it.
            words: left(&words, &heading.name),
        };
        let controls = if asked.all { found.every(listed) } else { found.automated() };
        if !controls.is_empty() || (asked.all && words.is_empty()) {
            lines.push(Line::Track(heading));
            lines.extend(controls.into_iter().map(Line::Control));
        }
    }
    lines
}

fn is_automated(project: &ProjectState, envelope: &Envelope) -> bool {
    !envelope.points.is_empty() || project.automation_items.on(envelope.id).next().is_some()
}

fn name_of(project: &ProjectState, strip: StripId) -> String {
    match strip {
        StripId::Track(id) => project.tracks.get(id).map(|track| track.name.clone()).unwrap_or_default(),
        StripId::Master(_) => "Master".into(),
    }
}

/// The `words` that `text` doesn't have.
fn left<'a>(words: &[impl AsRef<str> + 'a], text: &str) -> Vec<String> {
    let text = text.to_lowercase();
    let words = words.iter().map(AsRef::as_ref).filter(|word| !text.contains(*word));
    words.map(str::to_owned).collect()
}

/// One track's part of the search.
struct Found<'a> {
    project: &'a ProjectState,
    strip: StripId,
    envelopes: &'a [&'a Envelope],
    words: Vec<String>,
}

impl Found<'_> {
    fn automated(&self) -> Vec<Control> {
        self.envelopes
            .iter()
            .filter(|envelope| is_automated(self.project, envelope))
            .map(|envelope| {
                self.control(
                    envelope.target.clone(),
                    envelope_name(self.project, &envelope.target),
                    Some(envelope),
                )
            })
            .filter(|control| left(&self.words, &control.name).is_empty())
            .collect()
    }

    /// Everything it has, automated or not; then what's automated of what
    /// isn't there to list (a plug-in's own, one that went).
    fn every(&self, listed: Listed) -> Vec<Control> {
        let mut unlisted: HashMap<&Address, &Envelope> = self.envelopes.iter().map(|envelope| (&envelope.target, *envelope)).collect();
        let mut controls = Vec::new();
        let mut add = |holder: Holder, group: &str, parameters: &[Parameter]| {
            let words = left(&self.words, group);
            for parameter in parameters.iter().filter(|parameter| parameter.automatable) {
                let address = Address::new(holder, parameter.id.clone());
                let envelope = unlisted.remove(&address);
                if !words.is_empty() && !left(&words, &parameter.name).is_empty() {
                    continue;
                }
                let name = match group {
                    "" => parameter.name.to_string(),
                    group => format!("{group} / {}", parameter.name),
                };
                controls.push(self.control(address, name, envelope));
            }
        };
        let (own, owner) = match self.strip {
            StripId::Track(id) => (Holder::Track(id.0), Owner::Track(id)),
            StripId::Master(_) => (Holder::Master, Owner::Master),
        };
        add(own, "", &strip::list(own));
        if let StripId::Track(track) = self.strip {
            for send in mixer_view_model::sends::out_of(self.project, track) {
                let holder = Holder::Send(send.id.0);
                add(holder, &send.name, &strip::list(holder));
            }
        }
        for effect in mixer_view_model::fx_rows(self.project, owner) {
            if let Some(parameters) = listed(effect.slot) {
                add(Holder::Slot(effect.slot.0), &effect.name, &parameters);
            }
        }
        let rest = self.envelopes.iter().filter(|envelope| unlisted.contains_key(&envelope.target));
        controls.extend(
            rest.map(|envelope| {
                self.control(
                    envelope.target.clone(),
                    envelope_name(self.project, &envelope.target),
                    Some(envelope),
                )
            })
            .filter(|control| left(&self.words, &control.name).is_empty()),
        );
        controls
    }

    fn control(&self, address: Address, name: String, envelope: Option<&Envelope>) -> Control {
        Control {
            strip: self.strip,
            address,
            name,
            envelope: envelope.map(|envelope| envelope.id),
            points: envelope.map_or(0, |envelope| envelope.points.len()),
            items: envelope.is_some_and(|envelope| self.project.automation_items.on(envelope.id).next().is_some()),
            shown: envelope.is_some_and(|envelope| envelope.visible),
            armed: envelope.is_some_and(|envelope| envelope.armed),
            bypassed: envelope.is_some_and(|envelope| envelope.bypassed),
        }
    }
}

/// `which` pressed on `controls`: one alone is switched over; of many, all
/// go on, and off when all were. Only one alone gets an envelope it hasn't.
/// Everything is one step, the lanes brought up where one is shown.
#[must_use]
pub fn switched<'a>(project: &ProjectState, which: Switch, controls: impl IntoIterator<Item = &'a Control>) -> Vec<Action> {
    let controls: Vec<&Control> = controls.into_iter().filter(|control| which.can(control)).collect();
    if let [one] = controls[..]
        && one.envelope.is_none()
    {
        let made = reveal(project, one.address.clone());
        return lanes_up(made.into_iter().collect());
    }
    let on = !controls
        .iter()
        .filter(|control| control.envelope.is_some())
        .all(|control| which.of(control));
    let changes = controls
        .iter()
        .filter(|control| which.of(control) != on)
        .filter_map(|control| Some(which.set(control.envelope?, on)))
        .collect();
    lanes_up(changes)
}

/// `changes`, and the arrangement's lanes brought up when they show one:
/// after them, as only the edits a list starts with are one step together.
fn lanes_up(changes: Vec<AutomationAction>) -> Vec<Action> {
    let shows = changes.iter().any(|change| {
        matches!(
            change,
            AutomationAction::ShowEnvelope { visible: true, .. } | AutomationAction::Automate { .. }
        )
    });
    let lanes = shows.then_some(TimelineAction::ShowAllAutomation { on: true });
    changes.into_iter().map(Action::from).chain(lanes.map(Action::from)).collect()
}

/// A line's name pressed: its lane shown, and its track the one selected.
#[must_use]
pub fn gone_to(project: &ProjectState, control: &Control) -> Vec<Action> {
    let mut actions = lanes_up(reveal(project, control.address.clone()).into_iter().collect());
    if let StripId::Track(id) = control.strip {
        actions.push(
            TimelineAction::SelectTracks {
                tracks: vec![id],
                how: timeline::Pick::Only,
            }
            .into(),
        );
    }
    actions
}
