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
use mixer_view_model::{effect_rides, originals};
use parameters::{Address, Holder, Parameter, ParameterId, strip};
use project::{ProjectState, Unwritten};
use timeline::TimelineAction;
use timeline_view_model::envelope::{lane_track, reveal, shows_a_lane};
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
    /// The envelope another parameter is picked for: only what it can
    /// move instead is listed.
    pub pointing: Option<EnvelopeId>,
}

impl Asked {
    /// The envelope another parameter is picked for, while it's there.
    #[must_use]
    pub fn pointed<'a>(&self, project: &'a ProjectState) -> Option<&'a Envelope> {
        project.automation.get(self.pointing?)
    }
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
    /// It moves nothing: its effect has no such parameter (any more).
    pub gone: bool,
    /// It plays where a snapshot placed in the song would move the control.
    pub over_snapshot: bool,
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

    /// Whether there's anything of `control` for it to do (`unwritten`: why
    /// a hand on it isn't written).
    #[must_use]
    pub fn can(self, control: &Control, unwritten: Option<Unwritten>) -> bool {
        match self {
            // What isn't automated gets a lane, armed where a hand on it is
            // written; none where no curve would play.
            Switch::Show => control.envelope.is_some() || !matches!(unwritten, Some(Unwritten::InChain | Unwritten::Locked)),
            Switch::Arm => control.armed || unwritten.is_none(),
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

/// Why a hand on `address` isn't written, if it isn't. Asked of the lines in
/// sight and the one pressed: a song's effects are looked through for it.
#[must_use]
pub fn unwritten(project: &ProjectState, address: &Address, listed: Listed) -> Option<Unwritten> {
    let there = if let Holder::Slot(block) = address.holder {
        listed(BlockId(block))
    } else {
        None
    };
    let parameter = there
        .as_ref()
        .and_then(|there| there.get(effect_rides::place_of(there, &address.parameter)?));
    project.unwritten(address, parameter)
}

/// The lines `asked` for: each track that has any, in the song's order, the
/// master last, and its parameters: the strip's, its sends', its effects'.
/// The automation of an original that ours took the place of is kept with
/// it, off and out of the list.
#[must_use]
pub fn lines(project: &ProjectState, asked: &Asked, listed: Listed) -> Vec<Line> {
    if let Some(envelope) = asked.pointed(project) {
        return places(project, envelope, asked, listed);
    }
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
            listed,
        };
        let controls = if asked.all { found.every() } else { found.automated() };
        if !controls.is_empty() || (asked.all && words.is_empty()) {
            lines.push(Line::Track(heading));
            lines.extend(controls.into_iter().map(Line::Control));
        }
    }
    lines
}

/// What `envelope` can move instead: the parameters of its track's effects
/// that aren't automated, its own effect's first, those `asked`'s words
/// find. An effect's only: its points are values from 0 to 1, as all of
/// theirs are.
fn places(project: &ProjectState, envelope: &Envelope, asked: &Asked, listed: Listed) -> Vec<Line> {
    let Some(strip) = lane_track(project, envelope) else {
        return Vec::new();
    };
    let found = Found {
        project,
        strip,
        envelopes: &[],
        words: asked.words.split_whitespace().map(str::to_lowercase).collect(),
        listed,
    };
    let mut there: Vec<Control> = found
        .every()
        .into_iter()
        .filter(|control| matches!(control.address.holder, Holder::Slot(_)) && project.automation.on(&control.address).is_none())
        .collect();
    there.sort_by_key(|control| control.address.holder != envelope.target.holder);
    there.into_iter().map(Line::Control).collect()
}

/// Envelope `id` pointed at `to`, its points as they are.
#[must_use]
pub fn pointed(id: EnvelopeId, to: &Control) -> Vec<Action> {
    vec![
        AutomationAction::RemapEnvelope {
            id,
            to: to.address.clone(),
        }
        .into(),
    ]
}

/// Remove an empty lane immediately. A populated lane needs confirmation.
#[must_use]
pub fn removed(control: &Control) -> Vec<Action> {
    if control.points != 0 || control.items {
        return Vec::new();
    }
    confirmed(control)
}

pub(super) fn confirmed(control: &Control) -> Vec<Action> {
    let envelope = control.envelope.into_iter();
    envelope.map(|id| AutomationAction::RemoveEnvelope { id }.into()).collect()
}

/// Whether `address` names a parameter its effect doesn't have: one that an
/// update took away, or of a song made elsewhere. An older song names one
/// by its place in the list. Of a plug-in whose list isn't known, no.
fn is_gone(address: &Address, listed: Listed) -> bool {
    let Holder::Slot(block) = address.holder else { return false };
    if address.parameter == ParameterId::Number(automation::SLOT_BYPASS) {
        return false;
    }
    let Some(there) = listed(BlockId(block)).filter(|there| !there.is_empty()) else {
        return false;
    };
    let is_a_place = matches!(address.parameter, ParameterId::Number(place) if (place as usize) < there.len());
    !is_a_place && there.iter().all(|parameter| parameter.id != address.parameter)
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
    listed: Listed<'a>,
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
    fn every(&self) -> Vec<Control> {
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
            if let Some(parameters) = (self.listed)(effect.slot) {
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
            gone: envelope.is_some_and(|envelope| is_gone(&envelope.target, self.listed)),
            over_snapshot: envelope.is_some() && self.project.rides_over_a_placed(&address),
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
/// go on, and off when all were. Only one alone gets an envelope it hasn't:
/// armed, where a hand on it is written. Everything is one step, the lanes
/// brought up where one is shown.
#[must_use]
pub fn switched<'a>(project: &ProjectState, which: Switch, controls: impl IntoIterator<Item = &'a Control>, listed: Listed) -> Vec<Action> {
    let controls: Vec<&Control> = controls.into_iter().collect();
    // Asked of one alone, not of all that's listed.
    let unwritten = match controls[..] {
        [one] => unwritten(project, &one.address, listed),
        _ => None,
    };
    let controls: Vec<&Control> = controls.into_iter().filter(|control| which.can(control, unwritten)).collect();
    if let [one] = controls[..]
        && one.envelope.is_none()
    {
        let made = reveal(project, one.address.clone(), unwritten);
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
    let shows = changes.iter().any(shows_a_lane);
    let lanes = shows.then_some(TimelineAction::ShowAllAutomation { on: true });
    changes.into_iter().map(Action::from).chain(lanes.map(Action::from)).collect()
}

/// A line's name pressed: its lane shown, and its track the one selected.
#[must_use]
pub fn gone_to(project: &ProjectState, control: &Control, listed: Listed) -> Vec<Action> {
    let unwritten = unwritten(project, &control.address, listed);
    let mut actions = lanes_up(reveal(project, control.address.clone(), unwritten).into_iter().collect());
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
