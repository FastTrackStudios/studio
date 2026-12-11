//! How long opening a setlist takes, step by step, on a real library:
//! `STUDIO_IOS_RECITAL=<a folder with Songs/ and Setlists/> cargo test -p
//! studio-ios open_timing -- --ignored --nocapture`. Each step timed as the
//! window does it on a setlist press.

use std::time::Instant;

use studio_engine::Output;

use crate::engine::PhoneEngine;
use crate::library::{self, Folders};

fn timed<T>(what: &str, run: impl FnOnce() -> T) -> T {
    let started = Instant::now();
    let done = run();
    println!("{what:<48} {:>8.1} ms", started.elapsed().as_secs_f64() * 1000.0);
    done
}

/// The Overview's rows as the window read them before `song_loader`:
/// the setlist's rows, then every song's session read where the set
/// didn't say its key, tempo or length (it never says tempo).
fn old_running_order(folders: &Folders, id: &setlist::SetlistId) -> Option<launcher_model::RunningOrder> {
    use setlist::SetlistStore as _;
    let store = studio_ios_assembly::setlist_store(folders.songs.clone(), folders.setlists.clone());
    let resolved = store.resolve(id.clone()).ok()?;
    let mut order = launcher_model::running_order(&resolved, &store.library());
    let songs: Vec<usize> = (0..order.songs().len()).collect();
    for n in songs {
        let row = order.rows.iter().position(|row| Some(row.entry) == order.songs().get(n).map(|row| row.entry))?;
        if library::wants_chart(&order.rows[row])
            && let Some(read) = library::read_song(&order, n)
        {
            library::fill_from(&mut order.rows[row], &read);
        }
    }
    Some(order)
}

#[test]
#[ignore = "needs STUDIO_IOS_RECITAL, a real library"]
fn open_timing() {
    let Some(root) = std::env::var_os("STUDIO_IOS_RECITAL") else { return };
    let folders = Folders::in_root(std::path::Path::new(&root));
    let home = timed("home (Home's lists)", || library::home(&folders, launcher_model::date_of(20_000)));
    let id = home.setlists.first().map(|card| card.id.clone()).expect("a setlist");
    let before_order = timed("before: every session read for the Overview", || old_running_order(&folders, &id)).expect("its order");
    let order = timed("after: the Overview from setlist + .song", || library::running_order(&folders, &id)).expect("its order");
    let missing = order.rows.iter().filter(|row| library::wants_chart(row)).count();
    println!("  {} rows, {} songs, {missing} still wanting their chart; same as before: {}", order.rows.len(), order.songs().len(), order == before_order);
    let before = &before_order.rows;
    for (now, was) in order.rows.iter().zip(before) {
        if now != was {
            println!("  differs: {:?}\n     was: {:?}", now.what, was.what);
        }
    }
    let read = timed("read_song 0 (one session: Chart's first song)", || library::read_song(&order, 0));
    let entry = order.songs()[0].entry;
    timed("before: the now-playing bar (Loaded, every session)", || {
        let order = old_running_order(&folders, &id).expect("its order");
        library::Loaded::of(&order, entry, library::read_song(&order, 0).as_ref())
    });
    timed("after: the now-playing bar, from memory", || library::Loaded::of(&order, entry, read.as_ref()));
    let loader = crate::song_loader::SongLoader::start();
    let started = Instant::now();
    loader.open(&order, 0);
    let mut got = 0;
    while got < order.songs().len() {
        for arrived in loader.arrived() {
            got += 1;
            if got == 1 || got == order.songs().len() {
                println!("{:<48} {:>8.1} ms", format!("loader: song {} read ({got} of {})", arrived.song + 1, order.songs().len()), started.elapsed().as_secs_f64() * 1000.0);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let phone = PhoneEngine::new(folders.clone(), Output::Null);
    timed("engine start", || phone.engine().map(drop)).expect("started");
    timed("load_song 0 (open the set on the engine)", || phone.load_song(&id, entry).map(drop)).expect("loaded");
    timed("load_song 1 (the next song)", || phone.load_song(&id, order.songs()[1].entry).map(drop)).expect("loaded");
    let fresh = PhoneEngine::new(folders.clone(), Output::Null);
    let third = order.songs()[2].entry;
    let started = Instant::now();
    timed("after: Play pressed (returns to the window)", || fresh.listen_soon(&id, Some(third))).expect("pressed");
    timed("after: where the set is, asked while it loads", || fresh.now());
    while !(fresh.now().playing && fresh.now().entry == Some(third)) {
        assert!(started.elapsed().as_secs() < 30, "never played");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    println!("{:<48} {:>8.1} ms", "after: ... and it plays (off the window)", started.elapsed().as_secs_f64() * 1000.0);
}
