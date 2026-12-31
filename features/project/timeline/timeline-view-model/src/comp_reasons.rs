//! Why a best comp chose the take each phrase has, shown on the group's row
//! for as long as it's true: the takes there are as they were heard, and the
//! phrase still plays the one chosen.

use comping::{Choice, Marks, PhraseReason, Stretch, Why};
use item::Item;
use project::{ProjectState, lanes::Owner};
use track::TrackId;

use crate::editing_ui::inside;

/// What a best comp said of `group`, and the song it was worked out from.
#[derive(Clone, PartialEq)]
pub struct CompReport {
    pub group: TrackId,
    pub reasons: Vec<PhraseReason>,
    pub heard: ProjectState,
}

impl CompReport {
    /// Those of the reasons that hold in the song as it's `now`, in time
    /// order.
    #[must_use]
    pub fn that_hold(&self, now: &ProjectState) -> Vec<PhraseReason> {
        let mut tracks = inside(now, self.group);
        let before = inside(&self.heard, self.group);
        if tracks != before {
            return Vec::new();
        }
        tracks.push(self.group);
        let same = |stretch: Stretch| {
            let there = |song: &ProjectState, track| {
                let on_it = song.items.on(track).filter(|item| item.lane.is_some());
                let there = on_it.filter(|item| item.position < stretch.end && item.end() > stretch.start);
                there.map(|item| within(item, stretch)).collect::<Vec<_>>()
            };
            tracks.iter().all(|track| there(&self.heard, *track) == there(now, *track))
        };
        let holds = |reason: &&PhraseReason| tracks.iter().any(|track| plays(now, *track, reason)) && same(reason.stretch);
        self.reasons.iter().filter(holds).cloned().collect()
    }
}

/// What `stretch` has of `item`: the same however far it goes outside it.
fn within(item: &Item, stretch: Stretch) -> Item {
    // To the microsecond: a trim leaves the offset a rounding away.
    let rounded = |seconds: f64| (seconds * 1e6).round() / 1e6;
    let (start, end) = (item.position.max(stretch.start), item.end().min(stretch.end));
    let mut there = item.clone();
    if item.position < start {
        there.fade_in = item::Fade::default();
        there.snap_offset = 0.0;
    }
    if item.end() > end {
        there.fade_out = item::Fade::default();
    }
    there.offset = rounded(item.offset + (start - item.position) * item.rate);
    there.position = rounded(start);
    there.length = rounded(end - start);
    there
}

/// Whether `track` plays the take `reason` is about in its phrase.
fn plays(song: &ProjectState, track: TrackId, reason: &PhraseReason) -> bool {
    let comping = song.comping(Owner::Track(track));
    let Some(lane) = comping.lanes().iter().find(|lane| lane.name == reason.take.0) else {
        return false;
    };
    match comping.active() {
        Some(Choice::Lane(playing)) => playing == lane.id,
        Some(Choice::Comp(_)) => comping.active_comp().is_some_and(|comp| {
            // A seam moves a little off its phrase's edge, to be clear of the
            // hits: more than half of the phrase is the take's.
            let of = comp.areas.iter().filter(|area| area.lane == lane.id);
            let each = of.map(|area| (area.end.min(reason.stretch.end) - area.start.max(reason.stretch.start)).max(0.0));
            each.sum::<f64>() > (reason.stretch.end - reason.stretch.start) / 2.0
        }),
        None => false,
    }
}

/// A take as it's said: `Take 2` for one that's only a number.
#[must_use]
pub fn called(take: &comping::Take) -> String {
    if take.0.parse::<u64>().is_ok() {
        format!("Take {}", take.0)
    } else {
        take.0.clone()
    }
}

/// Of 100.
fn out_of(mark: f64) -> i64 {
    (mark * 100.0).round() as i64
}

/// The chip on a phrase: its take, and how it scored.
#[must_use]
pub fn chip(reason: &PhraseReason) -> String {
    format!("{} · {}", called(&reason.take), out_of(reason.score))
}

/// Why it's that take, in words.
#[must_use]
pub fn why(reason: &PhraseReason) -> String {
    let next = reason.next.as_ref().map(|next| called(&next.take));
    match (reason.why, next) {
        (Why::Tie, Some(next)) => format!("As good as {next}"),
        (Why::MainTake, Some(next)) => format!("The main take: {next} isn't clearly better"),
        (Why::OnlyTake, _) | (_, None) => "The only take to use here".into(),
        (Why::Best, Some(next)) => format!("Better than {next}"),
    }
}

