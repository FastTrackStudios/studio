//! The song itself, as every view's source: a copy of it here, one more
//! person's among that session's, edited like any other. The transport is
//! that computer's as it is heard here, and a move of it is sent there.

use std::{collections::VecDeque, rc::Rc};

use carrier::{CarrierRef, To};
use home_machine::{
    desk::{News, Say},
    effects::{Feeds, Looks, Question, Reading},
    heard::Far,
};
use mixer::{Levels, StripId};
use project::{HistoryAction, Project as _, ProjectAction, ProjectRef, ProjectState};
use session::{
    Author, DeviceKind, PersonId, PersonKind, Pointer, Presence, Role, Session, SessionAction, SessionError,
    follow::{Follower, Looking, Next},
    pace::Pace,
};
use session_link::{
    frame::{Frame, Said},
    link::Link,
};
use sound_stream::Moment;
use sync::{SharedDocument as _, SharedDocumentRef, Update};
use time::SampleRate;
use timeline::{Timeline, Tool};
use timeline_view_model::source::{Shown, Source};
use timeline_view_model::{Edit, Refusal, gesture::PointerAt, people::Someone};
use transport::{TransportAction, TransportError, TransportState};

use crate::Unsent;

/// Who this is and what's here, this often: about two seconds.
const HEARTBEAT_MS: f64 = 2_000.0;
/// What [`Looks`] counts in, a millisecond.
const FRAMES: f64 = 48.0;

/// What reaches that computer, and what sounds here.
pub trait Way {
    /// In its turn; false while it can't be reached.
    fn say(&self, say: Say) -> bool;
    /// The last of that computer's frames given to the loudspeaker, and the
    /// frame that leaves it now, by this device's clock.
    fn heard(&self) -> (Option<Moment>, u64);
    /// That clock's frames a second.
    fn rate(&self) -> SampleRate;
    /// Whether `by` may make `edits`, one step, with who else is in `session`
    /// and what they're working on. The app answers with the rule every
    /// front end has, `actions::claims::check`.
    ///
    /// # Errors
    ///
    /// What somebody else holds, or is working on.
    fn may(&self, session: &Session, by: Author, project: &ProjectState, edits: &[ProjectAction]) -> Result<(), SessionError>;
}

/// The song on that computer.
pub struct Song {
    author: Author,
    name: String,
    device: DeviceKind,
    way: Rc<dyn Way>,
    project: ProjectRef,
    /// What's drawn: the copy's state, read once a change arrives.
    state: ProjectState,
    /// Counts up as that changes.
    version: u64,
    link: Link,
    session: Session,
    timeline: Timeline,
    pointer: Option<Pointer>,
    tool: Tool,
    gesture: Option<timeline::Gesture>,
    seen: session_people::Seen,
    far: Far,
    looks: Looks,
    /// The questions that computer is to be asked about its effects.
    into: VecDeque<Question>,
    /// Whether the others don't have all of this person's presence.
    presence_changed: bool,
    pace: Pace,
    follower: Follower,
    /// How wide the arrangement is drawn, pixels; 0 before it is.
    width: f64,
    heartbeat_ms: f64,
    over: bool,
    /// Whether what isn't known to be heard yet may never be.
    lost: bool,
    /// The steps made since the line went, until they're heard; none while
    /// it's there.
    waits: Option<u32>,
    is_down: bool,
    /// A drag is on, and whether it's among those.
    held: Option<bool>,
    named: Named,
}

/// This person's steps by name, as the copy's own history has them.
#[derive(Debug, Default)]
struct Named {
    done: Vec<&'static str>,
    undone: Vec<&'static str>,
    /// A drag is on, and whether it has made its step yet.
    held: Option<bool>,
}

impl Named {
    /// `actions` were made, or went through the history.
    fn made(&mut self, actions: &[ProjectAction]) {
        let (from, to) = match actions {
            [ProjectAction::History(HistoryAction::Undo)] => (&mut self.done, &mut self.undone),
            [ProjectAction::History(HistoryAction::Redo)] => (&mut self.undone, &mut self.done),
            _ => {
                let name = actions.iter().find_map(|action| match action.undo() {
                    project::Undo::Step(name) => Some(name),
                    project::Undo::History | project::Undo::Unstepped => None,
                });
                let Some(name) = name else { return };
                self.undone.clear();
                if self.held != Some(true) {
                    self.done.push(name);
                }
                self.held = self.held.map(|_| true);
                return;
            }
        };
        to.extend(from.pop());
    }
}

