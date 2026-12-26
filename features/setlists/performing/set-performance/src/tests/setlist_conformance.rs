//! The performer keeps the setlist contract's promises for performers,
//! over an engine in memory.

use std::{
    path::Path,
    sync::{Arc, Mutex},
};

use crate::{Engine, Performer};
use project::{ProjectAction, ProjectState};
use setlist::{Details, Piece, SetlistAction, SetlistId, SetlistStore};
use setlist_fake::MemoryStore;
use song::{LibraryAction, Song, SongId};

/// An engine that loads any folder as an empty project.
#[derive(Default)]
struct Empty(Mutex<ProjectState>);

impl Engine for Empty {
    fn load(&self, _: &Path) -> Result<(), String> {
        *self.0.lock().unwrap() = ProjectState::default();
        Ok(())
    }
    fn project(&self) -> ProjectState {
        self.0.lock().unwrap().clone()
    }
    fn change(&self, actions: Vec<ProjectAction>) -> Result<(), String> {
        let mut project = self.0.lock().unwrap();
        for action in &actions {
            *project = project.apply(action).map_err(|why| why.to_string())?;
        }
        Ok(())
    }
    fn locate(&self, _: f64, _: bool) -> Result<(), String> {
        Ok(())
    }
    fn stop(&self) {}
    fn playing(&self) -> bool {
        true
    }
    fn is_open(&self, _: &Path) -> bool {
        true
    }
    fn rate(&self) -> u32 {
        48_000
    }
}

fn sunday() -> Performer<Empty> {
    let store = MemoryStore::new();
    for title in ["One", "Two"] {
        store
            .change_library(LibraryAction::PutSong {
                song: Song::titled(title),
                folder: None,
            })
            .unwrap();
    }
    let id = SetlistId("sunday".into());
    store
        .execute(SetlistAction::CreateSetlist {
            id: id.clone(),
            name: "Sunday".into(),
            details: Details::default(),
        })
        .unwrap();
    for piece in [
        Piece::Section { name: "Top Set".into() },
        Piece::song(SongId("one".into()), ""),
        Piece::song(SongId("two".into()), ""),
    ] {
        store
            .execute(SetlistAction::AddEntry {
                setlist: id.clone(),
                piece,
                at: None,
            })
            .unwrap();
    }
    Performer::new(Empty::default(), Arc::new(store))
}

setlist_conformance::suite!(performer sunday);
