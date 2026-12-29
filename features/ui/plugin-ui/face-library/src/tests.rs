use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::*;

fn factory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("factory")
}

fn scratch(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("face-library-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("a scratch folder");
    folder
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &target)
        } else {
            std::fs::copy(entry.path(), target).map(|_| ()).unwrap()
        }
    }
}

#[test]
fn the_factory_faces_load_without_a_refusal() {
    let library = Library::open(vec![(factory(), Origin::Factory)], effect_schemas::all());
    assert!(library.refused().is_empty(), "{:#?}", library.refused());
    for schema in effect_schemas::all() {
        if let Some(pro) = library.pro(&schema.effect) {
            assert_eq!(
                pro.face.uncovered(),
                [""; 0],
                "{}'s Pro has a control for every parameter",
                schema.effect
            );
        }
    }
    let la2a = library.find("fts.comp.la2a-gray").expect("the LA-2A face");
    assert_eq!(la2a.origin, Origin::Factory);
    assert_eq!(library.faces("comp", "la2a").count(), 1);
    assert!(
        la2a.catalog
            .param(&frame::surface::proto::ParamAddr::new("opto/peak_reduction"))
            .is_some()
    );
    let eq = library.pro("eq").expect("the EQ Pro");
    assert_eq!(eq.face.id(), "fts.eq.pro");
    assert!(eq.catalog.param(&frame::surface::proto::ParamAddr::new("eq/b24_freq")).is_some());
}

#[test]
fn a_templated_control_shows_each_of_its_items() {
    let shown = vec!["eq/b{n}_freq".to_string(), "eq/range".to_string()];
    let text = "band {n} name: bind eq/b{n}_name";
    let items = [(1, 24)];
    assert!(super::shows("eq/range", &shown, text, &items));
    assert!(super::shows("eq/b1_freq", &shown, text, &items));
    assert!(super::shows("eq/b12_freq", &shown, text, &items));
    assert!(super::shows("eq/b24_freq", &shown, text, &items));
    // Named by a template in the document's text, a node's expression.
    assert!(super::shows("eq/b3_name", &shown, text, &items));
    // Past the template's items, or not the template's field.
    assert!(!super::shows("eq/b25_freq", &shown, text, &items));
    assert!(!super::shows("eq/b0_freq", &shown, text, &items));
    assert!(!super::shows("eq/b3_gain", &shown, text, &items));
    // No template, nothing it names.
    assert!(!super::shows("eq/b1_freq", &shown, text, &[]));
}

#[test]
fn a_bad_package_is_refused_and_the_rest_still_load() {
    let local = scratch("bad");
    copy(&factory().join("comp/la2a-gray"), &local.join("mine"));
    let manifest = local.join("mine").join(manifest::FILE);
    let text = std::fs::read_to_string(&manifest)
        .unwrap()
        .replace("fts.comp.la2a-gray", "me.comp.la2a")
        .replace("param la2a_gain", "param la2a_volume");
    std::fs::write(&manifest, text).unwrap();
    std::fs::create_dir_all(local.join("junk")).unwrap();
    std::fs::write(local.join("junk").join(manifest::FILE), "{{{ not styx").unwrap();

    let library = Library::open(
        vec![(factory(), Origin::Factory), (local.clone(), Origin::Local)],
        effect_schemas::all(),
    );
    assert!(library.find("fts.comp.la2a-gray").is_some());
    assert!(library.find("me.comp.la2a").is_none());
    let reasons: Vec<String> = library.refused().iter().map(ToString::to_string).collect();
    assert_eq!(reasons.len(), 2, "{reasons:#?}");
    assert!(reasons.iter().any(|r| r.contains("no parameter \"la2a_volume\"")), "{reasons:#?}");
    assert!(reasons.iter().any(|r| r.starts_with("junk refused")), "{reasons:#?}");
}

