//! Two and three people on one chart, over a network that is late, loses,
//! reorders and is cut, on a clock the test turns: the real document, host
//! and room, no sleeps and no sockets.

use std::collections::{BTreeMap, BTreeSet};

use carrier::{Carrier, CarrierError, Event, PeerId, Standing, To};
use chart::ChartAction;
use project::{HistoryAction, Project as _};
use session::chart_presence::{ChartPresence, ChartSelection};
use sync::SharedDocument as _;

use super::*;

/// A network that is late by up to `late` ms (so what's sent is reordered),
/// loses one message in `loses`, and cuts whoever is told to.
#[derive(Clone, Default)]
struct Rough(Arc<Mutex<Net>>);

#[derive(Default)]
struct Net {
    now: f64,
    late: u64,
    loses: u64,
    random: u64,
    lost: u32,
    here: BTreeSet<PeerId>,
    /// On their way: when each arrives, to whom.
    flying: Vec<(f64, PeerId, Event)>,
    inboxes: BTreeMap<PeerId, Vec<Event>>,
}

impl Net {
    fn random(&mut self, below: u64) -> u64 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        self.random % below.max(1)
    }
}

impl Rough {
    fn new(late: u64, loses: u64) -> Rough {
        Rough(Arc::new(Mutex::new(Net {
            late,
            loses,
            random: 0x5EED,
            ..Net::default()
        })))
    }

    fn net(&self) -> std::sync::MutexGuard<'_, Net> {
        self.0.lock().expect("the network")
    }

    fn connect(&self, me: PeerId) {
        let mut net = self.net();
        let there: Vec<PeerId> = net.here.iter().copied().collect();
        for peer in there {
            net.inboxes.entry(peer).or_default().push(Event::Joined { peer: me });
            net.inboxes.entry(me).or_default().push(Event::Joined { peer });
        }
        net.here.insert(me);
    }

    fn cut(&self, me: PeerId) {
        let mut net = self.net();
        net.here.remove(&me);
        net.flying
            .retain(|(_, to, event)| *to != me && !matches!(event, Event::Received { from, .. } if *from == me));
        let there: Vec<PeerId> = net.here.iter().copied().collect();
        for peer in there {
            net.inboxes.entry(peer).or_default().push(Event::Left { peer: me });
            net.inboxes.entry(me).or_default().push(Event::Left { peer });
        }
    }

    fn turn(&self, now: f64) {
        let mut net = self.net();
        net.now = now;
        let (mut due, flying): (Vec<_>, Vec<_>) = std::mem::take(&mut net.flying).into_iter().partition(|(at, ..)| *at <= now);
        net.flying = flying;
        due.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, to, event) in due {
            net.inboxes.entry(to).or_default().push(event);
        }
    }
}

struct Wire(PeerId, Rough);

impl Carrier for Wire {
    fn me(&self) -> PeerId {
        self.0
    }
    fn peers(&self) -> Vec<PeerId> {
        let net = self.1.net();
        if net.here.contains(&self.0) {
            net.here.iter().copied().filter(|peer| *peer != self.0).collect()
        } else {
            Vec::new()
        }
    }
    fn max_message(&self) -> usize {
        carrier::SMALLEST_MAX_MESSAGE
    }
    fn send(&self, to: To, bytes: Vec<u8>) -> Result<(), CarrierError> {
        let peers = self.peers();
        let to = match to {
            To::Everyone => peers,
            To::Peer(peer) if peers.contains(&peer) => vec![peer],
            To::Peer(peer) => return Err(CarrierError::NoSuchPeer { peer }),
        };
        let mut net = self.1.net();
        for peer in to {
            let loses = net.loses;
            if loses > 0 && net.random(loses) == 0 {
                net.lost += 1;
                continue;
            }
            let late = net.late;
            let at = net.now + net.random(late + 1) as f64;
            let event = Event::Received {
                from: self.0,
                bytes: bytes.clone(),
            };
            net.flying.push((at, peer, event));
        }
        Ok(())
    }
    fn receive(&self) -> Vec<Event> {
        self.1.net().inboxes.remove(&self.0).unwrap_or_default()
    }
}

/// Everyone on one network, and its clock.
struct Table {
    network: Rough,
    now: f64,
    people: Vec<Together>,
    /// What the node says of whoever came in by a link.
    vouched: Arc<Mutex<BTreeMap<PeerId, Standing>>>,
}

