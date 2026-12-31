//! Players: who here sits where, and how finely each player's click goes.
//!
//! A seat is given by the set's lineup to whoever it names, once, as they
//! come ([`sit`]); a sub is given theirs here, in one press. On a device that
//! joined from elsewhere the seat's screen comes up, once: what's opened
//! after that stays. The computer everything runs on is left as it is.
//!
//! Such a device that hears no more of the session goes on by itself and
//! says so ([`OnYourOwnHere`]).

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

use dioxus::prelude::*;
use player_click::{ClickAction, Every, PlayersClick};
use session::{Permission, PersonId, PersonKind, Seat, Session, SessionAction};
use setlist::{Lineup, SetlistId};
use studio_engine::Engine;

use crate::screen::Screen;

/// How often who's here is looked at again.
const LOOKED_MS: u64 = 1_000;
const NOBODYS: &str = "No seat";

/// What a window remembers of who sits.
#[derive(Default)]
pub(crate) struct Seats {
    /// The set they're of.
    set: Option<SetlistId>,
    /// Who had a seat of it already: getting up isn't undone.
    seated: BTreeSet<PersonId>,
    /// Who its lineup was read for.
    asked: BTreeSet<PersonId>,
    reading: Option<Receiver<Lineup>>,
    lineup: Option<Lineup>,
    mine: Option<Seat>,
}

impl Seats {
    /// The set open now, and who's here: another's forgets who sat. Whether
    /// its lineup is to be read: somebody it wasn't read for has no seat.
    fn see(&mut self, set: Option<SetlistId>, session: &Session) -> bool {
        if self.set != set {
            *self = Seats {
                set,
                mine: self.mine.take(),
                ..Seats::default()
            };
        }
        let people = session.people().iter().filter(|person| person.kind == PersonKind::Human);
        let mut is_new = false;
        for person in people {
            if session.seat_of(person.id).is_some() {
                self.seated.insert(person.id);
            } else if !self.seated.contains(&person.id) {
                is_new |= self.asked.insert(person.id);
            }
        }
        is_new && self.set.is_some()
    }

    /// Who's to be seated now that `lineup` is read: each once.
    fn give(&mut self, lineup: &Lineup, session: &Session) -> Vec<(PersonId, Seat)> {
        let mut given = seat_screens::to_seat(lineup, session);
        given.retain(|(person, _)| self.seated.insert(*person));
        given
    }

    /// The screen to open now `mine` is where this window's person sits: none
    /// unless it's another seat than it was.
    fn move_to(&mut self, mine: Option<&Seat>) -> Option<seat_screens::Screen> {
        if self.mine.as_ref() == mine {
            return None;
        }
        self.mine = mine.cloned();
        seat_screens::opens_on(&mine?.id)
    }
}

/// Which of the window's screensets it is.
fn screenset(screen: seat_screens::Screen) -> &'static str {
    match screen {
        seat_screens::Screen::MusicStand => crate::studio::MUSIC_STAND,
        seat_screens::Screen::ChartAndLyrics => crate::studio::CHART_AND_LYRICS,
        seat_screens::Screen::Charts => "Charts",
        seat_screens::Screen::Mixer => crate::studio::MIXER_ALONE,
        seat_screens::Screen::Lights => crate::studio::IGNITION,
        seat_screens::Screen::Video => crate::studio::VIDEO,
    }
}

/// `set`'s lineup, from the disk.
fn lineup_of(engine: &Engine, set: &SetlistId) -> Lineup {
    use setlist::SetlistStore as _;
    let store = engine.setlist_store();
    let kept = store.and_then(|store| store.setlists().get(set).map(|setlist| setlist.details.lineup.clone()));
    kept.unwrap_or_default()
}

/// Who's here changed or a second went by: whoever the lineup names sits
/// down, and this window's person's screen follows their seat.
pub(crate) fn sit(screen: &Screen, session: &Session) {
    let me = screen.studio().borrow().who().author;
    let (is_away, is_on_its_own) = match &screen.platform.hub {
        Some(hub) => {
            let hub = hub.borrow();
            (hub.is_away(), hub.is_on_its_own())
        }
        None => (true, screen.studio().borrow().is_on_its_own()),
    };
    let mut on_its_own = screen.on_its_own;
    if *on_its_own.peek() != is_on_its_own {
        on_its_own.set(is_on_its_own);
    }
    let opens = screen.seats.borrow_mut().move_to(session.seat_of(me.person));
    if let Some(opens) = opens.filter(|_| is_away) {
        crate::launcher::recall(screen, screenset(opens));
    }
    if is_away {
        return;
    }
    let Some(engine) = screen.platform.hub.as_ref().map(|hub| hub.borrow().engine().clone()) else {
        return;
    };
    let given = {
        let mut seats = screen.seats.borrow_mut();
        let set = crate::show_follow::open_set(&engine).map(SetlistId);
        if seats.see(set.clone(), session)
            && let Some(set) = set
        {
            let (tell, told) = std::sync::mpsc::channel();
            // Nobody waits for it once another set is open.
            let reader = std::thread::Builder::new().spawn(move || drop(tell.send(lineup_of(&engine, &set))));
            seats.reading = reader.is_ok().then_some(told);
        }
        let read = match seats.reading.as_ref().map(Receiver::try_recv) {
            Some(Ok(lineup)) => Some(lineup),
            None | Some(Err(TryRecvError::Empty)) => return,
            Some(Err(TryRecvError::Disconnected)) => None,
        };
        seats.reading = None;
        let Some(lineup) = read else { return };
        let given = seats.give(&lineup, session);
        seats.lineup = Some(lineup);
        given
    };
    let may_seat_others = session.check(me, Permission::Load).is_ok();
    for (person, seat) in given {
        if may_seat_others || person == me.person {
            let seat = Some(seat);
            screen.run_action(SessionAction::Seat { person, seat }.into());
        }
    }
}

