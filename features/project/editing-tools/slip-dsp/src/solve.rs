//! The whole-edit solve: an apply's decisions (where each event plays,
//! which markers go, whose sound goes, who rides whom) over every event of
//! a group as it plays now, solved at once — which moments move how far,
//! and what can't be done without a choice (`conflicts`).
//!
//! Ported from old Studio's `DRUMS_APPLY` solve
//! (`engine-edit/src/drum_apply.rs:61`–`583` at `6985ad98f`), the algorithm
//! unchanged; a drum's piece is an event's class, and the "struck
//! together" window is [`Limits::merge`], data.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

/// The slowest a slice may be drawn out: 0.8 of its speed
/// (`drum_apply.rs:40`).
pub const MIN_RATE: f64 = 0.8;
/// The slowest a gap fill prefers to stretch what the replay of the
/// previous stroke's decay leaves (`drum_apply.rs:44`); slower only
/// forced, so that no silence is left.
pub const MIN_LEFTOVER_RATE: f64 = 0.5;
/// The fastest a slice may play: 1.25 times (`drum_apply.rs:46`).
pub const MAX_RATE: f64 = 1.25;
/// Two events of one class this close after an edit are on one line, s
/// (`drum_apply.rs:48`).
pub const SAME_LINE: f64 = 0.010;
/// A shift smaller than this is no move, s.
const NO_MOVE: f64 = 0.000_05;
/// Two targets for events struck together this far apart disagree, s.
const DISAGREE: f64 = 0.002;
/// How long a slice's attack plays as recorded before a draw-out slows
/// it, s (`daw-view/src/stretch.rs:132` `STRETCH_KEEP`).
pub const KEEP: f64 = 0.030;


/// One event of the group as it plays now.
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub id: String,
    /// Its class label.
    pub class: String,
    /// Where it plays now, project seconds.
    pub now: f64,
    /// Where it was recorded (where the COMP lane plays it), seconds.
    pub recorded: f64,
    pub peak_db: f64,
    /// The other stroke of its pair, or the stroke it is a grace note of
    /// (`MarkEvents` with a ride): the quieter rides the louder.
    pub pair_with: Option<String>,
}

/// What an edit asks for.
#[derive(Clone, Debug, Default)]
pub struct Edit {
    /// Hit id → where it should play, project seconds.
    pub targets: BTreeMap<String, f64>,
    /// Hits whose markers go: no cut there, the sound rides the slice
    /// before.
    pub remove: BTreeSet<String>,
    /// Hits whose sound goes: their slice cut out, the slice before
    /// drawn out to the next.
    pub delete: BTreeSet<String>,
    /// Hit id → its leader's id: it keeps its played distance from it.
    pub rides: BTreeMap<String, String>,
}

/// How the solve cuts and joins, seconds.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// A moment: events this close play as one and move together (the
    /// drums' 15 ms, old `editing/src/drums.rs:287` `KIT_MERGE`).
    pub merge: f64,
    /// The closest two moments may land: a piece's lead and crossfade
    /// before an attack must not reach the attack before.
    pub apart: f64,
    /// How far past the attack before it a slice reaching back to meet
    /// the one before may start, in its recording: the placement's guard
    /// and crossfade.
    pub guard: f64,
}

impl Limits {
    /// Old Studio's numbers (`drum_apply.rs:106`): a 15 ms moment, 12 ms
    /// apart, a 20 ms guard. Struck material of any kind cuts the same.
    #[must_use]
    pub fn drums() -> Self {
        Self {
            merge: 0.015,
            apart: 0.012,
            guard: 0.020,
        }
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self::drums()
    }
}

/// Hits the placement moves together, and where they go.
#[derive(Clone, Debug, PartialEq)]
pub struct Moment {
    /// Its first hit's time now and as recorded.
    pub now: f64,
    pub recorded: f64,
    /// Its hits, as indices into the solve's strokes.
    pub hits: Vec<usize>,
    /// How far it moves, seconds.
    pub by: f64,
    /// Its sound goes.
    pub deleted: bool,
    /// A target of its own was given.
    pub targeted: bool,
}

