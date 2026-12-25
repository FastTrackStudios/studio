//! The public demo: `/demo` on each app joins one **live sandbox session**,
//! with no sign-in (docs/apps.md, "The public demo").
//!
//! Drive's node holds the sandbox as a space of its own (`config.json`'s
//! `"demo"` names it): a volatile fork of the real documents, the same
//! content-addressed blobs, held in the node's memory only. Everyone who opens
//! `/demo`, in any of the apps, is in that space as a guest: an edit one makes
//! goes through the same Drive calls a signed-in page uses, reaches everyone
//! else live over `/sync`, and is never written to the stored documents. Every
//! few minutes the node throws the layer away and starts again from the
//! original; this page sees the epoch change (`/sandbox/status`) and reloads.
//!
//! What this module adds on the page's side:
//!
//! - [`Sandbox`]: which space, and the node's clock (a countdown must match the
//!   node's timer, not this computer's clock).
//! - [`Shared`]: the transport (which song, where, playing) as presence in the
//!   sandbox's tree, never stored. Whoever presses first moves everyone; each
//!   page's own player (the clock, or the web audio engine) follows.
//! - [`Banner`]: "Demo — live, shared with everyone here · resets in 3:12".

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use serde::{Deserialize, Serialize};
use show_position::{ShowAction, ShowError, ShowPlayer, ShowPosition};
use studio_web_assembly::{AnyDrive, Crowd, Heard};

use crate::browser;
use crate::show::now_ms;

/// What `GET <api>/sandbox/status` says (Drive's node).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Status {
    /// Whether the sandbox is on (the one-step off switch turns it off).
    #[serde(default)]
    pub on: bool,
    #[serde(default)]
    pub space: String,
    /// Counts up each time the layer is thrown away.
    #[serde(default)]
    pub epoch: u64,
    /// The node's next reset, ms on the node's clock.
    #[serde(default)]
    pub resets_at: f64,
    /// The node's clock when it answered.
    #[serde(default)]
    pub now: f64,
    #[serde(default)]
    pub every_s: u32,
    /// How many are in the sandbox now.
    #[serde(default)]
    pub here: u32,
}

/// The demo this page joined.
#[derive(Clone)]
pub struct Sandbox {
    /// Drive's space for the sandbox.
    pub space: String,
    /// Drive's API, for the status.
    pub api: String,
    /// The layer this page opened: when it changes, the page reloads.
    pub epoch: u64,
    /// The node's clock less this page's (wall) clock, ms: set from each status.
    pub clock: Rc<Cell<f64>>,
    /// What the first status said.
    pub first: Status,
}

impl PartialEq for Sandbox {
    fn eq(&self, other: &Sandbox) -> bool {
        self.space == other.space && self.api == other.api && self.epoch == other.epoch && Rc::ptr_eq(&self.clock, &other.clock)
    }
}

/// Joined: the demo `space` of Drive at `api`, if it's on.
///
/// # Errors
///
/// The node doesn't answer, or the demo is switched off.
pub async fn enter(api: &str, space: &str) -> Result<Sandbox, String> {
    let clock = Rc::new(Cell::new(0.0));
    let status = fetch_status(api, &clock).await.ok_or("The demo isn't reachable right now.")?;
    if !status.on || status.space != space {
        return Err("The demo is switched off right now.".to_owned());
    }
    Ok(Sandbox {
        space: space.to_owned(),
        api: api.to_owned(),
        epoch: status.epoch,
        clock,
        first: status,
    })
}

/// Milliseconds since the epoch on this computer.
pub fn wall_ms() -> f64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map_or(0.0, |since| since.as_secs_f64() * 1_000.0)
}

/// The node's clock less this one, from a status taken between `asked` and
/// `answered` (this clock), the answer taken as made halfway.
pub fn offset_of(node_now: f64, asked: f64, answered: f64) -> f64 {
    node_now - (asked + answered) / 2.0
}

/// Milliseconds until `resets_at`, on the node's clock.
pub fn remaining_ms(resets_at: f64, node_now: f64) -> f64 {
    resets_at - node_now
}