impl Song {
    /// Taking part as `author` on a `device`, seen as `name` by the others:
    /// `project` and `shared` are one empty copy, `carrier` the way into the
    /// session it's filled from.
    #[must_use]
    pub fn new(
        (author, name, device): (Author, String, DeviceKind),
        (project, shared): (ProjectRef, SharedDocumentRef),
        carrier: CarrierRef,
        way: Rc<dyn Way>,
        now_ms: f64,
    ) -> Song {
        let mut song = Song {
            author,
            name,
            device,
            way,
            state: project.state(),
            version: 0,
            project,
            link: Link::new(shared, carrier),
            session: Session::default(),
            timeline: Timeline::default(),
            pointer: None,
            tool: Tool::Pointer,
            gesture: None,
            seen: session_people::Seen::default(),
            far: Far::default(),
            looks: Looks::default(),
            into: VecDeque::new(),
            presence_changed: false,
            pace: Pace::default(),
            follower: Follower::default(),
            width: 0.0,
            heartbeat_ms: now_ms,
            over: false,
            lost: false,
            waits: None,
            is_down: false,
            held: None,
            named: Named::default(),
        };
        let join = song.join(now_ms);
        song.session = song.session.apply(author, &join).expect("a new session takes its first person");
        song.heartbeat(now_ms);
        song.listens(None);
        song
    }

    /// That computer says how things are there.
    pub fn hear(&mut self, news: News) {
        self.far.hear(news);
    }

    /// The line is new: what was said on the last one is settled.
    pub fn line_is_new(&mut self) {
        self.far.starts_again();
        self.looks.starts_again();
        self.into.clear();
        self.lost = self.link.unheard;
        self.is_down = false;
        self.listens(None);
    }

    /// Whether somebody listens there, as that computer said last.
    #[must_use]
    pub fn listening(&self) -> Option<home_machine::desk::Listening> {
        self.far.listening()
    }

    /// Nothing disturbs the sound there from now on, or no more; none only
    /// asks how it is. One that isn't reached stays as it was.
    pub fn listens(&self, on: Option<bool>) {
        let _: bool = self.way.say(Say::Listening { on });
    }

    /// The line went: what's changed from now on waits here for it.
    pub fn line_is_down(&mut self) {
        self.waits.get_or_insert(0);
        self.is_down = true;
    }

    /// How many steps made here wait for the line.
    #[must_use]
    pub fn waiting(&self) -> u32 {
        // The last may have been on its way as the line went.
        self.waits.filter(|_| self.link.unheard).map_or(0, |steps| steps.max(1))
    }

    /// Whether there's any of [`Song::unsent`].
    #[must_use]
    pub fn has_unsent(&self) -> bool {
        self.link.unheard
    }

    /// What was changed here and isn't known to have got there, for the next
    /// copy of the same song ([`Song::take_back`]). None when all of it has.
    #[must_use]
    pub fn unsent(&self) -> Option<Unsent> {
        Some(Unsent {
            document: self.link.document,
            steps: self.waiting(),
            update: self.link.not_heard()?.0,
        })
    }

    /// What an earlier copy here had `unsent`, once all of the song is here:
    /// made in this one, and sent. False when it was of another song, or of
    /// this one before it was opened anew: nothing is changed then.
    pub fn take_back(&mut self, unsent: Unsent) -> bool {
        if self.link.document != unsent.document {
            return false;
        }
        let before = self.link.shared.version();
        if self.link.shared.receive(vec![Update(unsent.update)]).is_err() {
            return false;
        }
        self.link.send_since(before);
        self.read();
        if self.link.unheard && unsent.steps > 0 {
            self.waits = Some(unsent.steps);
        }
        true
    }