#[test]
fn a_document_binding_a_control_the_mapping_lacks_is_refused() {
    let local = scratch("unmapped");
    copy(&factory().join("comp/la2a-gray"), &local.join("mine"));
    let manifest = local.join("mine").join(manifest::FILE);
    let text = std::fs::read_to_string(&manifest)
        .unwrap()
        .replace("fts.comp.la2a-gray", "me.comp.la2a");
    // The document still has its Sidechain View switch; the mapping drops it.
    let text = text.replace("    \"opto/sc_view\" {\n        label \"Sidechain View\"\n        range (0 1)\n        default 0\n        labels (Off On)\n        local true\n    }\n", "");
    std::fs::write(&manifest, text).unwrap();
    let library = Library::open(vec![(local, Origin::Local)], effect_schemas::all());
    let all: Vec<String> = library.refused().iter().map(ToString::to_string).collect();
    assert!(all.iter().any(|r| r.contains("opto/sc_view")), "{all:#?}");
}

#[test]
fn a_persons_package_replaces_the_factorys_and_reloads_when_saved() {
    let local = scratch("fork");
    copy(&factory().join("comp/la2a-gray"), &local.join("la2a-mine"));
    let manifest = local.join("la2a-mine").join(manifest::FILE);
    let original = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, original.replace("name \"LA-2A\"", "name \"My LA-2A\"")).unwrap();

    let mut library = Library::open(
        vec![(factory(), Origin::Factory), (local.clone(), Origin::Local)],
        effect_schemas::all(),
    );
    let la2a = library.find("fts.comp.la2a-gray").unwrap();
    assert_eq!(la2a.origin, Origin::Local);
    assert_eq!(la2a.face.manifest().name, "My LA-2A");
    assert!(!library.reload_if_changed());

    // Saved with a mistake: refused, and the factory's is back.
    std::fs::write(&manifest, original.replace("default 23.2", "default 230")).unwrap();
    bump(&manifest);
    assert!(library.reload_if_changed());
    assert_eq!(library.find("fts.comp.la2a-gray").unwrap().origin, Origin::Factory);
    assert_eq!(library.refused().len(), 1);

    // Fixed: the person's again.
    std::fs::write(&manifest, original.replace("name \"LA-2A\"", "name \"Fixed\"")).unwrap();
    bump(&manifest);
    assert!(library.reload_if_changed());
    assert_eq!(library.find("fts.comp.la2a-gray").unwrap().face.manifest().name, "Fixed");
    assert!(library.refused().is_empty());
}

#[test]
fn a_persons_second_pro_is_found_by_name_and_stands_in_for_nothing() {
    let local = scratch("second-pro");
    copy(&factory().join("comp/pro"), &local.join("mine"));
    let manifest = local.join("mine").join(manifest::FILE);
    let original = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, original.replace("id fts.comp.pro", "id me.comp.pro")).unwrap();
    let mut library = Library::open(vec![(factory(), Origin::Factory), (local, Origin::Local)], effect_schemas::all());
    assert!(library.refused().is_empty(), "{:#?}", library.refused());
    assert!(library.find("me.comp.pro").is_some());
    assert_eq!(library.pro("comp").unwrap().face.id(), "fts.comp.pro");

    // Under the factory's id it is the effect's own Pro.
    std::fs::write(&manifest, original).unwrap();
    bump(&manifest);
    assert!(library.reload_if_changed());
    let pro = library.pro("comp").unwrap();
    assert_eq!((pro.face.id(), &pro.origin), ("fts.comp.pro", &Origin::Local));
}

/// A file's time moved on, so a write within the clock's resolution is
/// still seen as a change.
fn bump(path: &Path) {
    let file = std::fs::File::options().append(true).open(path).unwrap();
    let later = std::fs::metadata(path).unwrap().modified().unwrap() + std::time::Duration::from_secs(2);
    file.set_modified(later).unwrap();
}

#[test]
fn a_missing_folder_holds_nothing() {
    let library = Library::open(vec![(PathBuf::from("/nonexistent/faces"), Origin::Local)], effect_schemas::all());
    assert!(library.packages().is_empty());
    assert!(library.refused().is_empty());
}

#[test]
fn the_local_folder_is_the_environments_or_the_data_folders() {
    assert_eq!(local_folder(Some("/x".into()), Some("/d".into())), Some(PathBuf::from("/x")));
    assert_eq!(local_folder(None, Some("/d".into())), Some(PathBuf::from("/d/studio/Faces")));
}