fn someone(number: u64, edits: bool) -> Person {
    Person {
        name: format!("Person {number}"),
        author: session::Author {
            person: session::PersonId(number),
            device: session::DeviceId(100 + number),
        },
        device: session::DeviceKind::Desktop,
        edits,
        keeps: edits,
    }
}

impl Table {
    fn new(late: u64, loses: u64) -> Table {
        Table {
            network: Rough::new(late, loses),
            now: 1_000.0,
            people: Vec::new(),
            vouched: Arc::default(),
        }
    }

    fn opens(&mut self, file: &ProjectState, edits: bool) -> usize {
        self.comes(file, &someone(self.people.len() as u64 + 1, edits), Standing::Member)
    }

    /// `person` opens it, let in as `standing` says, whatever their app thinks.
    fn comes(&mut self, file: &ProjectState, person: &Person, standing: Standing) -> usize {
        let together = Together::open(file, person, self.now).expect("a document");
        let me = PeerId(person.author.peer());
        self.network.connect(me);
        let vouched = self.vouched.clone();
        vouched.lock().expect("who came by a link").insert(me, standing);
        let standings = move |peer: PeerId| vouched.lock().expect("who came by a link").get(&peer).copied().unwrap_or_default();
        together.enter(Arc::new(Wire(me, self.network.clone())), Arc::new(standings), self.now);
        self.people.push(together);
        self.people.len() - 1
    }

    fn peer(&self, who: usize) -> PeerId {
        PeerId(self.people[who].me.peer())
    }

    fn after(&mut self, ms: u64) {
        for _ in 0..ms.div_ceil(50) {
            self.now += 50.0;
            self.network.turn(self.now);
            for person in &self.people {
                person.step(self.now);
            }
        }
    }

    fn state(&self, who: usize) -> ProjectState {
        self.people[who].room.song().state()
    }

    fn text(&self, who: usize) -> String {
        session_text::to_text(&self.state(who))
    }

    fn chord(&self, who: usize, bar: u32, beat: u32, chord: &str) {
        let actions = session_chart::edit(&self.state(who), &at(bar, beat, chord)).expect("the chart takes it");
        self.people[who].room.song().execute_all(actions).expect("the song takes it");
    }

    fn does(&self, who: usize, edit: &ChartAction) {
        let actions = session_chart::edit(&self.state(who), edit).expect("the chart takes it");
        self.people[who].room.song().execute_all(actions).expect("the song takes it");
    }

    /// `who` finds the file as `file`, changed outside the room, and takes that in.
    fn outside(&self, who: usize, file: &ProjectState) {
        let room = &self.people[who].room;
        let (_, actions) = keyflow_drive::merge(&room.base(), &self.state(who), &session_text::to_text(file)).expect("it can be");
        room.song().execute_all(actions).expect("taken in");
        room.took_in(file, self.peer(who).0);
    }

    /// Everyone's song is the same; the chart's text of it.
    fn agreed(&self) -> String {
        let first = self.text(0);
        for who in 1..self.people.len() {
            assert_eq!(self.text(who), first, "person {} and person 1", who + 1);
        }
        chart(&self.state(0))
    }

    fn keepers(&self) -> Vec<usize> {
        (0..self.people.len()).filter(|who| self.people[*who].room.keeps()).collect()
    }
}

fn at(bar: u32, beat: u32, chord: &str) -> ChartAction {
    ChartAction::SetChord {
        bar,
        beat,
        chord: chord.to_owned(),
    }
}

fn chart(song: &ProjectState) -> String {
    session_chart::text_of(song, &session_chart::open(song).expect("a chart"))
}

fn song() -> ProjectState {
    keyflow_drive::new_song(
        "A Song",
        |_| "#C 120bpm 4/4\n\nVS 4\nC\nF\nG\nC\n\nCH 4\nF\nG\nC\nC\n".to_owned(),
        |_| false,
    )
    .expect("a song")
    .held
    .state
}

fn edited(song: &ProjectState, bar: u32, chord: &str) -> ProjectState {
    song.apply_all(&session_chart::edit(song, &at(bar, 1, chord)).expect("the chart takes it"))
        .expect("the song takes it")
}

#[test]
fn one_file_opened_twice_is_one_history() {
    let make = copies(Arc::default());
    let (a, b) = (
        song_room::seed(&*make, &song()).expect("a"),
        song_room::seed(&*make, &song()).expect("b"),
    );
    assert_eq!(a.tag, b.tag, "the same name");
    let copy = make(1);
    copy.shared.receive(a.change).expect("the one");
    let had = copy.shared.version();
    copy.shared.receive(b.change).expect("and the other");
    assert_eq!(copy.shared.version(), had, "nothing new in it");
    let other = song_room::seed(&*make, &edited(&song(), 1, "Am")).expect("c");
    assert_ne!(a.tag, other.tag);
}