/// Across the top of a window whose session isn't to be heard.
#[component]
pub(crate) fn OnYourOwnHere() -> Element {
    let screen: Screen = use_context();
    if !(screen.on_its_own)() {
        return rsx! {};
    }
    rsx! {
        div {
            "data-on-your-own": "",
            role: "status",
            style: "flex:none; padding:6px 20px; background:#f59e0b; color:#111214; font-size:16px; font-weight:600; line-height:1.25;",
            "On your own · joining again…"
        }
    }
}

/// One person here, as a row.
#[derive(Debug, Clone, PartialEq)]
struct Here {
    id: PersonId,
    name: String,
    seat: Option<Seat>,
}

fn here(session: &Session) -> Vec<Here> {
    let people = session.people().iter().filter(|person| person.kind == PersonKind::Human);
    people
        .map(|person| Here {
            id: person.id,
            name: person.name.clone(),
            seat: session.seat_of(person.id).cloned(),
        })
        .collect()
}

const CHOICE: &str = "width:180px; height:28px; padding:0 8px; border:1px solid #2a2c31; border-radius:5px; background:#26282d; color:#e8e9ec; font:inherit;";
const NAME: &str = "flex:1 1 0; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;";

#[component]
fn SeatRow(person: Here, offered: Vec<Seat>) -> Element {
    let screen: Screen = use_context();
    let at = match &person.seat {
        None => Some(0),
        Some(seat) => offered.iter().position(|one| one == seat).map(|n| n + 1),
    };
    let names = std::iter::once(NOBODYS).chain(offered.iter().map(|seat| seat.name.as_str()));
    let rows = components::choices(names, at);
    let id = person.id;
    let sit = use_callback(move |seat: Option<Seat>| screen.run_action(SessionAction::Seat { person: id, seat }.into()));
    let shown = person.seat.map_or_else(|| NOBODYS.to_owned(), |seat| seat.name);
    rsx! {
        div { class: "fts-w-line", "data-player": "{person.name}", style: "flex:none; gap:12px;",
            span { class: "fts-w-item-name", style: NAME, "{person.name}" }
            components::Dropdown {
                style: CHOICE,
                aria_label: "{person.name}'s seat",
                shown,
                rows,
                onpick: move |n: usize| sit.call(n.checked_sub(1).and_then(|n| offered.get(n).cloned())),
                onreset: move |()| sit.call(None),
            }
        }
    }
}

#[component]
fn ClickRow(click: PlayersClick) -> Element {
    let screen: Screen = use_context();
    let outputs = click.outputs;
    let set = use_callback(move |every: Every| screen.run_action(ClickAction::SetPlayersClick { outputs, every }.into()));
    let at = Every::ALL.iter().position(|every| *every == click.every);
    let first = outputs.start + 1;
    rsx! {
        div { class: "fts-w-line", "data-players-click": "{outputs.start}", style: "flex:none; gap:12px;",
            span { class: "fts-w-item-name", style: NAME, "{click.name}" }
            span { class: "fts-w-note", style: "flex:none;",
                if outputs.count > 1 { "Outputs {first} to {outputs.start + outputs.count}" } else { "Output {first}" }
            }
            components::Dropdown {
                style: CHOICE,
                aria_label: "{click.name}'s click",
                shown: click.every.words(),
                rows: components::choices(Every::ALL.map(Every::words), at),
                onpick: move |n: usize| if let Some(every) = Every::ALL.get(n) { set.call(*every) },
                onreset: move |()| set.call(Every::Auto),
            }
        }
    }
}