#[test]
fn every_factory_file_is_carried_in_the_binary() {
    fn walk(root: &Path, folder: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, out)
            } else {
                out.push(path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"))
            }
        }
    }
    let mut on_disk = Vec::new();
    walk(&factory(), &factory(), &mut on_disk);
    on_disk.sort();
    let mut carried: Vec<String> = factory::FILES
        .iter()
        .copied()
        .flatten()
        .map(|(path, _)| (*path).to_string())
        .collect();
    carried.sort();
    assert_eq!(carried, on_disk, "list each factory file in src/factory/<effect>.rs");
}

#[test]
fn the_carried_factory_unpacks_and_loads() {
    let at = factory::unpacked(&factory::FILES.concat(), &scratch("unpacked")).unwrap();
    let library = Library::open(vec![(at, Origin::Factory)], effect_schemas::all());
    assert!(library.refused().is_empty(), "{:#?}", library.refused());
    assert!(library.pro("comp").is_some());
}

/// The folder a release build was made in moves on to other commits, and a
/// newer build is started beside an older window: neither changes what the
/// older one reads.
#[test]
fn a_build_reads_its_own_packages_whatever_is_built_after_it() {
    let cache = scratch("two-builds");
    let read = |at: &Path| std::fs::read_to_string(at.join("eq/pro/face.styx")).unwrap();
    let first = factory::unpacked(&[("eq/pro/face.styx", b"first")], &cache).unwrap();
    let next = factory::unpacked(&[("eq/pro/face.styx", b"next")], &cache).unwrap();
    assert_eq!((read(&first), read(&next)), ("first".into(), "next".into()));
    assert_eq!(factory::unpacked(&[("eq/pro/face.styx", b"first")], &cache).unwrap(), first);
    assert_eq!(factory::folder(&cache).unwrap() == factory(), cfg!(debug_assertions));
}

#[test]
fn what_builds_long_gone_unpacked_is_removed_but_for_the_last_two() {
    let cache = scratch("tidied");
    std::fs::create_dir(cache.join("peaks")).unwrap();
    let build = |day: u64| {
        let at = factory::unpacked(&[("eq/pro/face.styx", &day.to_le_bytes())], &cache).unwrap();
        let when = SystemTime::UNIX_EPOCH + Duration::from_secs(day * 86_400);
        std::fs::File::open(&at).unwrap().set_modified(when).unwrap();
        at
    };
    let builds = [1, 2, 3, 4].map(build);
    let own = factory::unpacked(&[("eq/pro/face.styx", b"own")], &cache).unwrap();
    assert_eq!(builds.each_ref().map(|at| at.is_dir()), [false, false, true, true]);
    assert!(own.is_dir() && cache.join("peaks").is_dir());
}

/// No right to write, a full disk: said, and never a panic.
#[test]
fn a_cache_that_cannot_be_written_is_an_error() {
    let file = scratch("no-cache").join("file");
    std::fs::write(&file, "not a folder").unwrap();
    assert!(factory::unpacked(&[("eq/pro/face.styx", b"own")], &file).is_err());
}

/// One amp package serves the amp simulator and the capture player: each
/// effect finds it under its own id, drawn from the one folder.
#[test]
fn an_amp_face_serves_both_amp_effects_from_one_folder() {
    let library = Library::open(vec![(factory(), Origin::Factory)], effect_schemas::all());
    let simulator = library.find("fts.amp-sim.ac30").expect("the simulator's AC30");
    let player = library.find("fts.nam.ac30").expect("the capture player's AC30");
    assert_eq!(simulator.face.manifest().effect, "amp-sim");
    assert_eq!(player.face.manifest().effect, "nam");
    assert_eq!(simulator.folder, player.folder);
    assert!(!factory().join("nam/ac30").exists(), "carried once");
}