#[test]
fn two_edit_at_once_and_each_undoes_only_their_own() {
    let mut table = Table::new(0, 0);
    let (ann, bob) = (table.opens(&song(), true), table.opens(&song(), true));
    table.after(2_000);
    table.chord(ann, 1, 1, "Am");
    table.chord(bob, 3, 1, "Em");
    table.after(500);
    let both = table.agreed();
    assert!(both.contains("Am") && both.contains("Em"), "{both}");
    table.people[ann]
        .room
        .song()
        .execute(ProjectAction::History(HistoryAction::Undo))
        .expect("Ann's step");
    table.after(500);
    let left = table.agreed();
    assert!(!left.contains("Am") && left.contains("Em"), "Bob's stays: {left}");
    let again = table.people[ann].room.song().execute(ProjectAction::History(HistoryAction::Undo));
    assert!(again.is_err(), "Bob's step isn't Ann's to undo");
}

#[test]
fn three_edit_over_a_late_and_lossy_network_and_end_with_one_song() {
    let mut table = Table::new(400, 5);
    for _ in 0..3 {
        table.opens(&song(), true);
    }
    table.after(3_000);
    for (round, chord) in ["Am", "Dm", "Em", "Bb", "Gm"].iter().enumerate() {
        for who in 0..3 {
            table.chord(who, (round + who * 3) as u32 % 8 + 1, 1, chord);
        }
        table.after(300);
    }
    table.after(30_000);
    assert!(table.network.net().lost > 0, "something was lost");
    table.agreed();
    assert_eq!(table.keepers().len(), 1, "one writes the file");
}

#[test]
fn the_same_bar_at_the_same_moment_is_one_song_that_still_reads() {
    let mut table = Table::new(200, 0);
    let (ann, bob) = (table.opens(&song(), true), table.opens(&song(), true));
    table.after(2_000);
    table.chord(ann, 2, 1, "Am");
    table.chord(bob, 2, 3, "Em");
    table.after(3_000);
    let one = table.agreed();
    assert!(one.contains("Am") || one.contains("Em"), "{one}");
    table.chord(ann, 2, 1, "Dm");
    table.chord(bob, 2, 1, "Bb");
    table.after(3_000);
    let one = table.agreed();
    assert!(one.contains("Dm") != one.contains("Bb"), "one of the two, the same for both: {one}");
    // And it can be edited on.
    table.chord(bob, 4, 1, "Gm");
    table.after(1_000);
    assert!(table.agreed().contains("Gm"));
}

#[test]
fn edits_made_with_no_connection_are_joined_when_it_is_back() {
    let mut table = Table::new(100, 0);
    let (ann, bob) = (table.opens(&song(), true), table.opens(&song(), true));
    table.after(3_000);
    let bobs = table.peer(bob);
    table.network.cut(bobs);
    table.after(10_000);
    assert_eq!(table.keepers().len(), 2, "each looks after their own meanwhile");
    assert!(
        table.people[ann].live(Arc::new(|| 0.0), Arc::new(())).others().is_empty(),
        "Bob is gone from Ann's"
    );
    table.chord(ann, 1, 1, "Am");
    table.chord(bob, 5, 1, "Em");
    table.after(1_000);
    table.network.connect(bobs);
    table.after(5_000);
    let both = table.agreed();
    assert!(both.contains("Am") && both.contains("Em"), "{both}");
    assert_eq!(table.keepers().len(), 1);
    table.people[bob]
        .room
        .song()
        .execute(ProjectAction::History(HistoryAction::Undo))
        .expect("still Bob's to undo");
    table.after(1_000);
    let left = table.agreed();
    assert!(left.contains("Am") && !left.contains("Em"), "{left}");
}

/// Ann's window is open since before the file was written again; Bob opens
/// the newer file, and has edited it before they meet.
#[test]
fn a_newer_file_and_an_older_window_are_one_history_with_both_ones_changes() {
    let mut table = Table::new(100, 0);
    let ann = table.opens(&song(), true);
    table.after(2_000);
    table.chord(ann, 1, 1, "Am");
    let written = table.state(ann);
    table.people[ann].room.wrote(&written);
    let anns = table.peer(ann);
    table.network.cut(anns);
    table.after(1_000);
    let bob = table.opens(&written, true);
    table.chord(bob, 5, 1, "Em");
    table.chord(ann, 3, 1, "Dm");
    table.network.connect(anns);
    table.after(6_000);
    let all = table.agreed();
    assert_eq!(
        [all.matches("Am").count(), all.matches("Dm").count(), all.matches("Em").count()],
        [1, 1, 1],
        "each once: {all}"
    );
    assert_eq!(table.people[ann].room.tag(), table.people[bob].room.tag());
    table.chord(bob, 7, 1, "Bb");
    table.after(1_000);
    assert!(table.agreed().contains("Bb"), "and they go on together");
}