    /// Whether this copy is of no use any more: that computer doesn't take it
    /// for its song, or opened the song anew. One begun afresh is.
    #[must_use]
    pub fn is_over(&self) -> bool {
        self.over
    }

    /// Whether something changed here never got there: the line dropped, or
    /// it was refused, before it was heard.
    #[must_use]
    pub fn is_unheard(&self) -> bool {
        self.lost && self.link.unheard
    }

    /// How many tracks and items are here so far.
    #[must_use]
    pub fn holds(&self) -> (u32, u32) {
        (self.state.tracks.len() as u32, self.state.items.all().len() as u32)
    }

    /// Counts up each time the song changes, here or there.
    #[must_use]
    pub fn version(&self) -> u64 {
        self.version
    }

    /// The meters of what's heard now, for the strips' own names.
    pub fn levels(&mut self) -> Vec<(StripId, Levels)> {
        let clock = self.way.heard().0.map(|moment| moment.clock);
        let meters = self.far.meters(clock);
        let tracks = meters.tracks.iter().map(|(track, levels)| (StripId::Track(*track), *levels));
        [(StripId::MASTER, meters.master)].into_iter().chain(tracks).collect()
    }

    /// What the effect of `slot` shows of itself at that computer, by its
    /// schema's feed names, with the sound it was read from. None for one
    /// that shows nothing, and until that computer has said. Asking is what
    /// has it asked, and what keeps the effect measuring: only for one that's
    /// drawn, as often as it's drawn.
    pub fn effect_feeds(&mut self, slot: u64, now_ms: f64) -> Option<Feeds> {
        // Not by the loudspeaker's clock: it stands still while there's none.
        self.into.extend(self.looks.look(slot, (now_ms * FRAMES) as u64));
        let (moment, now) = self.way.heard();
        // Nothing new for a quarter of a second: it's silent.
        let silent = u64::from(self.way.rate().hz()) / 4;
        let heard = moment.filter(|moment| now < moment.here + silent).map(|moment| moment.clock);
        self.looks.shown(slot, heard)
    }

    /// What to ask that computer about its effects now; what it answers, or
    /// that it doesn't, is for [`Song::shows_effects`].
    pub fn looks_into(&mut self) -> Option<Question> {
        self.into.pop_front()
    }

    /// What the effects asked about in question `number` show; none when that
    /// computer doesn't say.
    pub fn shows_effects(&mut self, number: u64, reading: Option<Reading>) {
        self.looks.hear(number, reading);
    }

    /// The transport as it's heard here.
    fn heard(&self) -> (TransportState, u64) {
        let (moment, now) = self.way.heard();
        (self.far.state(moment, now, self.way.rate()), now)
    }

    fn edit(&mut self, mut actions: Vec<ProjectAction>) -> Result<(), Refusal> {
        if let Err(why) = self.way.may(&self.session, self.author, &self.state, &actions) {
            return Err(Refusal::Said(
                session_people::in_words(&self.session, &why).unwrap_or_else(|| why.to_string()),
            ));
        }
        let before = self.link.shared.version();
        let made = actions.clone();
        match actions.len() {
            1 => self.project.execute(actions.remove(0))?,
            _ => self.project.execute_all(actions)?,
        }
        self.named.made(&made);
        self.link.send_since(before);
        if self.held != Some(true)
            && let Some(steps) = &mut self.waits
        {
            *steps += 1;
            self.held = self.held.map(|_| true);
        }
        self.read();
        Ok(())
    }

    fn read(&mut self) {
        self.state = self.project.state();
        self.version += 1;
    }

    fn join(&self, now_ms: f64) -> SessionAction {
        SessionAction::Join {
            name: self.name.clone(),
            kind: PersonKind::Human,
            role: Role::Member,
            device: self.device,
            at_ms: now_ms,
        }
    }

    fn presence(&self) -> Presence {
        Presence {
            timeline: self.timeline.presence.clone(),
            chart: Default::default(),
            pointer: self.pointer.map(|pointer| Pointer {
                tool: self.tool,
                ..pointer
            }),
            playhead: None,
            gesture: self.gesture.clone(),
            mixer: Vec::new(),
            midi: Default::default(),
            looking: Looking::at(&self.timeline.view, self.width),
            in_midi: None,
            open: Vec::new(),
            seat: None,
            claims: Vec::new(),
        }
    }