/// `3:12`: minutes and seconds left, rounded up (never negative).
pub fn countdown(remaining_ms: f64) -> String {
    let seconds = (remaining_ms.max(0.0) / 1_000.0).ceil() as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// What the banner says.
pub fn banner_text(status: &Status, remaining_ms: f64, here: u32) -> String {
    let when = if remaining_ms <= 0.0 {
        "resetting…".to_owned()
    } else {
        format!("resets in {}", countdown(remaining_ms))
    };
    let people = match here {
        0 | 1 => String::new(),
        n => format!(" · {n} here"),
    };
    let _ = status;
    format!("Demo — live, shared with everyone here{people} · {when}")
}

/// Drive's `GET /sandbox/status`, its clock kept in `clock`.
async fn fetch_status(api: &str, clock: &Cell<f64>) -> Option<Status> {
    let asked = wall_ms();
    let text = browser::get_text(&format!("{}/sandbox/status", api.trim_end_matches('/'))).await?;
    let answered = wall_ms();
    let status: Status = serde_json::from_str(&text).ok()?;
    if status.now > 0.0 {
        clock.set(offset_of(status.now, asked, answered));
    }
    Some(status)
}

/// A page's say of the transport, as the others hear it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Wire {
    /// Which page said it (not to follow itself).
    pub from: String,
    /// When, on the node's clock.
    pub sent: f64,
    /// The position, its `stamp` on the node's clock.
    pub position: ShowPosition,
}

/// `position` (stamped on this page's clock) as the node's clock has it:
/// `base` is the node's clock less this page's ([`Shared::base`]).
pub fn to_node_clock(position: &ShowPosition, base: f64) -> ShowPosition {
    ShowPosition {
        stamp: position.stamp + base,
        ..position.clone()
    }
}

/// A position stamped on the node's clock, as this page's clock has it.
pub fn from_node_clock(position: &ShowPosition, base: f64) -> ShowPosition {
    ShowPosition {
        stamp: position.stamp - base,
        ..position.clone()
    }
}

/// Whether two positions are the same place at `now` (this page's clock), near enough
/// that moving one to the other would be heard.
pub fn agrees(a: &ShowPosition, b: &ShowPosition, now: f64) -> bool {
    a.song == b.song && a.playing == b.playing && a.guide == b.guide && (a.at(now) - b.at(now)).abs() < if a.playing { 0.35 } else { 0.05 }
}

/// `player` moved to `remote` (stamped on this page's clock), if it isn't there.
pub fn converge(player: &dyn ShowPlayer, remote: &ShowPosition, now: f64) {
    let here = player.position();
    if agrees(&here, remote, now) {
        return;
    }
    let Some(song) = remote.song.clone() else { return };
    let _ = player.act(&ShowAction::Cue {
        song,
        seconds: remote.at(now).max(0.0),
    });
    if remote.guide != here.guide {
        let _ = player.act(&ShowAction::Guide { on: remote.guide });
    }
    if remote.playing {
        let _ = player.act(&ShowAction::Play);
    }
}

/// The page's player, sharing its transport with everyone in the sandbox: what
/// this page presses is told to the others, what they press is done here.
pub struct Shared {
    inner: Rc<dyn ShowPlayer>,
    crowd: RefCell<Option<Crowd>>,
    clock: Rc<Cell<f64>>,
    me: String,
    /// The newest `sent` taken, on the node's clock.
    newest: Cell<f64>,
    /// What was last said or taken, to say nothing twice.
    last: RefCell<Option<ShowPosition>>,
}

impl Shared {
    /// `inner`'s transport shared through `drive`'s sandbox tree of `sandbox`.
    pub fn join(inner: Rc<dyn ShowPlayer>, drive: &AnyDrive, sandbox: &Sandbox) -> Rc<Shared> {
        let me = format!("{:x}{:x}", wall_ms().to_bits(), now_ms().to_bits());
        let shared = Rc::new(Shared {
            inner,
            crowd: RefCell::new(None),
            clock: sandbox.clock.clone(),
            me,
            newest: Cell::new(0.0),
            last: RefCell::new(None),
        });
        let weak = Rc::downgrade(&shared);
        let crowd = drive.crowd(&drive_access::OrgId(sandbox.space.clone()), move |heard| {
            if let Some(shared) = weak.upgrade() {
                shared.heard(&heard);
            }
        });
        *shared.crowd.borrow_mut() = crowd;
        shared
    }

    /// The node's clock less this page's clock (`now_ms`), ms.
    fn base(&self) -> f64 {
        self.clock.get() + wall_ms() - now_ms()
    }

    /// What someone said: their transport, when it's newer than what's been taken.
    pub fn heard(&self, heard: &Heard) {
        let Some(wire) = heard.json.as_deref().and_then(|json| serde_json::from_str::<Wire>(json).ok()) else {
            return;
        };
        if wire.from == self.me || wire.sent <= self.newest.get() {
            return;
        }
        self.newest.set(wire.sent);
        let position = from_node_clock(&wire.position, self.base());
        converge(self.inner.as_ref(), &position, now_ms());
        *self.last.borrow_mut() = Some(position);
    }