/// Both changed one chord apart from each other, from two histories: neither
/// is thrown away.
#[test]
fn changes_that_cannot_be_joined_stay_as_they_are_out_of_the_room() {
    let mut table = Table::new(0, 0);
    let ann = table.opens(&song(), true);
    let file = edited(&song(), 8, "Gm");
    table.after(100);
    // Another app wrote the file, and Ann's window took that in.
    table.people[ann]
        .room
        .song()
        .execute_all(session_text::import(&session_text::to_text(&file), &table.state(ann)).expect("reads"))
        .expect("taken in");
    table.people[ann].room.took_in(&file, 1);
    let anns = table.peer(ann);
    table.network.cut(anns);
    let bob = table.opens(&file, true);
    table.chord(ann, 1, 1, "Am");
    table.chord(bob, 1, 1, "Em");
    let bobs = table.text(bob);
    table.network.connect(anns);
    table.after(5_000);
    assert!(table.people[bob].room.is_apart());
    assert_eq!(table.text(bob), bobs, "Bob's is as Bob left it");
    assert!(chart(&table.state(ann)).contains("Am"));
}

/// The file changed outside: the one who was away had made that very change.
#[test]
fn a_change_from_outside_is_never_had_twice() {
    let mut table = Table::new(50, 0);
    let (ann, bob) = (table.opens(&song(), true), table.opens(&song(), true));
    table.after(3_000);
    let bobs = table.peer(bob);
    table.network.cut(bobs);
    table.after(7_000);
    table.chord(bob, 2, 1, "Em");
    let written = table.state(bob);
    table.people[bob].room.wrote(&written);
    // Ann finds Bob's file, and takes the change in as one from outside.
    table.people[ann]
        .room
        .song()
        .execute_all(session_text::import(&session_text::to_text(&written), &table.state(ann)).expect("reads"))
        .expect("taken in");
    table.people[ann].room.took_in(&written, 1);
    table.chord(bob, 6, 1, "Dm");
    table.network.connect(bobs);
    table.after(6_000);
    let all = table.agreed();
    assert_eq!([all.matches("Em").count(), all.matches("Dm").count()], [1, 1], "{all}");
}

#[test]
fn whoever_keeps_the_file_hands_it_on_with_what_it_wrote() {
    let mut table = Table::new(100, 0);
    let people = [table.opens(&song(), true), table.opens(&song(), true), table.opens(&song(), false)];
    table.after(4_000);
    let keeper = table.keepers();
    assert_eq!(keeper.len(), 1);
    let keeper = keeper[0];
    let other = people
        .into_iter()
        .find(|who| *who != keeper && *who != 2)
        .expect("the other editor");
    assert!(!table.people[other].keeper.is_here());
    assert!(table.people[other].keeper.with().is_some_and(|name| name.starts_with("Person")));
    table.chord(other, 2, 1, "Am");
    assert!(!table.people[other].room.is_handed_over());
    table.after(3_000);
    assert_eq!(table.text(other), table.text(keeper), "heard");
    assert!(
        !table.people[other].room.is_handed_over(),
        "but not written: the keeper may go before it is"
    );
    let written = table.state(keeper);
    table.people[keeper].room.writes(&written);
    table.after(3_000);
    assert!(!table.people[other].room.is_handed_over(), "nor while it's being written");
    table.chord(other, 6, 1, "Dm");
    table.after(1_000);
    table.people[keeper].room.wrote(&written);
    table.after(3_000);
    assert!(!table.people[other].room.is_handed_over(), "what came after that write isn't in it");
    let written = table.state(keeper);
    table.people[keeper].room.writes(&written);
    table.people[keeper].room.wrote(&written);
    table.after(3_000);
    assert!(table.people[other].room.is_handed_over());
    // Changed and undone, the file has it as it is: nothing will be written.
    table.chord(other, 6, 1, "Gm");
    let undo = ProjectAction::History(HistoryAction::Undo);
    table.people[other].room.song().execute(undo).expect("undone");
    assert!(!table.people[other].room.is_handed_over());
    table.after(5_000);
    assert!(table.people[other].room.is_handed_over());
    assert!(table.people[other].room.includes(&session_text::to_text(&written)));
    table.network.cut(table.peer(keeper));
    table.after(8_000);
    assert!(table.people[other].room.keeps() && table.people[other].keeper.is_here());
    assert!(!table.people[2].room.keeps(), "who only looks on never writes it");
}

