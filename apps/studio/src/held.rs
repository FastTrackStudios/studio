//! The items copied or cut last, for the next paste, in this song or in the
//! one opened after it. An item names its media from its song's own folder:
//! pasted in another song, that name is of nothing there, or of another
//! recording, so there it's named by its whole path.

use std::path::{Path, PathBuf};

use item_editing::Piece;

#[derive(Default)]
pub(crate) struct Held {
    items: Vec<Piece>,
    /// Where the media of the song they were copied in is.
    from: Option<PathBuf>,
}

impl Held {
    /// `items` of a song whose media is named from `from`.
    pub(crate) fn new(items: Vec<Piece>, from: Option<PathBuf>) -> Held {
        Held { items, from }
    }

    /// The items, to be put in a song whose media is named from `here`.
    pub(crate) fn items_in(&self, here: Option<&Path>) -> Vec<Piece> {
        let mut items = self.items.clone();
        let Some(from) = self.from.as_deref().filter(|from| Some(*from) != here) else {
            return items;
        };
        let whole = |source: &str| {
            let there = from.join(source);
            // The same song, its folder moved since.
            let moved = here.is_some_and(|here| here.join(source).is_file()) && !there.is_file();
            (!source.is_empty() && Path::new(source).is_relative() && !moved).then(|| there.to_string_lossy().into_owned())
        };
        for Piece { item, .. } in &mut items {
            audio_item::change_sources(&mut item.data, whole);
            for take in &mut item.takes {
                audio_item::change_sources(&mut take.data, whole);
            }
        }
        items
    }
}

#[cfg(test)]
mod tests {
    use item::Item;

    use super::*;

    fn sources(held: &[Piece]) -> Vec<String> {
        audio_item::sources(held.iter().map(|piece| &piece.item))
            .map(str::to_owned)
            .collect()
    }

    /// Both songs have a `Media/Take 1.wav`, each its own: what's pasted
    /// plays the one it was copied with, its takes' too, and in its own song
    /// it's named as it was. What it has outside itself comes along.
    #[test]
    fn what_is_pasted_in_another_song_plays_what_it_played() {
        let root = tempfile::tempdir().expect("a folder");
        let [first, second, moved] = ["First", "Second", "Moved"].map(|name| root.path().join(name));
        for song in [&first, &second] {
            std::fs::create_dir_all(song.join("Media")).expect("a song");
            std::fs::write(song.join("Media/Take 1.wav"), song.to_string_lossy().as_bytes()).expect("a take");
        }
        let playing = |source: &str| item::KindData::from([(audio_item::SOURCE.to_owned(), item::KindValue::Text(source.into()))]);
        let away = "/elsewhere/loop.wav";
        let mut copied = Item::new(item::ItemId(1), track::TrackId(1), audio_item::KIND, 0.0, 1.0);
        copied.data = playing("Media/Take 1.wav");
        copied.takes = vec![
            item::Take::new(comping::LaneId(1), 0.0, playing("Media/Not here.wav")),
            item::Take::new(comping::LaneId(2), 0.0, playing(away)),
        ];
        let lanes = [
            comping::Lane::new(comping::LaneId(1), "1"),
            comping::Lane::new(comping::LaneId(2), "2"),
        ];
        let choice = comping::Choice::Lane(comping::LaneId(2));
        let own = project::ItemsOwn {
            comping: comping::Comping::from_parts(lanes, None, [], Some(choice)),
            ..project::ItemsOwn::default()
        };
        let piece = Piece {
            item: copied,
            own: own.clone(),
        };
        let held = Held::new(vec![piece.clone()], Some(first.clone()));
        assert_eq!(held.items_in(Some(&first)), std::slice::from_ref(&piece), "its own song");
        assert_eq!(held.items_in(Some(&second))[0].own, own);
        let there = |name: &str| first.join(name).to_string_lossy().into_owned();
        let whole = [there("Media/Take 1.wav"), there("Media/Not here.wav"), away.to_owned()];
        assert_eq!(sources(&held.items_in(Some(&second))), whole);
        assert_eq!(sources(&held.items_in(None)), whole, "a song with no folder yet");

        std::fs::rename(&first, &moved).expect("moved");
        assert_eq!(
            sources(&held.items_in(Some(&moved)))[0],
            "Media/Take 1.wav",
            "the same song, its folder moved"
        );
    }
}