/// A tail's times are looked up by frequency, against the spectrum they
/// belong to: the same points over the same band, down to no time at all.
#[test]
fn a_tails_times_lie_on_the_spectrums_band() {
    use frame::feed::proto::FeedKind;
    let band = |feed: &str| match super::feed_kind(feed) {
        FeedKind::Spectrum {
            bins,
            f_min,
            f_max,
            floor_db,
        } => Some((bins, f_min, f_max, floor_db)),
        _ => None,
    };
    let (bins, f_min, f_max, _) = band("spectrum_wet").expect("a spectrum");
    assert_eq!(band("tail_curve"), Some((bins, f_min, f_max, 0.0)));
    assert_eq!(band("tail_seconds"), None, "one time for the whole");
}

/// Wait for what another thread does.
fn until(done: impl Fn() -> bool) {
    let given_up = std::time::Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(std::time::Instant::now() < given_up, "it never came");
        std::thread::yield_now();
    }
}

/// The window goes on while the library is read, and has it once it is.
#[test]
fn a_library_loaded_is_empty_until_its_read() {
    let local = scratch("loaded");
    copy(&factory().join("comp/pro"), &local.join("mine"));
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let start = move || {
        wait.recv().expect("told to go");
        Library::open(vec![(local, Origin::Local)], effect_schemas::all())
    };
    let library = Arc::new(RwLock::new(Library::unread(Vec::new(), Vec::new())));
    let reads = Arc::new(Reads::default());
    load(start, &library, &Wanted::default(), &reads, Duration::from_millis(1));
    assert!(library.read().unwrap().packages().is_empty());
    assert!(!library.read().unwrap().is_read("comp"));
    assert_eq!(reads.count(), 0);
    go.send(()).expect("it waits");
    until(|| reads.count() > 0);
    assert!(!library.read().unwrap().packages().is_empty());
    assert!(library.read().unwrap().is_read("comp"));
}

/// What a window asks for is read, the last asked first, and nothing else
/// until everything is; and that is what reading it all at once gives.
#[test]
fn what_is_asked_for_is_read_and_the_rest_when_all_is() {
    let folders = || vec![(factory(), Origin::Factory)];
    let wanted = Wanted::default();
    wanted.ask("comp");
    wanted.ask("eq");
    let mut steps: Vec<[bool; 3]> = Vec::new();
    let mut seen: Vec<Arc<Package>> = Vec::new();
    let mut last = Library::unread(Vec::new(), Vec::new());
    let reader = Reader::of(Library::unread(folders(), effect_schemas::all()));
    // Once both are there nothing goes on by itself: all is asked for then.
    reader.run(&wanted, Duration::ZERO, |now| {
        steps.push(["eq", "comp", "reverb"].map(|effect| now.is_read(effect)));
        seen.extend(now.pro("eq").cloned());
        last = now.clone();
        if steps.len() == 3 {
            wanted.ask_all();
        }
        !now.waiting.as_ref().is_some_and(BTreeSet::is_empty)
    });
    assert_eq!(steps[..3], [[false; 3], [true, false, false], [true, true, false]]);
    assert_eq!(steps.last(), Some(&[true; 3]));
    // The same package all along: what's drawn with it isn't drawn anew.
    assert!(seen.iter().all(|one| Arc::ptr_eq(one, &seen[0])));
    let ids = |library: &Library| library.packages().iter().map(|p| p.face.id().to_string()).collect::<Vec<_>>();
    assert_eq!(ids(&last), ids(&Library::open(folders(), effect_schemas::all())));
}

/// A file saved is read again with what was read, and nothing more.
#[test]
fn a_saved_file_is_read_again_without_the_rest() {
    let local = scratch("asked");
    copy(&factory().join("comp/pro"), &local.join("comp"));
    copy(&factory().join("eq/pro"), &local.join("eq"));
    let manifest = local.join("comp").join(manifest::FILE);
    let wanted = Wanted::default();
    wanted.ask("comp");
    let mut puts = 0;
    let reader = Reader::of(Library::unread(vec![(local, Origin::Local)], effect_schemas::all()));
    reader.run(&wanted, Duration::from_millis(1), |now| {
        puts += 1;
        assert!(!now.is_read("eq") && now.pro("eq").is_none());
        match puts {
            2 => {
                assert!(now.find("fts.comp.pro").is_some());
                let saved = std::fs::read_to_string(&manifest)
                    .unwrap()
                    .replace("id fts.comp.pro", "id me.comp.pro");
                std::fs::write(&manifest, saved).unwrap();
                bump(&manifest);
            }
            3 => assert!(now.is_read("comp") && now.find("me.comp.pro").is_some()),
            _ => {}
        }
        puts < 3
    });
    assert_eq!(puts, 3);
}