    fn hello(&self, now_ms: f64) -> Frame {
        Frame::Session(Said {
            by: self.author,
            actions: vec![
                self.join(now_ms),
                SessionAction::SetPresence {
                    presence: self.presence(),
                    at_ms: now_ms,
                },
            ],
        })
    }

    /// Say who this is and what's here; forget whoever went quiet.
    fn heartbeat(&mut self, now_ms: f64) {
        let hello = self.hello(now_ms);
        self.link.send(To::Everyone, &hello);
        self.link.say_version();
        // Heard here too, or someone who touches nothing would be forgotten
        // by their own copy.
        let still_here = SessionAction::SetPresence {
            presence: self.presence(),
            at_ms: now_ms,
        };
        if let Ok(next) = self.session.apply(self.author, &still_here) {
            self.session = next;
        }
        self.session = self.session.expire(now_ms);
        self.heartbeat_ms = now_ms;
    }

    fn say_presence(&mut self, now_ms: f64) {
        let ours = self.presence();
        let people = self.session.people().len();
        if let Some(presence) = self.pace.next(&ours, people, now_ms) {
            // What it can't hold isn't said either.
            let _: Result<(), _> = self.say(SessionAction::SetPresence { presence, at_ms: now_ms });
        }
        self.presence_changed = !self.pace.has_said(&ours);
    }

    /// Done to the session here, and said to everyone in it.
    fn say(&mut self, action: SessionAction) -> Result<(), SessionError> {
        self.session = self.session.apply(self.author, &action)?;
        let by = self.author;
        self.link.send(To::Everyone, &Frame::Session(Said { by, actions: vec![action] }));
        Ok(())
    }

    /// The arrangement is drawn this many pixels wide.
    pub fn is_drawn(&mut self, width: f64) {
        if self.width != width {
            self.width = width;
            self.presence_changed = true;
        }
    }

    /// Look where `whom` looks, until this person looks elsewhere; none: no
    /// longer.
    ///
    /// # Errors
    ///
    /// They follow this person, or left.
    pub fn follow(&mut self, whom: Option<PersonId>) -> Result<(), SessionError> {
        self.say(SessionAction::Follow { whom })
    }

    /// Bring everyone to where this person looks.
    ///
    /// # Errors
    ///
    /// Somebody else leads.
    pub fn gather(&mut self) -> Result<(), SessionError> {
        self.say(SessionAction::Gather)
    }

    /// End what `person` holds, so that others change it again.
    ///
    /// # Errors
    ///
    /// Somebody else leads, or they've let go of it.
    pub fn end_claim(&mut self, person: PersonId, what: session::claims::Target) -> Result<(), SessionError> {
        self.say(SessionAction::BreakClaim { person, what })
    }

    /// Who else is in it.
    #[must_use]
    pub fn here(&self) -> session_people::Here {
        session_people::here(&self.session, self.author.person)
    }

    /// The view kept to whoever is followed.
    fn keeps_up(&mut self) {
        let whom = self.session.follows(self.author.person);
        let theirs = whom.and_then(|whom| self.session.looks(whom));
        let actions = match self.follower.next(whom.is_some(), theirs, &self.timeline.view, self.width) {
            Next::Stay => return,
            Next::Go(actions) => actions,
            Next::LetGo(actions) => {
                // They're here, and following nobody goes round in no circle.
                let _: Result<(), _> = self.follow(None);
                actions
            }
        };
        for action in actions {
            if let Ok(next) = self.timeline.apply(&action) {
                self.timeline = next;
            }
        }
        self.presence_changed = true;
    }