impl Moment {
    /// Where it plays after the edit.
    #[must_use]
    pub fn lands(&self) -> f64 {
        self.now + self.by
    }
}

/// What the solve could not do without a choice: refused unless a ride
/// or a delete covers it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Conflict {
    /// `split` (hits struck together sent apart), `order` (a hit sent
    /// past another), `swallow` (sent onto another's attack), `line`
    /// (two events of one class on one line), `partial-delete`.
    pub kind: String,
    pub ids: Vec<String>,
    /// Where, project seconds as it plays now.
    pub at: f64,
    pub why: String,
}

/// The whole set solved.
#[derive(Clone, Debug, Default)]
pub struct Solution {
    pub strokes: Vec<Stroke>,
    /// By time, the deleted ones among them.
    pub moments: Vec<Moment>,
    pub conflicts: Vec<Conflict>,
    /// Ids the edit names that play nowhere now.
    pub unknown: Vec<String>,
    /// How many steps the solve took: what bounds its time on any machine.
    pub work: usize,
}

impl Solution {
    /// The moves the placement makes: every moment, `(now, by)`.
    #[must_use]
    pub fn moves(&self) -> Vec<(f64, f64)> {
        self.moments.iter().map(|m| (m.now, m.by)).collect()
    }

    /// The hits a piece starts at: every stroke the edit keeps a marker of
    /// (a deleted one included: its slice is cut, then cut out).
    #[must_use]
    pub fn cut_on(&self) -> Vec<f64> {
        self.strokes.iter().map(|s| s.now).collect()
    }

    /// How many moments move.
    #[must_use]
    pub fn moved(&self) -> usize {
        self.moments
            .iter()
            .filter(|m| !m.deleted && m.by.abs() > NO_MOVE)
            .count()
    }

    /// Where each hit that was given a target, or rides one, lands:
    /// `(stroke index, where it lands, where it was sent)`.
    #[must_use]
    pub fn sent(&self, edit: &Edit) -> Vec<(usize, f64, f64)> {
        let mut out = Vec::new();
        for m in self.moments.iter().filter(|m| !m.deleted) {
            for &k in &m.hits {
                let Some(s) = self.strokes.get(k) else {
                    continue;
                };
                let lands = s.now + m.by;
                let sent = edit.targets.get(&s.id).copied().unwrap_or(lands);
                if edit.targets.contains_key(&s.id) || m.by.abs() > NO_MOVE {
                    out.push((k, lands, sent));
                }
            }
        }
        out
    }
}

/// Solve `edit` over `strokes` (every hit that plays now): which moments
/// move how far, in one set.
#[must_use]
pub fn solve(strokes: &[Stroke], edit: &Edit, limits: Limits) -> Solution {
    let playing: BTreeSet<&str> = strokes.iter().map(|s| s.id.as_str()).collect();
    let unknown: Vec<String> = edit
        .targets
        .keys()
        .chain(&edit.remove)
        .chain(&edit.delete)
        .chain(edit.rides.keys())
        .chain(edit.rides.values())
        .filter(|id| !playing.contains(id.as_str()))
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut kept: Vec<Stroke> = strokes
        .iter()
        .filter(|s| !edit.remove.contains(&s.id))
        .cloned()
        .collect();
    kept.sort_by(|a, b| a.now.total_cmp(&b.now));
    let mut out = Solution {
        moments: moments_of(&kept, limits.merge),
        work: kept.len(),
        strokes: kept,
        unknown,
        ..Solution::default()
    };
    let riders = riders(&out.strokes, edit);
    shifts(&mut out, edit, &riders, limits.merge);
    rides(&mut out, &riders);
    deletes(&mut out, edit);
    order(&mut out, edit, &riders, limits);
    out
}