/// The room wrote the file twice, and somebody outside put the first version
/// back: that is a change to take in, not one everybody had.
#[test]
fn a_version_put_back_from_outside_is_taken_in_by_everyone() {
    let mut table = Table::new(100, 0);
    let (ann, bob) = (table.opens(&song(), true), table.opens(&song(), true));
    table.after(4_000);
    let keeper = table.keepers()[0];
    let other = if keeper == ann { bob } else { ann };
    let writes = |table: &mut Table| {
        let written = table.state(keeper);
        table.people[keeper].room.writes(&written);
        table.people[keeper].room.wrote(&written);
        table.after(3_000);
        written
    };
    table.chord(keeper, 1, 1, "Am");
    let first = writes(&mut table);
    table.chord(keeper, 2, 1, "Em");
    let second = writes(&mut table);
    let holds = |table: &Table, who: usize, file: &ProjectState| table.people[who].room.includes(&session_text::to_text(file));
    for who in [keeper, other] {
        assert!(holds(&table, who, &second) && !holds(&table, who, &first), "person {}", who + 1);
    }
    let tag = table.people[keeper].room.tag();
    table.outside(keeper, &first);
    table.chord(other, 6, 1, "Dm");
    table.after(3_000);
    let now = table.agreed();
    assert!(now.contains("Am") && now.contains("Dm") && !now.contains("Em"), "{now}");
    assert_eq!(table.people[other].room.tag(), tag, "still one history");
    let third = writes(&mut table);
    for who in [keeper, other] {
        assert!(holds(&table, who, &third) && !holds(&table, who, &second), "person {}", who + 1);
    }
    // What was written and then undone is the newest again, though it was there before.
    table.chord(keeper, 2, 1, "Em");
    writes(&mut table);
    let undo = ProjectAction::History(HistoryAction::Undo);
    table.people[keeper].room.song().execute(undo).expect("undone");
    let again = writes(&mut table);
    assert_eq!(session_text::to_text(&again), session_text::to_text(&third));
    for who in [keeper, other] {
        assert!(holds(&table, who, &again), "person {}", who + 1);
    }
}

#[test]
fn everyone_is_seen_by_name_colour_and_place_until_they_leave() {
    let mut table = Table::new(100, 0);
    let (ann, bob) = (table.opens(&song(), true), table.opens(&song(), true));
    table.after(3_000);
    let now = table.now;
    let live = |who: usize| table.people[who].live(Arc::new(move || now), Arc::new(()));
    live(bob).say(ChartPresence {
        selected: ChartSelection::Bar { bar: 3 },
        ..ChartPresence::default()
    });
    let seen = live(ann);
    table.after(2_500);
    let others = seen.others();
    assert_eq!(others.len(), 1);
    assert_eq!(
        (others[0].name.as_str(), others[0].chart.selected),
        ("Person 2", ChartSelection::Bar { bar: 3 })
    );
    assert_ne!(Some(others[0].hue), seen.my_hue());
    table.people[bob].leave();
    let bobs = table.peer(bob);
    table.network.cut(bobs);
    table.after(8_000);
    assert!(seen.others().is_empty());
}

/// Each does their part of `edits` at one moment, and the chart is one both know.
fn at_once(edits: [ChartAction; 2]) -> String {
    let mut table = Table::new(100, 0);
    let people = [table.opens(&song(), true), table.opens(&song(), true)];
    table.after(2_000);
    for (who, edit) in people.into_iter().zip(edits) {
        let actions = session_chart::edit(&table.state(who), &edit).expect("the chart takes it");
        table.people[who].room.song().execute_all(actions).expect("the song takes it");
    }
    table.after(2_000);
    table.agreed()
}

#[test]
fn a_chord_put_in_while_a_later_bar_changes_moves_nothing() {
    let both = at_once([at(1, 3, "Bb"), at(6, 1, "Em")]);
    assert_eq!(both, chart(&edited_twice(at(1, 3, "Bb"), at(6, 1, "Em"))));
}

