//! A crowd (`STUDIO_CROWD=3`): made-up people who are real collaborators.
//! Each is a Studio of their own (their own copy of the session, joined on
//! the carrier as another machine joins), on a thread of the crowd's, so
//! what they do reaches the window the way anyone's does: their presence in
//! the session, their edits through sync.
//!
//! Each has a place in the song of their own (not where this window looks:
//! scroll or zoom here and they stay where they are), and there they point,
//! play, select items, time and razor areas, draw marquees, and every
//! couple of seconds make an edit: a group of items moved, a note written
//! into a MIDI item, a volume, a track renamed, recoloured or moved among
//! its siblings, a mute pressed.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use actions::{Action, Request};
use carrier::{Invite, Network, PeerId};
use item::ItemAction;
use midi_item::{MidiItem, Note, NoteId};
use mixer::{MixerAction, StripId};
use project::{ProjectAction, ProjectState};
use session::{Author, DeviceId, DeviceKind, PersonId, Pointer, Role};
use timeline::{Gesture, Pick, Range, RazorArea, Spot, TimelineAction, Tool};
use track::{TrackAction, TrackId};
use transport::TransportRef;

use crate::studio::{Parts, Studio, Who, named};

/// Who they are.
const NAMES: [&str; 6] = ["Sam Lee", "Ana Ruiz", "Kai Ito", "Mo Diaz", "Lu Chen", "Ida Berg"];

/// How often they move, milliseconds (about thirty times a second).
const STEP_MS: u64 = 33;
/// Seconds between one person's edits.
const EDIT_EVERY: f64 = 2.0;
/// The kinds of edit, taken in turn.
const KINDS: usize = 7;

/// The crowd's thread, stopped when dropped.
pub struct Crowd {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Crowd {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Crowd {
    /// `count` people (at most six; none from `STUDIO_CROWD` unset or 0)
    /// joining the session at `invite` over `network`, playing through
    /// `transport`, each a person and device numbered from `seed`.
    #[must_use]
    pub fn from_env(network: Arc<dyn Network>, invite: Invite, transport: TransportRef, seed: u64, now_ms: fn() -> f64) -> Option<Crowd> {
        let count: usize = std::env::var("STUDIO_CROWD").ok()?.parse().ok()?;
        (count > 0).then(|| Crowd::join(count.min(NAMES.len()), network, invite, transport, seed, now_ms))
    }

