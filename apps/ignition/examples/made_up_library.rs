//! The made-up library (library-bundle's: keyflow's fixture charts as
//! songs, one setlist, never anyone's real music) written into a folder, as
//! `Songs/` and `Setlists/`: for shots and galleries of Ignition with a set,
//! started with `STUDIO_SONGS` and `STUDIO_SETLISTS` pointing there.
//!
//! `cargo run --profile release-fast -p ignition --example made_up_library -- <folder>`

fn main() -> Result<(), String> {
    let root = std::env::args().nth(1).ok_or("made_up_library <folder>")?;
    let folders = library_bundle::Folders::in_root(std::path::Path::new(&root));
    let store = studio_assembly::setlist_store(folders.songs.clone(), folders.setlists.clone());
    let today = launcher_model::days_of(launcher_home::today());
    library_bundle::give_made_up(&folders, today, &store)?;
    let set = library_bundle::setlist_named(&store, library_bundle::MADE_UP_SET).ok_or("the made-up set didn't read")?;
    println!("{}", set.0);
    Ok(())
}
