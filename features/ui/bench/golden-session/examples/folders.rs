//! The golden session's folders, as a tree: each folder's name, indented by
//! how deep it is. `cargo run -p golden-session --example folders`

fn main() {
    let project = golden_session::project();
    let tracks = project.tracks.all();
    let depth = |mut id: track::TrackId| {
        let mut n = 0;
        while let Some(parent) = tracks.iter().find(|track| track.id == id).and_then(|track| track.parent) {
            (id, n) = (parent, n + 1);
        }
        n
    };
    for track in tracks {
        if tracks.iter().any(|inside| inside.parent == Some(track.id)) {
            println!("{}{}", "  ".repeat(depth(track.id)), track.name);
        }
    }
}