#[test]
fn bars_put_in_while_a_later_bar_changes_move_it_along() {
    let bars = || ChartAction::InsertBars {
        before: 2,
        bars: "Dm\nGm".into(),
    };
    let both = at_once([bars(), at(6, 1, "Em")]);
    assert_eq!(both, chart(&edited_twice(at(6, 1, "Em"), bars())));
}

#[test]
fn bars_put_in_two_sections_at_once_are_both_there() {
    let (one, other) = (
        || ChartAction::InsertBars {
            before: 2,
            bars: "Dm".into(),
        },
        || ChartAction::InsertBars {
            before: 7,
            bars: "Bb\nGm".into(),
        },
    );
    assert_eq!(at_once([one(), other()]), chart(&edited_twice(other(), one())));
}

#[test]
fn an_undo_after_a_chart_was_joined_takes_back_only_its_own() {
    let mut table = Table::new(100, 0);
    let (ann, bob) = (table.opens(&song(), true), table.opens(&song(), true));
    table.after(2_000);
    table.chord(ann, 1, 3, "Bb");
    table.chord(bob, 6, 1, "Em");
    table.after(2_000);
    table.people[ann]
        .room
        .song()
        .execute(ProjectAction::History(HistoryAction::Undo))
        .expect("Ann's step");
    table.after(1_000);
    assert_eq!(table.agreed(), chart(&edited(&song(), 6, "Em")));
    table.chord(bob, 2, 1, "Dm");
    table.after(1_000);
    let on = table.agreed();
    assert!(on.contains("Dm") && on.contains("Em") && !on.contains("Bb"), "{on}");
}

#[test]
fn one_section_changed_by_both_at_once_has_both_changes() {
    let bars = || ChartAction::InsertBars {
        before: 2,
        bars: "Dm\nGm".into(),
    };
    assert_eq!(at_once([bars(), at(4, 1, "Em")]), chart(&edited_twice(at(4, 1, "Em"), bars())));
}

/// The chart's text as someone typed it, several bars a line, stays as it is
/// until an edit, and two first edits at once don't rewrite it twice.
#[test]
fn a_chart_typed_in_a_form_of_its_own_keeps_it_until_it_is_edited() {
    let typed = "A Song - Someone\n120bpm 4/4 #C\n\nVS\nC F | G C\n\nCH\nF G C C\n";
    let file = song()
        .apply_all(&session_chart::edit(&song(), &ChartAction::SetChartText { text: typed.into() }).expect("it reads"))
        .expect("the song takes it");
    let mut table = Table::new(100, 0);
    let (ann, bob) = (table.opens(&file, true), table.opens(&file, true));
    table.after(2_000);
    assert_eq!(session_text::to_text(&table.state(ann)), session_text::to_text(&file));
    table.chord(ann, 2, 1, "Am");
    table.chord(bob, 5, 1, "Em");
    table.after(2_000);
    let once = [at(2, 1, "Am"), at(5, 1, "Em")].iter().fold(file, |song, edit| {
        song.apply_all(&session_chart::edit(&song, edit).expect("the chart takes it"))
            .expect("the song takes it")
    });
    assert_eq!(table.agreed(), chart(&once));
}

/// The song with both done one after the other.
fn edited_twice(first: ChartAction, then: ChartAction) -> ProjectState {
    [first, then].iter().fold(song(), |song, edit| {
        song.apply_all(&session_chart::edit(&song, edit).expect("the chart takes it"))
            .expect("the song takes it")
    })
}

/// Someone's change from outside, taken in by whoever keeps the file: both go
/// on hearing each other.
#[test]
fn a_change_from_outside_leaves_everyone_together() {
    let mut table = Table::new(50, 0);
    let (ann, bob) = (table.opens(&song(), true), table.opens(&song(), true));
    table.after(3_000);
    let file = edited(&song(), 8, "Gm");
    table.outside(ann, &file);
    table.after(3_000);
    table.chord(ann, 1, 1, "Am");
    table.chord(bob, 3, 1, "Em");
    table.after(1_000);
    let all = table.agreed();
    assert!(["Gm", "Am", "Em"].iter().all(|chord| all.contains(chord)), "{all}");
}

/// Two who each believe the file theirs to keep take one change in.
#[test]
fn a_change_from_outside_taken_in_by_two_is_there_once() {
    let mut table = Table::new(50, 0);
    let (ann, bob) = (table.opens(&song(), true), table.opens(&song(), true));
    table.after(3_000);
    let file = edited_twice(bars_before(2), at(1, 1, "Bb"));
    table.outside(ann, &file);
    table.outside(bob, &file);
    table.after(10_000);
    assert_eq!(table.agreed(), chart(&file));
}