#[component]
pub(crate) fn PlayersHere() -> Element {
    let screen: Screen = use_context();
    let engine: Option<Arc<Engine>> = screen.platform.hub.as_ref().map(|hub| hub.borrow().engine().clone());
    let studio = screen.studio().clone();
    let first = here(&studio.borrow().session());
    let mut people = use_signal(|| first);
    let mut offered = use_signal(|| seat_screens::offered(&Lineup::default()));
    let mut clicks = use_signal(Vec::<PlayersClick>::new);
    use_future(move || {
        let (studio, engine) = (studio.clone(), engine.clone());
        async move {
            loop {
                let now = here(&studio.borrow().session());
                if *people.peek() != now {
                    people.set(now);
                }
                if let Some(engine) = engine.clone() {
                    let read = move || {
                        let set = crate::show_follow::open_set(&engine).map(SetlistId);
                        let lineup = set.map(|set| lineup_of(&engine, &set)).unwrap_or_default();
                        (seat_screens::offered(&lineup), engine.players_clicks())
                    };
                    if let Some((seats, heard)) = crate::packaging::apart(read).await {
                        if *offered.peek() != seats {
                            offered.set(seats);
                        }
                        if *clicks.peek() != heard {
                            clicks.set(heard);
                        }
                    }
                }
                futures_timer::Delay::new(Duration::from_millis(LOOKED_MS)).await;
            }
        }
    });
    rsx! {
        components::DropdownRoom { class: "fts-w-panel", style: "position:relative;", "data-players": "true",
            div { class: "fts-w-list-head", span { class: "fts-w-list-title", "Seats" } }
            div { class: "fts-w-lines",
                for person in people() {
                    SeatRow { key: "{person.id.0}", person, offered: offered() }
                }
                div { class: "fts-w-columns", style: "margin-top:12px;",
                    span { style: "flex:1 1 0;", "Click" }
                }
                if clicks.read().is_empty() {
                    div { class: "fts-w-none", "No click goes to outputs of a player alone" }
                }
                for click in clicks() {
                    ClickRow { key: "{click.outputs.start}-{click.outputs.count}", click }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use session::{Author, DeviceId, DeviceKind};

    fn joined(names: &[&str]) -> Session {
        let mut session = Session::default();
        for (n, name) in (1..).zip(names) {
            let by = Author {
                person: PersonId(n),
                device: DeviceId(1),
            };
            let join = SessionAction::Join {
                name: (*name).into(),
                kind: PersonKind::Human,
                role: session::Role::Member,
                device: DeviceKind::Browser,
                at_ms: 0.0,
            };
            session = session.apply(by, &join).expect("joins");
        }
        session
    }

    fn sits(session: &Session, person: u64, seat: Option<Seat>) -> Session {
        let person = PersonId(person);
        let by = Author {
            person,
            device: DeviceId(1),
        };
        session.apply(by, &SessionAction::Seat { person, seat }).expect("their own")
    }

    fn seat(id: &str) -> Seat {
        Seat {
            id: id.into(),
            name: id.into(),
        }
    }

    #[test]
    fn a_lineup_is_read_once_for_each_who_comes_and_getting_up_stays_so() {
        let mut seats = Seats::default();
        let set = Some(SetlistId("friday".into()));
        let session = joined(&["Ann"]);
        assert!(!Seats::default().see(None, &session), "no set, no lineup");
        assert!(seats.see(set.clone(), &session));
        assert!(!seats.see(set.clone(), &session), "read for them already");
        let both = joined(&["Ann", "Ben"]);
        assert!(seats.see(set.clone(), &both), "Ben came");

        let sat = sits(&both, 1, Some(seat("bass")));
        assert!(!seats.see(set.clone(), &sat));
        let up = sits(&sat, 1, None);
        assert!(!seats.see(set, &up));
        assert_eq!(seats.give(&Lineup::default(), &up), []);
        assert!(seats.seated.contains(&PersonId(1)), "had one: not given another");

        assert!(seats.see(Some(SetlistId("sunday".into())), &up), "another set's lineup");
    }

    #[test]
    fn a_screen_opens_when_the_seat_is_another_and_only_then() {
        let mut seats = Seats::default();
        assert_eq!(seats.move_to(None), None);
        assert_eq!(seats.move_to(Some(&seat("bass"))), Some(seat_screens::Screen::MusicStand));
        assert_eq!(seats.move_to(Some(&seat("bass"))), None, "what they opened since stays");
        assert_eq!(seats.move_to(Some(&seat("foh"))), Some(seat_screens::Screen::Mixer));
        assert_eq!(seats.move_to(None), None);
    }

    #[test]
    fn every_seats_screen_is_one_the_window_has() {
        let workspace = crate::studio::starting_workspace();
        for screen in [
            seat_screens::Screen::MusicStand,
            seat_screens::Screen::ChartAndLyrics,
            seat_screens::Screen::Charts,
            seat_screens::Screen::Mixer,
            seat_screens::Screen::Lights,
            seat_screens::Screen::Video,
        ] {
            let name = screenset(screen);
            assert!(workspace.screensets().iter().any(|set| set.name == name), "{name}");
        }
    }
}
