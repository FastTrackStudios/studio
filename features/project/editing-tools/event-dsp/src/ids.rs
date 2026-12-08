//! Event ids are a take's own, and the audit counts the take the comp
//! plays (old `engine-edit/src/hits.rs` at `6985ad98f`: `take_tag` `:764`,
//! `tagged`, `renew_markers` `:793`, `tally_audit` `:2876`, with
//! `hits/tests.rs`).
//!
//! An event id ends with `~` and a short hash of its take's recordings:
//! takes recorded from the same place (lanes of one song) start at the
//! same origin, so the origin alone does not tell their events apart.
//! Renewing ids ([`renew`], [`renames`]) gives an older song's events their
//! take's id in place; the map is what
//! [`editing::EditingAction::RenameEvents`] applies.

use std::collections::{BTreeMap, HashMap};

use editing::{Event, EventId};

/// What an event id ends with to say which take it is of.
pub const TAKE_TAG: char = '~';

/// A take's tag, from the files it was recorded into: the six first hex
/// digits of a BLAKE3 hash of the paths, sorted and unique.
#[must_use]
pub fn take_tag<'a>(paths: impl IntoIterator<Item = &'a str>) -> String {
    let mut paths: Vec<&str> = paths.into_iter().collect();
    paths.sort_unstable();
    paths.dedup();
    let mut hasher = blake3::Hasher::new();
    for path in paths {
        hasher.update(path.as_bytes());
        hasher.update(&[0]);
    }
    hasher.finalize().to_hex()[..6].to_owned()
}

/// `id` as an event of the take tagged `tag`: whatever take it said before
/// replaced.
#[must_use]
pub fn tagged(id: &str, tag: &str) -> String {
    let base = id.split_once(TAKE_TAG).map_or(id, |(base, _)| base);
    format!("{base}{TAKE_TAG}{tag}")
}

/// `events` (one recording's) with every id — and the event each rides —
/// made its take's (`tag`), and what was renamed: `(old, new)`. Events
/// already of the take are left.
#[must_use]
pub fn renew(events: Vec<Event>, tag: &str) -> (Vec<Event>, Vec<(EventId, EventId)>) {
    let mut renamed = Vec::new();
    let events = events
        .into_iter()
        .map(|mut e| {
            let id = EventId(tagged(&e.id.0, tag));
            if id != e.id {
                renamed.push((std::mem::replace(&mut e.id, id.clone()), id));
            }
            if let Some(ride) = e.ride.as_mut() {
                ride.leader = EventId(tagged(&ride.leader.0, tag));
            }
            e
        })
        .collect();
    (events, renamed)
}

/// Just the renames [`renew`] would make: what `RenameEvents` takes.
#[must_use]
pub fn renames(events: &[Event], tag: &str) -> BTreeMap<EventId, EventId> {
    renew(events.to_vec(), tag).1.into_iter().collect()
}

/// An event of the take the comp plays, as the audit reads it.
#[derive(Clone, Debug)]
pub struct Heard {
    /// Its recording, and its id on it.
    pub source: String,
    pub id: String,
    pub class: String,
    /// When it was played, project seconds, as recorded.
    pub time: f64,
    pub peak_db: f64,
    /// A ghost or a bleed: not what a listener misses when it is cut.
    pub soft: bool,
}

/// One class's events under the edit as it stands.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AuditClass {
    pub class: String,
    pub hits: u32,
    /// Played exactly once.
    pub playing: u32,
    /// Played nowhere: cut away by the edit.
    pub lost: u32,
    /// Of them, strokes (not ghosts, not bleed): what a listener misses.
    pub lost_strokes: u32,
    /// Played twice: a double attack at a seam.
    pub doubled: u32,
    /// The lost strokes and the doubled events, where (first 40).
    pub problems: Vec<String>,
}

/// The audit of `heard` against `plays` — how many times each event plays
/// now, by recording and id — class by class; `musical` says where a time
/// is as bar and beat.
#[must_use]
pub fn tally_audit(heard: &[Heard], plays: &HashMap<(String, String), usize>, musical: &dyn Fn(f64) -> (i32, f64)) -> Vec<AuditClass> {
    let mut out: BTreeMap<String, AuditClass> = BTreeMap::new();
    for h in heard {
        let line = out.entry(h.class.clone()).or_insert_with(|| AuditClass {
            class: h.class.clone(),
            ..AuditClass::default()
        });
        line.hits = line.hits.saturating_add(1);
        let times = plays.get(&(h.source.clone(), h.id.clone())).copied().unwrap_or(0);
        match times {
            0 => {
                line.lost = line.lost.saturating_add(1);
                if !h.soft {
                    line.lost_strokes = line.lost_strokes.saturating_add(1);
                    if line.problems.len() < 40 {
                        let (bar, beat) = musical(h.time);
                        line.problems.push(format!(
                            "lost: {} at {:.3} s (bar {bar} beat {beat:.2}), {:.1} dBFS",
                            h.id, h.time, h.peak_db
                        ));
                    }
                }
            }
            1 => line.playing = line.playing.saturating_add(1),
            n => {
                line.doubled = line.doubled.saturating_add(1);
                if line.problems.len() < 40 {
                    let (bar, beat) = musical(h.time);
                    line.problems.push(format!(
                        "plays {n} times: {} recorded at {:.3} s (bar {bar} beat {beat:.2})",
                        h.id, h.time
                    ));
                }
            }
        }
    }
    out.into_values().collect()
}