    /// This page's position said to the others, unless it's what they already have.
    fn say(&self) {
        let position = self.inner.position();
        let now = now_ms();
        if self.last.borrow().as_ref().is_some_and(|last| agrees(last, &position, now)) {
            return;
        }
        let base = self.base();
        let sent = now + base;
        self.newest.set(sent);
        let wire = Wire {
            from: self.me.clone(),
            sent,
            position: to_node_clock(&position, base),
        };
        if let (Some(crowd), Ok(json)) = (&*self.crowd.borrow(), serde_json::to_string(&wire)) {
            crowd.say(json);
        }
        *self.last.borrow_mut() = Some(position);
    }
}

impl ShowPlayer for Shared {
    fn act(&self, action: &ShowAction) -> Result<(), ShowError> {
        self.inner.act(action)?;
        self.say();
        Ok(())
    }

    fn position(&self) -> ShowPosition {
        self.inner.position()
    }

    fn renumbered(&self, to: usize) {
        self.inner.renumbered(to);
    }
}

// layout:allow(static) whether the demo's reset is at hand: the banner sets it, the library's watch reads it
static RESETTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the node is about to throw the sandbox's layer away (or has): what changes on Drive
/// then is not read, for the page is reloading, and the file it would ask for is gone.
pub fn resetting() -> bool {
    RESETTING.load(std::sync::atomic::Ordering::Relaxed)
}

/// How often the status is asked, and how often (nearer the reset) it is, ms.
const POLL_MS: u32 = 2_000;
const POLL_NEAR_MS: u32 = 500;

/// The bar over the page: it's the demo, it's live and shared, the reset's countdown, and
/// that what's changed isn't kept. A new epoch (the layer thrown away) or the demo switched off
/// reloads the page.
#[component]
pub fn Banner(sandbox: Sandbox, playing: bool, song: Option<usize>) -> Element {
    let mut text = use_signal(|| {
        banner_text(
            &sandbox.first,
            remaining_ms(sandbox.first.resets_at, sandbox.first.now),
            sandbox.first.here,
        )
    });
    let mut status = use_signal({
        let first = sandbox.first.clone();
        move || first
    });
    // The node's status, asked again and again; its clock kept.
    use_future({
        let sandbox = sandbox.clone();
        move || {
            let sandbox = sandbox.clone();
            async move {
                loop {
                    let node_now = wall_ms() + sandbox.clock.get();
                    let near = remaining_ms(status.peek().resets_at, node_now) < 3_000.0;
                    browser::sleep(if near { POLL_NEAR_MS } else { POLL_MS }).await;
                    let Some(now) = fetch_status(&sandbox.api, &sandbox.clock).await else {
                        continue;
                    };
                    if !now.on || now.epoch != sandbox.epoch {
                        RESETTING.store(true, std::sync::atomic::Ordering::Relaxed);
                        browser::reload();
                        return;
                    }
                    status.set(now);
                }
            }
        }
    });
    // The countdown, on the node's clock.
    use_future({
        let sandbox = sandbox.clone();
        move || {
            let sandbox = sandbox.clone();
            async move {
                loop {
                    let current = status.peek().clone();
                    let node_now = wall_ms() + sandbox.clock.get();
                    let left = remaining_ms(current.resets_at, node_now);
                    RESETTING.store(left < 2_000.0, std::sync::atomic::Ordering::Relaxed);
                    let line = banner_text(&current, left, current.here);
                    if *text.peek() != line {
                        text.set(line);
                    }
                    browser::sleep(250).await;
                }
            }
        }
    });
    rsx! {
        div {
            "data-demo-banner": "",
            // Where this page's transport is (for the browser checks: what is shared shows here on every app).
            "data-demo-playing": "{playing}",
            "data-demo-song": song.map(|song| song.to_string()).unwrap_or_default(),
            role: "status",
            style: "flex:0 0 auto; display:flex; flex-wrap:wrap; gap:2px 14px; justify-content:center; align-items:center; padding:5px 12px; background:#2b2540; color:#e6defa; font:600 12px system-ui, sans-serif; text-align:center;",
            span { "data-demo-text": "", "{text}" }
            span { style: "font-weight:400; opacity:.8;", "Changes aren't kept." }
        }
    }
}

#[cfg(test)]
mod tests {
    use show_position::SongOf;

    use super::*;
    use crate::show::ClockPlayer;

    fn song(n: usize) -> SongOf {
        SongOf {
            setlist: "recital".into(),
            song: n,
        }
    }

    #[test]
    fn the_countdown_reads_minutes_and_seconds_rounded_up() {
        assert_eq!(countdown(192_000.0), "3:12");
        assert_eq!(countdown(191_001.0), "3:12");
        assert_eq!(countdown(59_000.0), "0:59");
        assert_eq!(countdown(-5.0), "0:00");
        assert_eq!(countdown(300_000.0), "5:00");
    }