    fn take_in(&mut self, now_ms: f64) {
        let arrived = self.link.take_in();
        self.over |= arrived.refused || arrived.moved;
        self.lost |= arrived.refused;
        // Heard, over a line that's there again.
        self.waits = self.waits.filter(|_| self.link.unheard || self.is_down);
        for said in &arrived.said {
            for action in &said.actions {
                // Someone joining again, or presence before their join: their next heartbeat says both.
                if let Ok(next) = self.session.apply(said.by, &action.clone().heard_at(now_ms)) {
                    self.session = next;
                }
            }
        }
        for peer in &arrived.joined {
            let hello = self.hello(now_ms);
            self.link.send(To::Peer(*peer), &hello);
            self.link.send(To::Peer(*peer), &Frame::Version(self.link.shared.version()));
        }
        if arrived.changed {
            self.read();
            let state = &self.state;
            self.timeline = self.timeline.prune(
                |track| state.tracks.get(track).is_some(),
                |item| state.items.get(item).is_some(),
                |_| true,
            );
        }
    }
}

impl Source for Song {
    fn project(&self) -> &ProjectState {
        &self.state
    }

    fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    fn playhead(&self, _now_ms: f64) -> f64 {
        let (transport, now) = self.heard();
        transport.rate.seconds(transport.position_at(now)).0
    }

    /// What's been asked for: a button pressed answers at once, though the
    /// sound comes a moment later.
    fn shown(&self) -> Shown {
        let (moment, now) = self.way.heard();
        let sent = self.far.sent(moment, now, self.way.rate());
        Shown {
            playing: sent.playing,
            looping: sent.looping,
        }
    }

    fn execute(&mut self, edit: Edit, _now_ms: f64) -> Result<(), Refusal> {
        match edit {
            Edit::Project(action) => self.edit(vec![action]),
            Edit::Together(actions) => self.edit(actions),
            Edit::Timeline(action) => {
                self.timeline = self.timeline.apply(&action)?;
                self.presence_changed = true;
                Ok(())
            }
            Edit::Transport(action) => self.make_move(action),
            // Said to that engine by its own window; there's no word for them on the line yet.
            Edit::Engine(_) | Edit::Preset(_) => Err(Refusal::NoEngine),
        }
    }

    fn steps(&self) -> [Option<String>; 2] {
        [&self.named.done, &self.named.undone].map(|steps| steps.last().map(|name| (*name).to_owned()))
    }

    fn hold(&mut self, on: bool) {
        // Let go of twice (the finger, then the panel): it was over already.
        if on == self.held.is_some() {
            return;
        }
        self.held = on.then_some(false);
        self.named.held = self.held;
        if on {
            self.project.begin_group();
        } else {
            self.project.end_group();
        }
    }

    fn tick(&mut self, now_ms: f64) {
        self.take_in(now_ms);
        self.keeps_up();
        if self.presence_changed {
            self.say_presence(now_ms);
        }
        if now_ms - self.heartbeat_ms >= HEARTBEAT_MS {
            self.heartbeat(now_ms);
        }
    }

    fn pointer(&mut self, at: Option<PointerAt>) {
        let pointer = at.map(|at| Pointer {
            seconds: at.seconds,
            track: at.track,
            tool: Tool::Pointer,
            down: at.across,
        });
        if self.pointer != pointer {
            self.pointer = pointer;
            self.presence_changed = true;
        }
    }

    fn gesture(&mut self, tool: Tool, gesture: Option<timeline::Gesture>) {
        if (self.tool, &self.gesture) != (tool, &gesture) {
            self.tool = tool;
            self.gesture = gesture;
            self.presence_changed = true;
        }
    }

    fn people(&mut self, now_ms: f64) -> Vec<Someone> {
        session_people::others(&self.session, self.author, now_ms, &mut self.seen)
    }

    fn me(&self) -> Someone {
        session_people::me(&self.session, self.author)
    }
}

impl Song {
    fn make_move(&mut self, action: TransportAction) -> Result<(), Refusal> {
        let (moment, now) = self.way.heard();
        // Refused here first, so a press that can't do anything says why.
        self.far.sent(moment, now, self.way.rate()).apply(action, now)?;
        let say = self.far.asks(action);
        let sent = self.way.say(say.clone());
        if sent {
            Ok(())
        } else {
            // Never said, so it isn't one that's waited for.
            if let Say::Move { number, .. } = say {
                let why = String::new();
                self.far.hear(News::Refused { number, why });
            }
            Err(TransportError::HomeAway.into())
        }
    }
}