/// A window opened again before its last change was written has done that
/// change again, and the others have it already.
#[test]
fn a_change_done_again_by_a_window_opened_again_is_there_once() {
    let mut table = Table::new(50, 0);
    let (ann, bob) = (table.opens(&song(), true), table.opens(&song(), true));
    table.after(3_000);
    table.does(ann, &bars_before(2));
    table.after(1_000);
    let left = table.peer(ann);
    table.network.cut(left);
    let again = table.opens(&song(), true);
    table.does(again, &bars_before(2));
    table.people[again].room.began_changed(7);
    table.after(10_000);
    assert_eq!(table.text(again), table.text(bob));
    assert_eq!(chart(&table.state(bob)), chart(&table.state(ann)));
}

/// Two of one history, one of them with a change, meet an older one: it's
/// done again there once, not by each.
#[test]
fn two_that_come_to_an_older_history_bring_their_change_once() {
    let mut table = Table::new(50, 0);
    let old = table.opens(&song(), true);
    table.after(2_000);
    let away = table.peer(old);
    let file = edited(&song(), 8, "Gm");
    table.outside(old, &file);
    table.people[old].room.wrote(&file);
    table.network.cut(away);
    let (ann, bob) = (table.opens(&file, true), table.opens(&file, true));
    table.after(3_000);
    table.does(ann, &bars_before(2));
    table.after(1_000);
    let one = chart(&table.state(ann));
    table.network.connect(away);
    table.after(20_000);
    assert_eq!(table.agreed(), one);
    table.chord(bob, 1, 1, "Am");
    table.after(1_000);
    assert!(table.agreed().contains("Am"));
}

/// Whoever turns out to be allowed only to look leaves the file to another.
#[test]
fn a_file_refused_to_its_keeper_is_kept_by_another() {
    let mut table = Table::new(0, 0);
    let (ann, bob) = (table.opens(&song(), true), table.opens(&song(), true));
    table.after(3_000);
    let keeper = table.keepers()[0];
    table.people[keeper].room.may_only_look();
    table.after(3_000);
    assert_eq!(table.keepers(), [if keeper == ann { bob } else { ann }]);
}

/// A chart two joined, with a section each, takes the next edit as any does.
#[test]
fn a_joined_chart_takes_the_next_edit() {
    let mut table = Table::new(100, 0);
    let (ann, bob) = (table.opens(&song(), true), table.opens(&song(), true));
    table.after(2_000);
    table.does(ann, &bars_before(2));
    table.does(bob, &bars_before(7));
    table.after(2_000);
    let joined = table.state(ann);
    let next = bars_before(3);
    let expected = joined
        .apply_all(&session_chart::edit(&joined, &next).expect("the chart takes it"))
        .expect("the song takes it");
    table.does(ann, &next);
    table.after(2_000);
    assert_eq!(table.agreed(), chart(&expected));
}

fn bars_before(before: u32) -> ChartAction {
    ChartAction::InsertBars {
        before,
        bars: "Dm\nGm".into(),
    }
}

/// Someone let in by an edit link, as their own app has them.
fn guest(number: u64) -> Person {
    Person {
        keeps: false,
        ..someone(number, true)
    }
}

#[test]
fn a_view_link_changes_nothing_whatever_its_holders_app_says() {
    let mut table = Table::new(40, 0);
    // First in, and an app that takes itself for a member's.
    table.comes(&song(), &someone(1, true), Standing::Looks);
    table.after(4_000);
    let member = table.opens(&song(), true);
    table.after(4_000);
    table.chord(0, 1, 1, "Am");
    table.chord(member, 6, 1, "Dm");
    table.after(6_000);
    assert_eq!(
        table.text(member),
        session_text::to_text(&edited(&song(), 6, "Dm")),
        "only the member's own"
    );
    assert!(chart(&table.state(0)).contains("Dm"), "who looks on sees it change");
    assert!(table.people[member].room.keeps(), "the file is the member's to write");
    let session = table.people[member].host.session();
    let seen: Vec<_> = session.people().iter().map(|person| (person.name.as_str(), person.role)).collect();
    assert!(seen.contains(&("Person 1 (guest)", session::Role::Guest)), "{seen:?}");
}