/// An effect with no package isn't waited for once the folders are known.
#[test]
fn an_effect_with_no_package_is_known_to_have_none() {
    let library = Library::unread(Vec::new(), effect_schemas::all());
    assert!(!library.is_read("comp"));
    assert!(Reader::of(library).library.is_read("comp"));
}

#[test]
fn a_watched_library_has_a_saved_file_and_ends_with_its_owner() {
    let local = scratch("watched");
    copy(&factory().join("comp/pro"), &local.join("mine"));
    let manifest = local.join("mine").join(manifest::FILE);
    let library = Library::open(vec![(local, Origin::Local)], effect_schemas::all());
    let library = Arc::new(RwLock::new(library));
    let reads = watch(&library, Duration::from_millis(1));
    let saved = std::fs::read_to_string(&manifest)
        .unwrap()
        .replace("id fts.comp.pro", "id me.comp.pro");
    std::fs::write(&manifest, saved).unwrap();
    bump(&manifest);
    until(|| library.read().unwrap().find("me.comp.pro").is_some());
    until(|| reads.count() > 0);
    // Its owner gone, the thread lets go of the count and ends.
    drop(library);
    until(|| Arc::strong_count(&reads) == 1);
}

#[test]
fn saturation_offers_parallel_and_punch_tape_on_every_band() {
    let library = Library::open(vec![(factory(), Origin::Factory)], effect_schemas::all());
    let pro = library.pro("saturation").expect("the saturation Pro");
    assert!(pro.face.uncovered().is_empty());
    let choice = |addr: &str| pro.catalog.param(&frame::surface::proto::ParamAddr::new(addr)).unwrap().display(1.);
    assert_eq!(choice("sat/profile"), "Deluxe Parallel");
    for band in 1..=6 {
        assert_eq!(choice(&format!("sat/mb_style_{band}")), "Punch Tape");
    }
}

/// What a future that never has to wait answers.
fn now<T>(work: impl Future<Output = T>) -> T {
    let mut work = std::pin::pin!(work);
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    match work.as_mut().poll(&mut context) {
        std::task::Poll::Ready(answer) => answer,
        std::task::Poll::Pending => panic!("it waits for something"),
    }
}

#[test]
fn a_page_without_folders_fetches_what_a_phone_draws_and_nothing_else() {
    let asked = std::cell::RefCell::new(Vec::new());
    let get = |path: String| {
        asked.borrow_mut().push(path.clone());
        std::future::ready(std::fs::read(factory().join(path)).ok())
    };
    let schemas = effect_schemas::all();
    let mut library = Library::awaiting(schemas.iter().map(|schema| schema.effect.clone()));
    assert!(!library.is_read("comp"));
    library.arrived("comp", now(fetched::on_a_phone("comp", &schemas, get)));
    assert!(library.is_read("comp") && !library.is_read("eq"));
    let comp = library.pro("comp").expect("its Pro").at(Some(Place::Phone));
    assert!(comp.face.manifest().phone.is_some());
    // The same drawing a computer has from its folder.
    let there = Library::open(vec![(factory().join("comp"), Origin::Factory)], schemas.clone());
    let there = there.pro("comp").expect("its Pro").at(Some(Place::Phone));
    assert_eq!(comp.face.size(), there.face.size());
    assert_eq!(comp.scene, there.scene);
    assert!(
        asked
            .borrow()
            .iter()
            .all(|path| path.contains("phone") || path.ends_with("face.styx")),
        "{asked:?}"
    );

    library.arrived("no-such", now(fetched::on_a_phone("no-such", &schemas, get)));
    assert!(library.pro("no-such").is_none(), "one that isn't served is known not to be");
    assert!(library.refused()[0].reasons[0].contains("isn't there"));
}
