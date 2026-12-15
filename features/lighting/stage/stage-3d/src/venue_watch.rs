//! The rig followed live: the venue's files read again when they change
//! (Studio's `patch.*` on a paired session writes them), so a fixture
//! moved, repatched or regrouped shows at once with no restart.
//!
//! Addresses and channel layouts are read from [`VenueRes`] every frame
//! (`resolve_live_dmx`), so replacing its fixtures is enough for the
//! lights; a fixture's hang is its root entity's transform, set again here
//! by the rule `spawn_venue` rigged it with. A fixture added or taken out
//! changes which entities there are: that's still a restart (said in the
//! log), the rest of the edit is taken.

use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use bevy::prelude::*;

use crate::controls::VenueDir;
use crate::spawn::{Fixture, RigSurfaces, VenueRes, nearest_rig_surface, rig_to_surface};
use crate::venue::Venue;

/// How often the venue's files are looked at.
const EVERY: Duration = Duration::from_millis(250);

/// The files a rig edit writes, and the venue-local layer.
const FILES: [&str; 4] = ["fixtures.json", "groups.json", "palettes.json", crate::venue_layer::FILE];

/// How often the watch looks, where not [`EVERY`] (a test's zero).
#[derive(Resource, Clone, Copy)]
pub struct WatchEvery(pub Duration);

/// When each of [`FILES`] was last written, and its length.
type Stamp = Vec<(Option<SystemTime>, u64)>;

fn stamp(dir: &Path) -> Stamp {
    FILES
        .iter()
        .map(|name| std::fs::metadata(dir.join(name)).map_or((None, 0), |meta| (meta.modified().ok(), meta.len())))
        .collect()
}

/// What the watch last saw, and when it looked.
#[derive(Default)]
pub struct Seen {
    stamp: Option<Stamp>,
    looked: Option<Instant>,
}

/// The venue read again when its files change: its fixtures, groups,
/// palettes and patch replaced, and each fixture's root hung again.
pub fn venue_watch(
    dir: Res<VenueDir>,
    every: Option<Res<WatchEvery>>,
    mut venue: ResMut<VenueRes>,
    surfaces: Option<Res<RigSurfaces>>,
    mut seen: Local<Seen>,
    mut fixtures: Query<(Entity, &mut Fixture, &mut Transform)>,
    mut commands: Commands,
) {
    let Some(dir) = dir.0.as_deref() else { return };
    let now = Instant::now();
    let every = every.map_or(EVERY, |e| e.0);
    if seen.looked.is_some_and(|at| now.duration_since(at) < every) {
        return;
    }
    seen.looked = Some(now);
    let stamp = stamp(dir);
    let first = seen.stamp.is_none();
    if seen.stamp.as_ref() == Some(&stamp) {
        return;
    }
    seen.stamp = Some(stamp);
    if first {
        return;
    }
    let read = match Venue::load(dir) {
        Ok(read) => read,
        Err(why) => {
            tracing::warn!(venue = %dir.display(), %why, "visualizer-3d: the venue changed and doesn't read; the last one kept");
            return;
        }
    };
    if read.fixtures.len() != venue.0.fixtures.len() {
        tracing::warn!(venue = %dir.display(), was = venue.0.fixtures.len(), now = read.fixtures.len(), "visualizer-3d: fixtures added or taken out: open the view again to draw them");
        return;
    }
    let surfaces = surfaces.map(|s| s.0.clone()).unwrap_or_default();
    for (entity, mut fixture, mut transform) in &mut fixtures {
        let Some(record) = read.fixtures.get(fixture.index) else { continue };
        let at = record.position.to_vec3();
        let (parent, local_pos, local_rot) = nearest_rig_surface(at, &surfaces).map_or_else(
            || (None, at, record.orientation()),
            |surface| {
                let (local_pos, local_rot) = rig_to_surface(at, record.orientation(), &surface);
                (Some(surface.entity), local_pos, local_rot)
            },
        );
        transform.translation = local_pos;
        transform.rotation = local_rot;
        fixture.base_rot = local_rot;
        match parent {
            Some(anchor) => commands.entity(entity).insert(ChildOf(anchor)),
            None => commands.entity(entity).remove::<ChildOf>(),
        };
    }
    let venue = &mut venue.0;
    venue.fixtures = read.fixtures;
    venue.group_records = read.group_records;
    venue.palettes = read.palettes;
    venue.overridden = read.overridden;
    venue.patch = std::sync::OnceLock::new();
    tracing::info!(venue = %dir.display(), "visualizer-3d: the venue changed: rig followed");
}