    #[test]
    fn the_node_clock_is_read_from_a_status_taken_halfway() {
        // Asked at 1_000, answered at 1_200 on this clock: the node said 51_100 at 1_100.
        assert_eq!(offset_of(51_100.0, 1_000.0, 1_200.0), 50_000.0);
        assert_eq!(remaining_ms(60_000.0, 51_100.0), 8_900.0);
    }

    #[test]
    fn the_banner_says_what_it_is_and_when_it_resets() {
        let status = Status {
            on: true,
            here: 3,
            ..Status::default()
        };
        assert_eq!(
            banner_text(&status, 192_000.0, 3),
            "Demo — live, shared with everyone here · 3 here · resets in 3:12"
        );
        assert_eq!(
            banner_text(&status, 192_000.0, 1),
            "Demo — live, shared with everyone here · resets in 3:12"
        );
        assert!(banner_text(&status, 0.0, 1).ends_with("resetting…"));
    }

    #[test]
    fn a_position_crosses_clocks_and_back() {
        let here = ShowPosition {
            song: Some(song(2)),
            seconds: 10.0,
            stamp: 1_000.0,
            playing: true,
            ..ShowPosition::default()
        };
        let wire = to_node_clock(&here, 50_000.0);
        assert_eq!(wire.stamp, 51_000.0);
        // Another page whose clock is 20 s ahead of the first one's: its base is 30_000.
        let there = from_node_clock(&wire, 30_000.0);
        assert_eq!(there.stamp, 21_000.0);
        assert_eq!(there.at(23_000.0), 12.0, "two seconds later it is two seconds on");
    }

    #[test]
    fn following_moves_a_page_to_where_the_others_are_and_leaves_one_that_is_there() {
        let player = ClockPlayer::default();
        let now = now_ms();
        let remote = ShowPosition {
            song: Some(song(3)),
            seconds: 40.0,
            stamp: now,
            playing: true,
            ..ShowPosition::default()
        };
        converge(&player, &remote, now);
        let here = player.position();
        assert_eq!((here.song.clone(), here.playing), (Some(song(3)), true));
        assert!((here.at(now) - 40.0).abs() < 0.05);
        // Already there: nothing is done (a stamp that would change shows it).
        let before = player.position().stamp;
        converge(&player, &remote, now);
        assert_eq!(player.position().stamp, before);
        // Paused elsewhere: here pauses at the same place.
        let paused = ShowPosition {
            playing: false,
            seconds: 42.0,
            ..remote
        };
        converge(&player, &paused, now);
        let here = player.position();
        assert_eq!((here.playing, here.seconds.round()), (false, 42.0));
    }

    #[test]
    fn what_a_page_presses_is_said_once_and_what_it_hears_is_not_said_back() {
        let player = Rc::new(ClockPlayer::default());
        let shared = Shared {
            inner: player.clone(),
            crowd: RefCell::new(None),
            clock: Rc::new(Cell::new(0.0)),
            me: "a".into(),
            newest: Cell::new(0.0),
            last: RefCell::new(None),
        };
        shared
            .act(&ShowAction::PlayFrom {
                song: song(1),
                seconds: 5.0,
            })
            .unwrap();
        assert!(shared.last.borrow().is_some(), "a press is remembered as said");
        let said_at = shared.newest.get();
        shared.act(&ShowAction::Guide { on: false }).unwrap();
        assert_eq!(shared.newest.get(), said_at, "nothing changed, nothing said");
        // Another page's older say is ignored; its own page's say is too.
        let older = Wire {
            from: "b".into(),
            sent: said_at - 1.0,
            position: ShowPosition {
                song: Some(song(9)),
                ..ShowPosition::default()
            },
        };
        shared.heard(&Heard {
            peer: 2,
            json: Some(serde_json::to_string(&older).unwrap()),
        });
        assert_eq!(player.position().song, Some(song(1)));
        // A newer one from another page is followed.
        let newer = Wire {
            from: "b".into(),
            sent: said_at + 1_000.0,
            position: ShowPosition {
                song: Some(song(9)),
                seconds: 3.0,
                stamp: said_at + 1_000.0 - shared.base(),
                playing: false,
                ..ShowPosition::default()
            },
        };
        let newer = Wire {
            position: to_node_clock(&newer.position, shared.base()),
            ..newer
        };
        shared.heard(&Heard {
            peer: 2,
            json: Some(serde_json::to_string(&newer).unwrap()),
        });
        assert_eq!(player.position().song, Some(song(9)));
    }
}