#[test]
fn an_edit_link_edits_with_the_others_and_never_keeps_the_file() {
    let mut table = Table::new(200, 6);
    // Lower than the member, whose place it would be to write the file.
    let link = table.comes(&song(), &guest(1), Standing::Edits);
    let member = table.opens(&song(), true);
    table.after(6_000);
    assert_eq!(table.keepers(), [member]);
    table.chord(link, 1, 1, "Am");
    table.chord(member, 1, 3, "Dm");
    table.after(12_000);
    let both = table.agreed();
    assert!(both.contains("Am") && both.contains("Dm"), "{both}");
    // Away, both go on; back, it's one chart, and the guest undoes only their own.
    let away = table.peer(link);
    table.network.cut(away);
    table.chord(link, 2, 1, "Bdim");
    table.chord(member, 7, 1, "Em");
    table.after(4_000);
    table.network.connect(away);
    table.after(12_000);
    let joined = table.agreed();
    assert!(joined.contains("Bdim") && joined.contains("Em"), "{joined}");
    table.people[link]
        .room
        .song()
        .execute(ProjectAction::History(HistoryAction::Undo))
        .expect("undone");
    table.after(12_000);
    let undone = table.agreed();
    assert!(
        !undone.contains("Bdim") && undone.contains("Em") && undone.contains("Am"),
        "{undone}"
    );
    // The member gone, nobody writes it: the guest is told so.
    let gone = table.peer(member);
    table.network.cut(gone);
    table.after(8_000);
    assert!(!table.people[link].room.keeps() && table.people[link].room.keeper().is_none());
}

#[test]
fn a_guest_is_nobody_else() {
    let mut table = Table::new(0, 0);
    let member = table.opens(&song(), true);
    let other = table.opens(&song(), true);
    // Come at the same moment. Another device of the first person's, by their own word.
    let mut posing = someone(3, true);
    posing.author.person = session::PersonId(1);
    posing.name = "Somebody".to_owned();
    table.comes(&song(), &posing, Standing::Edits);
    table.after(6_000);
    let session = table.people[other].host.session();
    let first = session
        .devices()
        .iter()
        .filter(|device| device.author.person == session::PersonId(1));
    assert_eq!(first.map(|device| device.author).collect::<Vec<_>>(), [table.people[member].me]);
    let mut names: Vec<&str> = session.people().iter().map(|person| person.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["Person 1", "Person 2", "Somebody (guest)"]);
}

#[test]
fn a_guest_signs_only_their_own_changes() {
    let mut table = Table::new(0, 0);
    let member = table.opens(&song(), true);
    let other = table.opens(&song(), true);
    table.after(4_000);
    let from = PeerId(777_000);
    let song = table.people[other].room.song();
    // Changes signed with the member's number, which only the member makes.
    let forged = copies(Arc::default())(table.peer(member).0);
    let start = song_room::seed(&*copies(Arc::default()), &self::song()).expect("a start").change;
    forged.shared.receive(start.clone()).expect("the same start");
    let edit = session_chart::edit(&forged.project.state(), &at(1, 1, "Am")).expect("an edit");
    forged.project.execute_all(edit.clone()).expect("done");
    let update = forged
        .shared
        .updates_since(song.version())
        .expect("a change")
        .expect("something new");
    assert!(!song.adds_only(&update, from));
    assert!(song.adds_only(&update, table.peer(member)));
    // The same as their own, also on a copy made after another.
    let own = copies(Arc::default())(from.0 + 2);
    own.shared.receive(start).expect("the same start");
    own.project.execute_all(edit).expect("done");
    let update = own.shared.updates_since(song.version()).expect("a change").expect("something new");
    assert!(song.adds_only(&update, from));
    assert!(!song.adds_only(&sync::Update(vec![1, 2, 3]), from), "no change at all");
}

#[test]
fn a_guest_coming_and_going_keeps_nobody_from_saving() {
    let mut table = Table::new(0, 0);
    let member = table.opens(&song(), true);
    let link = table.comes(&song(), &guest(2), Standing::Looks);
    let peer = table.peer(link);
    for _ in 0..8 {
        table.network.cut(peer);
        table.after(500);
        table.network.connect(peer);
        table.after(500);
    }
    let room = &table.people[member].room;
    assert!(room.is_settled() && room.keeps());
}

/// One member after another, each gone as the next comes, for a minute.
#[test]
fn newcomers_without_end_keep_nobody_from_deciding() {
    let mut table = Table::new(0, 0);
    let first = table.opens(&song(), true);
    let mut settled = 0;
    for _ in 0..60 {
        let next = table.opens(&song(), true);
        table.after(1_000);
        settled += u32::from(table.people[first].room.is_settled());
        table.network.cut(table.peer(next));
    }
    assert!(settled > 30, "settled {settled} seconds of 60");
}