/// The marks a take was judged by, in words: `Timing 91 · Pitch 80`.
#[must_use]
pub fn marks(marks: &Marks) -> String {
    let each = [
        ("Timing", marks.timing),
        ("Pitch", marks.pitch),
        ("Level", marks.level),
        ("Rating", marks.rating),
    ];
    let said = each
        .into_iter()
        .filter_map(|(what, mark)| Some(format!("{what} {}", out_of(mark?))));
    said.collect::<Vec<_>>().join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use comping::{Area, CompId, CompingAction, Lane, LaneId, NextBest, Take};
    use item::{ItemAction, ItemId};
    use project::{ProjectAction, lanes::LaneAction};
    use track::{Track, TrackAction};

    const KIT: TrackId = TrackId(1);
    const KICK: TrackId = TrackId(2);

    fn lane(action: CompingAction) -> ProjectAction {
        LaneAction {
            owner: Owner::Track(KICK),
            action,
        }
        .into()
    }

    fn applied(song: &ProjectState, actions: impl IntoIterator<Item = ProjectAction>) -> ProjectState {
        actions
            .into_iter()
            .fold(song.clone(), |song, action| song.apply(&action).expect("fits the song"))
    }

    fn reason(start: f64, take: &str, why: Why, next: Option<&str>) -> PhraseReason {
        let marks = Marks {
            timing: Some(0.914),
            pitch: Some(0.8),
            ..Marks::default()
        };
        PhraseReason {
            stretch: Stretch { start, end: start + 4.0 },
            take: Take(take.into()),
            why,
            score: 0.857,
            marks,
            next: next.map(|take| NextBest {
                take: Take(take.into()),
                score: 0.5,
                marks,
            }),
        }
    }

    /// A kit of one mic with two takes over 0 to 8 s, take 2 comped over the
    /// first four, and what was said of it.
    fn comped() -> (CompReport, ProjectState) {
        let mut kick = Track::new(KICK, "Kick");
        kick.parent = Some(KIT);
        let add = |track| ProjectAction::from(TrackAction::AddTrack { track });
        let item = |id, on| {
            let mut item = Item::new(ItemId(id), KICK, "audio", 0.0, 8.0);
            item.lane = Some(LaneId(on));
            ProjectAction::from(ItemAction::AddItem { item })
        };
        let set_up = [
            add(Track::new(KIT, "Kit")),
            add(kick),
            lane(CompingAction::AddLane {
                lane: Lane::new(LaneId(1), "1"),
                at: None,
            }),
            lane(CompingAction::AddLane {
                lane: Lane::new(LaneId(2), "2"),
                at: None,
            }),
            item(1, 1),
            item(2, 2),
            lane(CompingAction::CreateComp {
                id: CompId(1),
                name: "Auto".into(),
            }),
        ];
        let heard = applied(&ProjectState::default(), set_up);
        let area = |start, end, on| {
            lane(CompingAction::AddCompArea {
                comp: CompId(1),
                area: Area::new(start, end, LaneId(on)),
            })
        };
        let now = applied(&heard, [area(0.0, 3.9, 2), area(3.9, 8.0, 1)]);
        let report = CompReport {
            group: KIT,
            reasons: vec![reason(0.0, "2", Why::Best, Some("1")), reason(4.0, "1", Why::Tie, Some("2"))],
            heard,
        };
        (report, now)
    }

    fn held(report: &CompReport, now: &ProjectState) -> Vec<String> {
        report.that_hold(now).into_iter().map(|reason| reason.take.0).collect()
    }

    #[test]
    fn a_reason_holds_until_its_phrase_s_takes_change_or_another_plays() {
        let (report, now) = comped();
        assert_eq!(held(&report, &now), ["2", "1"]);

        // The take not chosen is cut short in the second phrase.
        let shorter = ItemAction::TrimItem {
            id: ItemId(2),
            start: 0.0,
            end: 6.0,
        };
        assert_eq!(held(&report, &applied(&now, [shorter.into()])), ["2"]);

        // Another take swiped over the first.
        let swiped = lane(CompingAction::AddCompArea {
            comp: CompId(1),
            area: Area::new(0.0, 3.9, LaneId(1)),
        });
        assert_eq!(held(&report, &applied(&now, [swiped])), ["1"]);

        // Before the comp was made there's nothing it says.
        assert!(held(&report, &report.heard).is_empty());
    }

    #[test]
    fn a_reason_is_said_with_its_take_its_marks_and_the_next_best() {
        let best = reason(0.0, "2", Why::Best, Some("1"));
        assert_eq!(chip(&best), "Take 2 · 86");
        assert_eq!(why(&best), "Better than Take 1");
        assert_eq!(marks(&best.marks), "Timing 91 · Pitch 80");
        assert_eq!(why(&reason(0.0, "2", Why::Tie, Some("Rough"))), "As good as Rough");
        assert_eq!(why(&reason(0.0, "2", Why::OnlyTake, None)), "The only take to use here");
        assert_eq!(
            why(&reason(0.0, "1", Why::MainTake, Some("2"))),
            "The main take: Take 2 isn't clearly better"
        );
    }
}