/// The strokes, by time, as the placement groups them: each hit within
/// `merge` of its moment's first.
fn moments_of(strokes: &[Stroke], merge: f64) -> Vec<Moment> {
    let mut out: Vec<Moment> = Vec::new();
    for (k, s) in strokes.iter().enumerate() {
        match out.last_mut() {
            Some(m) if s.now - m.now <= merge => m.hits.push(k),
            _ => out.push(Moment {
                now: s.now,
                recorded: s.recorded,
                hits: vec![k],
                by: 0.0,
                deleted: false,
                targeted: false,
            }),
        }
    }
    out
}

/// Each riding stroke's leader, by stroke index: the edit's rides, and a
/// pair's quieter stroke riding the louder.
fn riders(strokes: &[Stroke], edit: &Edit) -> HashMap<usize, usize> {
    let index: HashMap<&str, usize> = strokes
        .iter()
        .enumerate()
        .map(|(k, s)| (s.id.as_str(), k))
        .collect();
    let mut out = HashMap::new();
    for (k, s) in strokes.iter().enumerate() {
        let Some(&main) = s.pair_with.as_deref().and_then(|m| index.get(m)) else {
            continue;
        };
        let louder = strokes.get(main).is_some_and(|m| m.peak_db >= s.peak_db);
        if louder && main != k {
            out.insert(k, main);
        }
    }
    for (rider, leader) in &edit.rides {
        if let (Some(&r), Some(&l)) = (index.get(rider.as_str()), index.get(leader.as_str()))
            && r != l
        {
            out.insert(r, l);
        }
    }
    out
}

/// Each moment's own shift from its targets (a rider's target is its
/// leader's business); hits struck together sent apart are a conflict.
fn shifts(out: &mut Solution, edit: &Edit, riders: &HashMap<usize, usize>, merge: f64) {
    let mut conflicts = Vec::new();
    for m in &mut out.moments {
        out.work += m.hits.len();
        let asked: Vec<(usize, f64)> = m
            .hits
            .iter()
            .filter(|k| !riders.contains_key(k))
            .filter_map(|&k| {
                let s = out.strokes.get(k)?;
                edit.targets.get(&s.id).map(|t| (k, t - s.now))
            })
            .collect();
        let Some(&(_, first)) = asked.first() else {
            continue;
        };
        if let Some(&(k, other)) = asked.iter().find(|(_, by)| (by - first).abs() > DISAGREE) {
            let ids = vec![
                asked
                    .first()
                    .and_then(|(k, _)| out.strokes.get(*k))
                    .map(|s| s.id.clone())
                    .unwrap_or_default(),
                out.strokes.get(k).map(|s| s.id.clone()).unwrap_or_default(),
            ];
            conflicts.push(Conflict {
                kind: "split".to_owned(),
                at: m.now,
                why: format!(
                    "struck together (within {:.0} ms) they move together, but were sent {:.1} ms and {:.1} ms: give one target, or ride one on the other",
                    merge * 1_000.0,
                    first * 1_000.0,
                    other * 1_000.0
                ),
                ids,
            });
        }
        m.by = first;
        m.targeted = true;
    }
    out.conflicts.extend(conflicts);
}