#[cfg(test)]
mod tests {
    use editing::{ClassLabel, Ride, RideKind};

    use super::*;

    /// A snare hit, as a detector run of an older build wrote it: the same
    /// id in every take that starts where this one does.
    fn hit(id: &str, at: f64, flam_with: Option<&str>) -> Event {
        let mut e = Event::new(EventId::new(id), ClassLabel::new("Snare"), at);
        e.ride = flam_with.map(|leader| Ride {
            leader: EventId::new(leader),
            kind: RideKind::Pair,
        });
        e
    }

    #[test]
    fn two_takes_from_the_same_place_give_their_hits_different_ids() {
        let teal = take_tag(["Media/Snare Top-260907_1321-01.wav", "Media/Snare Trig-260907_1321-01.wav"]);
        let pink = take_tag(["Media/Snare Top-260907_1340-02.wav", "Media/Snare Trig-260907_1340-02.wav"]);
        assert_ne!(teal, pink);
        // The same files in another order are the same take.
        assert_eq!(
            teal,
            take_tag(["Media/Snare Trig-260907_1321-01.wav", "Media/Snare Top-260907_1321-01.wav"])
        );

        let old = || {
            vec![
                hit("9082ffc0.snare.0095@0", 1.0, None),
                hit("9082ffc0.snare.0096@0", 1.02, Some("9082ffc0.snare.0095@0")),
            ]
        };
        let (teal_marks, renamed) = renew(old(), &teal);
        let (pink_marks, _) = renew(old(), &pink);
        let ids = |m: &[Event]| m.iter().map(|m| m.id.0.clone()).collect::<Vec<_>>();
        assert_eq!(
            ids(&teal_marks),
            [format!("9082ffc0.snare.0095@0~{teal}"), format!("9082ffc0.snare.0096@0~{teal}")]
        );
        assert!(
            ids(&teal_marks).iter().all(|id| !ids(&pink_marks).contains(id)),
            "no id is both takes'"
        );
        assert_eq!(
            teal_marks[1].ride.as_ref().map(|r| r.leader.0.clone()),
            Some(format!("9082ffc0.snare.0095@0~{teal}")),
            "a flam names its partner in the same take"
        );
        assert_eq!(renamed.len(), 2);
        // Renewed again: nothing to do.
        let (again, renamed) = renew(teal_marks.clone(), &teal);
        assert_eq!(again, teal_marks);
        assert!(renamed.is_empty());
    }

    fn heard(source: &str, id: &str, time: f64) -> Heard {
        Heard {
            source: source.to_owned(),
            id: id.to_owned(),
            class: "Snare".to_owned(),
            time,
            peak_db: -18.0,
            soft: false,
        }
    }

    /// Teal plays, Pink is kept on a lane; both have a hit `a` (an id from
    /// before ids were per take). Teal's `a` plays: none lost — Pink's is
    /// not the comp's, and is not counted. Teal's `b` is cut away: one lost.
    #[test]
    fn the_audit_counts_the_playing_take_by_recording_and_id() {
        let heard_in_play = [heard("teal.wav", "a", 1.0), heard("teal.wav", "b", 2.0)];
        let plays: HashMap<(String, String), usize> = [
            (("teal.wav".to_owned(), "a".to_owned()), 1),
            // Pink's `b` plays (another stretch's comp is Pink): it
            // must not stand for Teal's `b`, nor for Teal's `a` twice.
            (("pink.wav".to_owned(), "b".to_owned()), 1),
        ]
        .into_iter()
        .collect();
        let audit = tally_audit(&heard_in_play, &plays, &|_| (1, 1.0));
        assert_eq!(audit.len(), 1);
        let snare = &audit[0];
        assert_eq!(
            (snare.hits, snare.playing, snare.lost, snare.lost_strokes, snare.doubled),
            (2, 1, 1, 1, 0)
        );
        assert_eq!(snare.problems, ["lost: b at 2.000 s (bar 1 beat 1.00), -18.0 dBFS"]);
    }

    /// Two click tracks' takes, no drum word: renamed apart, the map
    /// ready for `RenameEvents`, and the audit counts a doubled click.
    #[test]
    fn click_takes_get_their_own_ids_and_are_audited_the_same_way() {
        let left = take_tag(["Media/Click Left-01.wav", "Media/Click Right-01.wav"]);
        let events = vec![Event::new(EventId::new("c.0001@0"), ClassLabel::new("Click"), 0.5)];
        let map = renames(&events, &left);
        assert_eq!(map.get(&EventId::new("c.0001@0")), Some(&EventId(format!("c.0001@0~{left}"))));
        let click = Heard {
            class: "Click".into(),
            ..heard("left.wav", "c", 0.5)
        };
        let plays = HashMap::from([(("left.wav".to_owned(), "c".to_owned()), 2)]);
        let audit = tally_audit(&[click], &plays, &|_| (1, 2.0));
        assert_eq!((audit[0].class.as_str(), audit[0].doubled), ("Click", 1));
    }
}
