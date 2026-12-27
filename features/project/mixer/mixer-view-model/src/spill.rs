//! A temporary filter on the mixer only. Do not change folders in the arrangement.
use project::ProjectState;
use std::collections::BTreeSet;
use track::TrackId;

pub fn members(song: &ProjectState, root: TrackId, vca: bool) -> BTreeSet<TrackId> {
    let mut found = BTreeSet::from([root]);
    let mut work = vec![root];
    while let Some(id) = work.pop() {
        let mut visit = |other| {
            if found.insert(other) {
                work.push(other)
            }
        };
        if vca {
            for f in song.groups.followers(id, group::Family::Vca) {
                visit(f.track)
            }
        } else {
            for t in song.tracks.all().iter().filter(|t| t.parent == Some(id)) {
                visit(t.id)
            }
            for send in song.routing.sends().iter().filter(|s| {
                s.audio.is_some() && matches!(s.to,routing::Destination::Track{track,channels} if track==id && channels.start==0)
            }) {
                visit(send.from);
            }
        }
    }
    found
}