/// Each moment holding a rider (and none of its own targets) moves as its
/// leader's does: chains followed, a few deep.
fn rides(out: &mut Solution, riders: &HashMap<usize, usize>) {
    let moment_of: HashMap<usize, usize> = out
        .moments
        .iter()
        .enumerate()
        .flat_map(|(i, m)| m.hits.iter().map(move |&k| (k, i)))
        .collect();
    for _ in 0..8 {
        out.work += riders.len();
        let mut changed = false;
        for (rider, leader) in riders {
            let (Some(&r), Some(&l)) = (moment_of.get(rider), moment_of.get(leader)) else {
                continue;
            };
            if r == l {
                continue;
            }
            let Some(by) = out.moments.get(l).map(|m| m.by) else {
                continue;
            };
            if let Some(m) = out.moments.get_mut(r)
                && (m.by - by).abs() > NO_MOVE / 10.0
            {
                m.by = by;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
}

/// The moments whose sound goes: every hit of them deleted. One deleted
/// beside a hit it was struck with cannot be cut out alone.
fn deletes(out: &mut Solution, edit: &Edit) {
    let mut conflicts = Vec::new();
    for i in 0..out.moments.len() {
        let Some(m) = out.moments.get(i) else {
            continue;
        };
        let ids: Vec<&str> = m
            .hits
            .iter()
            .filter_map(|k| out.strokes.get(*k))
            .map(|s| s.id.as_str())
            .collect();
        let gone = ids.iter().filter(|id| edit.delete.contains(**id)).count();
        out.work += ids.len();
        if gone == 0 {
            continue;
        }
        if gone < ids.len() {
            conflicts.push(Conflict {
                kind: "partial-delete".to_owned(),
                ids: ids.iter().map(|s| (*s).to_owned()).collect(),
                at: m.now,
                why: "a deleted hit shares its slice with a hit struck with it: delete them all, or remove its marker instead".to_owned(),
            });
            continue;
        }
        // Its cut stays with the slice before it, which is drawn out over it.
        let before = out.moments[..i]
            .iter()
            .rev()
            .find(|m| !m.deleted)
            .map_or(0.0, |m| m.by);
        out.work += i - out.moments[..i].iter().rposition(|m| !m.deleted).unwrap_or(0);
        if let Some(m) = out.moments.get_mut(i) {
            m.deleted = true;
            m.by = before;
        }
    }
    out.conflicts.extend(conflicts);
}

/// Whether stroke `a` rides `b` or `b` rides `a`.
fn riding(riders: &HashMap<usize, usize>, a: &[usize], b: &[usize]) -> bool {
    a.iter().any(|x| b.iter().any(|y| riders.get(x) == Some(y)))
        || b.iter().any(|y| a.iter().any(|x| riders.get(y) == Some(x)))
}

/// Order and overlaps: no moment sent past another, none onto another's
/// attack, no two events of one class newly on one line.
fn order(out: &mut Solution, edit: &Edit, riders: &HashMap<usize, usize>, limits: Limits) {
    let live: Vec<&Moment> = out.moments.iter().filter(|m| !m.deleted).collect();
    let id = |m: &Moment| -> String {
        m.hits
            .first()
            .and_then(|k| out.strokes.get(*k))
            .map(|s| s.id.clone())
            .unwrap_or_default()
    };
    let mut conflicts = Vec::new();
    let mut work = live.len();
    for w in live.windows(2) {
        let [a, b] = w else { continue };
        let (was, will) = (b.now - a.now, b.lands() - a.lands());
        if riding(riders, &a.hits, &b.hits) && will >= was - NO_MOVE {
            continue;
        }
        if will <= 0.0 {
            conflicts.push(Conflict {
                kind: "order".to_owned(),
                ids: vec![id(a), id(b)],
                at: a.now,
                why: format!(
                    "sent past each other ({:.1} ms apart, played {:.1} ms apart): send both, or delete one",
                    will * 1_000.0,
                    was * 1_000.0
                ),
            });
        } else if will < limits.apart && will < was - NO_MOVE {
            conflicts.push(Conflict {
                kind: "swallow".to_owned(),
                ids: vec![id(a), id(b)],
                at: a.now,
                why: format!(
                    "{:.1} ms apart: the later's cut would take the earlier's attack (they need {:.0} ms): ride one on the other, or delete one",
                    will * 1_000.0,
                    limits.apart * 1_000.0
                ),
            });
        }
    }
    // Two events of one class newly on one line.
    let mut by_class: BTreeMap<&str, Vec<(f64, f64, usize)>> = BTreeMap::new();
    for m in &live {
        for &k in &m.hits {
            if let Some(s) = out.strokes.get(k) {
                by_class
                    .entry(s.class.as_str())
                    .or_default()
                    .push((s.now + m.by, s.now, k));
            }
        }
    }
    for (class, mut hits) in by_class {
        work += hits.len();
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        for w in hits.windows(2) {
            let [(la, na, ka), (lb, nb, kb)] = w else {
                continue;
            };
            let covered = riders.get(ka) == Some(kb) || riders.get(kb) == Some(ka);
            if lb - la < SAME_LINE && (nb - na).abs() >= SAME_LINE && !covered {
                let ids: Vec<String> = [ka, kb]
                    .iter()
                    .filter_map(|k| out.strokes.get(**k).map(|s| s.id.clone()))
                    .collect();
                let targeted = ids.iter().filter(|i| edit.targets.contains_key(*i)).count();
                conflicts.push(Conflict {
                    kind: "line".to_owned(),
                    ids,
                    at: *na,
                    why: format!(
                        "two {class} hits {:.1} ms apart ({targeted} of them sent there): delete one, or send it elsewhere",
                        (lb - la) * 1_000.0
                    ),
                });
            }
        }
    }
    out.conflicts.extend(conflicts);
    out.work += work;
}

/// The farthest a slice whose recording runs `natural` seconds to the
/// next attack may be drawn out, no slower than [`MIN_RATE`] (its first
/// [`KEEP`] as recorded, as the draw-out does).
#[must_use]
pub fn farthest(natural: f64) -> f64 {
    farthest_at(natural, MIN_RATE)
}

/// [`farthest`], no slower than `least`.
#[must_use]
fn farthest_at(natural: f64, least: f64) -> f64 {
    let keep = KEEP.min(natural / 2.0);
    keep + (natural - keep) / least
}

/// The rate a slice whose recording runs `natural` seconds plays at over
/// `length` seconds: 1 when it is cut short, below 1 when drawn out.
#[must_use]
pub fn rate(natural: f64, length: f64) -> f64 {
    if length <= natural + 1e-9 {
        return 1.0;
    }
    let keep = KEEP.min(natural / 2.0);
    (natural - keep) / (length - keep).max(1e-9)
}

/// A synthetic song's edit for timing the solve (the bench, the
/// tests): drum fixture data, its classes plain labels: `n` hits at 160 bpm in sixteenths — a hat on each, the kick on
/// 1 and 3 with the hat, the snare on 2 and 4 with a flam's grace before
/// every eighth one — played up to ±20 ms off and sent to the grid.
#[must_use]
pub fn synthetic(n: usize) -> (Vec<Stroke>, Edit) {
    let sixteenth = 60.0 / 160.0 / 4.0;
    let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
    let mut jitter = move || {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let unit = f64::from(u32::try_from(seed >> 40).unwrap_or(0)) / f64::from(1_u32 << 24);
        (unit - 0.5) * 0.040
    };
    let mut strokes = Vec::with_capacity(n);
    let mut edit = Edit::default();
    let mut line = 0_u32;
    while strokes.len() < n {
        let grid = 1.5 + f64::from(line) * sixteenth;
        let off = jitter();
        let played = grid + off;
        let slot = line % 16;
        let mut push = |name: &str, class: &str, at: f64, peak: f64, pair: Option<String>| {
            let id = format!("{name}.{line}~bench");
            strokes.push(Stroke {
                id: id.clone(),
                class: class.to_owned(),
                now: at,
                recorded: at,
                peak_db: peak,
                pair_with: pair,
            });
            id
        };
        let lead = if slot == 4 || slot == 12 {
            let main = push("snare", "Snare", played, -6.0, None);
            if line % 128 == 4 {
                push("grace", "Snare", played - 0.035, -20.0, Some(main.clone()));
            }
            main
        } else if slot == 0 || slot == 8 {
            push("kick", "Kick", played, -3.0, None)
        } else {
            push("hat", "Hat", played, -12.0, None)
        };
        if slot.is_multiple_of(2) && slot != 4 && slot != 12 {
            push("ride", "Ride", played + 0.004, -12.0, None);
        }
        edit.targets.insert(lead, grid);
        line = line.saturating_add(1);
    }
    strokes.truncate(n);
    strokes.sort_by(|a, b| a.now.total_cmp(&b.now));
    (strokes, edit)
}