    fn join(count: usize, network: Arc<dyn Network>, invite: Invite, transport: TransportRef, seed: u64, now_ms: fn() -> f64) -> Crowd {
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let thread = std::thread::Builder::new()
            .name("crowd".into())
            .spawn(move || {
                let mut people: Vec<Person> = (0..count)
                    .filter_map(|n| {
                        let author = Author {
                            person: PersonId(seed.wrapping_add(900 + n as u64)),
                            device: DeviceId(seed.wrapping_add(950 + n as u64)),
                        };
                        let copy = studio_assembly::copy(author.peer());
                        let carrier = network.connect(&invite, PeerId(author.peer())).ok()?;
                        let parts = Parts {
                            project: copy.project,
                            shared: copy.shared,
                            carrier,
                            invite: invite.clone(),
                            transport: transport.clone(),
                        };
                        let who = Who {
                            author,
                            name: NAMES[n].to_owned(),
                            role: Role::Member,
                            device: DeviceKind::Desktop,
                        };
                        Some(Person {
                            n,
                            studio: Studio::new(who, parts, now_ms()),
                            edits: 0,
                            next_edit: f64::INFINITY,
                            started: None,
                        })
                    })
                    .collect();
                while !stopping.load(Ordering::Acquire) {
                    let now = now_ms();
                    for person in &mut people {
                        person.step(now);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(STEP_MS));
                }
            })
            .ok();
        Crowd { stop, thread }
    }
}

/// One of them.
struct Person {
    n: usize,
    studio: Studio,
    edits: u64,
    /// When their next edit is, seconds since they had the project.
    next_edit: f64,
    /// When they first had the project (milliseconds).
    started: Option<f64>,
}

impl Person {
    fn step(&mut self, now: f64) {
        let _span = tracing::info_span!("crowd.step", person = self.n).entered();
        self.studio.receive(now);
        let project = self.studio.project();
        let tracks: Vec<TrackId> = project.tracks.all().iter().map(|track| track.id).collect();
        if tracks.is_empty() {
            return;
        }
        let started = *self.started.get_or_insert(now);
        let t = (now - started) / 1_000.0;
        if self.next_edit.is_infinite() {
            self.next_edit = 3.0 + self.n as f64 * EDIT_EVERY / 3.0;
        }
        // Their own place in the song: a few seconds' span that drifts
        // slowly through it, wherever this window looks.
        let song = project
            .items
            .all()
            .iter()
            .map(|item| item.position + item.length)
            .fold(0.0, f64::max)
            .max(10.0);
        let phase = self.n as f64 * 1.7;
        let wave = |rate: f64, at: f64| 0.5 + 0.5 * (t * rate + at).sin();
        let centre = song * (0.1 + 0.8 * wave(0.004 + 0.002 * self.n as f64, phase));
        let seconds = centre + 6.0 * (wave(0.3 + 0.05 * self.n as f64, phase * 2.0) - 0.5);
        let track = tracks[((wave(0.05, phase) * tracks.len() as f64) as usize).min(tracks.len() - 1)];
        let tools = [Tool::Pointer, Tool::Razor, Tool::Move];
        let tool = tools[((t / 9.0) as usize + self.n) % tools.len()];
        self.studio.point(Some(Pointer {
            seconds,
            track: Some(track),
            tool,
            down: wave(0.9, phase),
        }));
        // In the middle of something now and then: a marquee, an item carried.
        let ten = (t + 4.0 * self.n as f64) % 10.0;
        let near: Vec<&item::Item> = project
            .items
            .on(track)
            .filter(|item| item.position <= seconds + 2.0 && item.position + item.length >= seconds - 2.0)
            .collect();
        let gesture = if ten < 1.5 {
            let from = Spot {
                seconds: seconds - 3.0,
                track: Some(track),
                down: 0.0,
            };
            Some(Gesture::Marquee {
                from,
                to: Spot {
                    seconds,
                    track: Some(track),
                    down: 1.0,
                },
            })
        } else if (5.0..6.5).contains(&ten)
            && let Some(item) = near.first()
        {
            let by = (ten - 5.0) * 0.6;
            Some(Gesture::Item {
                item: item.id,
                how: timeline::Reshape::Move,
                track,
                start: item.position + by,
                end: item.position + item.length + by,
                fade_in: item.fade_in.seconds,
                fade_out: item.fade_out.seconds,
            })
        } else {
            None
        };
        self.studio.hold(tool, gesture);
        // Their playhead: 12 s playing in every 20, from their place.
        let cycle = (t + 3.0 * self.n as f64) % 20.0;
        let by = self.studio.who().author;
        let mut view = |action: TimelineAction| {
            let _ = self.studio.execute(Request { by, action: action.into() }, now);
        };
        if (now as u64 / STEP_MS) % 6 == self.n as u64 % 6 {
            view(TimelineAction::SetEditCursor {
                at: (centre - 3.0).max(0.0) + cycle.min(12.0),
            });
        }
        // What they have selected, now and then.
        if (t * 10.0) as u64 % 30 == (self.n as u64 * 10) % 30 {
            match ((t / 3.0) as usize + self.n) % 3 {
                0 => view(TimelineAction::SelectItems {
                    items: near.iter().map(|item| item.id).collect(),
                    how: Pick::Only,
                }),
                1 => view(TimelineAction::SetRazor {
                    areas: vec![RazorArea {
                        track,
                        range: Range {
                            start: seconds - 1.0,
                            end: seconds + 1.0,
                        },
                    }],
                    how: Pick::Only,
                }),
                _ => view(TimelineAction::SetTimeSelection {
                    range: Some(Range {
                        start: seconds - 1.5,
                        end: seconds + 1.5,
                    }),
                }),
            }
        }
        if t >= self.next_edit {
            self.next_edit = t + EDIT_EVERY;
            self.edits += 1;
            let kind = (self.edits as usize + self.n) % KINDS;
            let actions = edit(kind, &project, track, seconds, self.edits);
            let named: Vec<Action> = actions.into_iter().filter_map(named).collect();
            if !named.is_empty() {
                let _span = tracing::info_span!("crowd.edit", person = self.n, kind).entered();
                let _ = self.studio.execute_all(by, named, now);
            }
        }
        // Presence every step, as a window sends it (about thirty a second).
        self.studio.send_presence(now);
        if (now as u64 / STEP_MS).is_multiple_of(15) {
            self.studio.heartbeat(now);
        }
    }
}

/// The `kind`th edit, made near `seconds` on `track` (the `n`th this person
/// makes, so a change made is unmade the next time round).
fn edit(kind: usize, project: &ProjectState, track: TrackId, seconds: f64, n: u64) -> Vec<ProjectAction> {
    let back = if n.is_multiple_of(2) { 1.0 } else { -1.0 };
    let tracks = project.tracks.all();
    let strip = StripId::Track(track);
    match kind {
        // A group of items moved together, half a second.
        0 => {
            let group: Vec<&item::Item> = project
                .items
                .all()
                .iter()
                .filter(|item| item.position < seconds + 4.0 && item.position + item.length > seconds - 4.0)
                .take(6)
                .collect();
            group
                .iter()
                .map(|item| {
                    ProjectAction::Item(ItemAction::MoveItem {
                        id: item.id,
                        track: item.track,
                        position: (item.position + 0.5 * back).max(0.0),
                    })
                })
                .collect()
        }
        // A note written into a MIDI item.
        1 => {
            let Some(item) = project
                .items
                .all()
                .iter()
                .filter(|item| item.kind == "midi")
                .min_by(|a, b| (a.position - seconds).abs().total_cmp(&(b.position - seconds).abs()))
            else {
                return Vec::new();
            };
            let Some(mut content) = MidiItem::from_data(&item.data) else {
                return Vec::new();
            };
            let id = NoteId(content.notes.keys().map(|id| id.0).max().unwrap_or(0) + 1);
            let at = (n as i64 * 240) % content.length.max(960);
            content.notes.insert(id, Note::new(at, 240, 60 + (n % 12) as u8, 96));
            vec![ProjectAction::Item(ItemAction::SetItemData {
                id: item.id,
                data: content.write_into(&item.data),
            })]
        }
        // A volume turned.
        2 => vec![ProjectAction::Mixer(MixerAction::SetVolume {
            id: strip,
            gain: if back > 0.0 { 1.4 } else { 0.7 },
        })],
        // A track renamed, and named back the next time.
        3 => {
            let Some(own) = tracks.iter().find(|own| own.id == track) else {
                return Vec::new();
            };
            let name = own
                .name
                .strip_suffix(" (edited)")
                .map_or_else(|| format!("{} (edited)", own.name), str::to_owned);
            vec![ProjectAction::Track(TrackAction::RenameTrack { id: track, name })]
        }
        // A track recoloured.
        4 => vec![ProjectAction::Mixer(MixerAction::SetColor {
            id: track,
            color: Some(0x40_80_ff_u32.rotate_left((n % 24) as u32) & 0xff_ff_ff),
        })],
        // A track moved among its siblings, one place.
        5 => {
            let Some(at) = tracks.iter().position(|own| own.id == track) else {
                return Vec::new();
            };
            let parent = tracks[at].parent;
            let sibling = tracks
                .iter()
                .enumerate()
                .skip(at + 1)
                .find(|(_, other)| other.parent == parent && !project.tracks.is_within(other.id, track))
                .map(|(at, _)| at);
            sibling.map_or_else(Vec::new, |to| {
                vec![ProjectAction::Track(TrackAction::MoveTrack {
                    id: track,
                    to: to as u32,
                    parent,
                })]
            })
        }
        // An action: a mute pressed (and let go the next time).
        _ => vec![ProjectAction::Mixer(MixerAction::SetMute {
            id: strip,
            muted: back > 0.0,
        })],
    }
}
