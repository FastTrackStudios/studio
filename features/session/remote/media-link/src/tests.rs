use std::{
    collections::BTreeMap,
    fs,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use iroh::{Endpoint, EndpointAddr, RelayMode, SecretKey, endpoint::presets};
use media::MediaId;
use media_transfer::{Hash, Needed, Place, Takes, TransferError, Whole};
use tokio::{sync::watch, task::JoinHandle};

use crate::{
    MEDIA,
    away::{self, FetchError, Told, Wanted},
    home::{Home, Song},
};

async fn endpoint(key: SecretKey) -> Endpoint {
    Endpoint::builder(presets::Minimal)
        .relay_mode(RelayMode::Disabled)
        .secret_key(key)
        .alpns(vec![MEDIA.to_vec()])
        .clear_ip_transports()
        .bind_addr("127.0.0.1:0".parse::<SocketAddr>().unwrap())
        .unwrap()
        .bind()
        .await
        .unwrap()
}

/// Noise, another for each `seed`.
fn recording(seed: u64, length: usize) -> Vec<u8> {
    let mut state = seed;
    let mut next = || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 56) as u8
    };
    (0..length).map(|_| next()).collect()
}

struct Rig {
    dir: tempfile::TempDir,
    at: EndpointAddr,
    away: Endpoint,
    answering: JoinHandle<()>,
}

impl Rig {
    /// A home whose song plays `files`; `at_most` bytes a second go out.
    async fn new(files: &[(&'static str, Vec<u8>)], lets_in: bool, at_most: Option<u64>) -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("home");
        for (name, bytes) in files {
            let file = folder.join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, bytes).unwrap();
        }
        fs::create_dir_all(dir.path().join("away")).unwrap();
        let names = files.iter().map(|(name, _)| *name).filter(|name| !name.contains("Proxies"));
        let song = Song {
            folder,
            plays: names.map(MediaId::from).collect(),
        };
        let home = Home::new(
            Arc::new(move || Some(song.clone())),
            Arc::new(move |_| lets_in),
            Arc::new(move |_| at_most),
        );
        let door = endpoint(SecretKey::from_bytes(&[1; 32])).await;
        let at = EndpointAddr::new(door.id()).with_ip_addr(door.bound_sockets()[0]);
        let answering = tokio::spawn(async move {
            while let Some(incoming) = door.accept().await {
                let home = home.clone();
                tokio::spawn(async move {
                    if let Ok(connection) = incoming.await {
                        home.answer(connection).await;
                    }
                });
            }
        });
        Rig {
            dir,
            at,
            away: endpoint(SecretKey::from_bytes(&[2; 32])).await,
            answering,
        }
    }

    fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    fn here(&self) -> PathBuf {
        self.dir.path().join("away")
    }

    async fn line(&self) -> iroh::endpoint::Connection {
        self.away.connect(self.at.clone(), MEDIA).await.unwrap()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.answering.abort();
    }
}

fn part_of(whole: Whole, folder: &Path) -> PathBuf {
    folder.join(format!(".{}.part", whole.hash.hex()))
}

async fn whole_of(line: &iroh::endpoint::Connection, media: &str) -> Whole {
    away::about(line, &[media.into()]).await.unwrap()[0].whole.expect("home has it")
}

/// The line breaks ten times on the way: each goes on where the last stopped,
/// so all of it is sent once.
#[tokio::test(flavor = "multi_thread")]
async fn a_take_cut_ten_times_arrives_whole_and_no_part_of_it_twice() {
    let take = recording(7, 3_000_000);
    let rig = Rig::new(&[("Media/Take 1.wav", take.clone())], true, None).await;
    let file = rig.here().join("Media/Take 1.wav");
    let mut last = 0_u64;
    for cut in 1..=10_u64 {
        let line = rig.line().await;
        let whole = whole_of(&line, "Media/Take 1.wav").await;
        assert_eq!(
            whole,
            Whole {
                hash: Hash::of(&take),
                size: 3_000_000
            }
        );
        let (until, reached) = tokio::sync::oneshot::channel();
        let mut until = Some(until);
        let (mut first, before) = (None, last);
        let have = |have: u64| {
            first.get_or_insert(have);
            last = have;
            if have >= cut * 250_000 {
                until.take().map(|until| until.send(()));
            }
        };
        tokio::select! {
            fetched = away::fetch(&line, whole, &file, have) => panic!("it got there: {fetched:?}"),
            _ = reached => line.close(0_u32.into(), b"cut"),
        }
        assert_eq!(first, Some(before), "on from where the last one stopped");
        assert!(!file.exists(), "not under its name till it's whole");
        assert_eq!(fs::metadata(part_of(whole, file.parent().unwrap())).unwrap().len(), last);
    }
    let line = rig.line().await;
    let whole = whole_of(&line, "Media/Take 1.wav").await;
    let mut from = None;
    away::fetch(&line, whole, &file, |have| _ = from.get_or_insert(have)).await.unwrap();
    assert_eq!(from, Some(last), "on from the tenth");
    assert_eq!(fs::read(&file).unwrap(), take);
    assert!(!part_of(whole, file.parent().unwrap()).exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_damaged_part_is_thrown_away_and_fetched_again() {
    let take = recording(9, 400_000);
    let rig = Rig::new(&[("Media/Take.wav", take.clone())], true, None).await;
    let line = rig.line().await;
    let whole = whole_of(&line, "Media/Take.wav").await;
    let file = rig.here().join("Media/Take.wav");
    let part = part_of(whole, file.parent().unwrap());
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    // As a disk could leave it: as long as it was, and one byte another.
    let mut damaged = take[..100_000].to_vec();
    damaged[5] ^= 1;
    fs::write(&part, damaged).unwrap();
    assert_eq!(away::fetch(&line, whole, &file, |_| ()).await, Err(FetchError::Damaged));
    assert!(!part.exists() && !file.exists());
    assert_eq!(away::fetch(&line, whole, &file, |_| ()).await, Ok(()));
    assert_eq!(fs::read(&file).unwrap(), take);
    // Here already: nothing is asked for, even with home gone.
    line.close(0_u32.into(), b"");
    assert_eq!(away::fetch(&line, whole, &file, |_| ()).await, Ok(()));
}

#[tokio::test(flavor = "multi_thread")]
async fn another_file_of_that_name_is_left_as_it_is() {
    let rig = Rig::new(&[("Media/Take.wav", recording(3, 1_000))], true, None).await;
    let line = rig.line().await;
    let whole = whole_of(&line, "Media/Take.wav").await;
    let file = rig.here().join("Take.wav");
    fs::write(&file, b"mine").unwrap();
    let refused = away::fetch(&line, whole, &file, |_| ()).await;
    assert_eq!(refused, Err(FetchError::NameTaken("Take.wav".into())));
    assert_eq!(fs::read(&file).unwrap(), b"mine");
}

/// Only what the open song plays, only as it was offered, and only to a device
/// that's let in.
#[tokio::test(flavor = "multi_thread")]
async fn home_gives_the_songs_recordings_and_nothing_else() {
    let rig = Rig::new(&[("Media/Take.wav", recording(3, 1_000))], true, None).await;
    fs::write(rig.home().join("letter.txt"), b"private").unwrap();
    let line = rig.line().await;
    let asked = ["letter.txt", "../home/letter.txt", "Media/Gone.wav"].map(MediaId::from);
    let offered = away::about(&line, &asked).await.unwrap();
    assert!(offered.iter().all(|one| one.whole.is_none() && one.small.is_none()), "{offered:?}");
    // Its hash known all the same: it was never offered.
    let whole = Whole {
        hash: Hash::of(b"private"),
        size: 7,
    };
    assert_eq!(
        away::fetch(&line, whole, &rig.here().join("it"), |_| ()).await,
        Err(FetchError::NotThere)
    );

    // Recorded over since it was offered: the old one isn't sent for the new.
    let take = whole_of(&line, "Media/Take.wav").await;
    fs::write(rig.home().join("Media/Take.wav"), recording(4, 2_000)).unwrap();
    assert_eq!(
        away::fetch(&line, take, &rig.here().join("it"), |_| ()).await,
        Err(FetchError::NotThere)
    );

    let shut = Rig::new(&[("Media/Take.wav", recording(3, 1_000))], false, None).await;
    let line = shut.line().await;
    assert_eq!(away::about(&line, &["Media/Take.wav".into()]).await, Err(FetchError::NotThere));
}

/// Whoever may edit the song can have an item play any path.
#[test]
fn a_song_that_plays_a_file_from_elsewhere_gives_nobody_that_file() {
    let around = tempfile::tempdir().unwrap();
    let song = around.path().join("Song");
    fs::create_dir_all(song.join("Media/.kept")).unwrap();
    let outside = around.path().join("letter.txt");
    for file in [&outside, &song.join("Media/Take.wav"), &song.join("Media/.kept/key")] {
        fs::write(file, b"bytes").unwrap();
    }
    let absolute = outside.display().to_string();
    let plays = ["Media/Take.wav", "../letter.txt", absolute.as_str(), "Media/.kept/key", "Media", ""];
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, song.join("Media/Linked.wav")).unwrap();
    let open = Song {
        folder: song.clone(),
        plays: plays.into_iter().chain(["Media/Linked.wav"]).map(MediaId::from).collect(),
    };
    let given: Vec<&str> = open
        .plays
        .iter()
        .filter(|one| open.file(one, false).is_some())
        .map(|one| one.0.as_str())
        .collect();
    assert_eq!(given, ["Media/Take.wav"]);
    assert_eq!(open.file(&"Media/Other.wav".into(), false), None);
}

#[test]
fn a_recording_stays_in_the_songs_folder_wherever_home_has_it() {
    let folder = Path::new("/songs/Mine");
    let place = |media: &str, small| away::place_of(folder, &media.into(), small);
    let is = |path: &str| Some(PathBuf::from(path));
    assert_eq!(place("Media/Drums/Kick.wav", false), is("/songs/Mine/Media/Drums/Kick.wav"));
    assert_eq!(place("Media/Kick.wav", true), is("/songs/Mine/Media/Proxies/Kick.ogg"));
    assert_eq!(place("/home/someone/Kick.wav", false), is("/songs/Mine/Media/Kick.wav"));
    assert_eq!(place("../../.profile", false), is("/songs/Mine/Media/.profile"));
    assert_eq!((place("..", false), place("", false)), (None, None));
}

type Log = Arc<Mutex<Vec<Told>>>;

fn needed(name: &str, from: f64) -> Needed {
    Needed {
        media: name.into(),
        plays: vec![from..from + 10.0],
    }
}

fn wanted(names: &[(&str, f64)], playhead: f64, takes: Takes) -> Wanted {
    Wanted {
        needed: names.iter().map(|(name, from)| needed(name, *from)).collect(),
        place: Place { playhead, shown: 0.0..1.0 },
        takes,
    }
}

impl Rig {
    fn keeps(&self, wanted: Wanted, room: away::Room) -> (watch::Sender<Wanted>, Log, JoinHandle<()>) {
        let (says, hears) = watch::channel(wanted);
        let log = Log::default();
        let tell = {
            let log = Arc::clone(&log);
            move |told| log.lock().unwrap().push(told)
        };
        let keeping = away::keep(self.away.clone(), self.at.clone(), self.here(), hears, room, Arc::new(tell));
        (says, log, tokio::spawn(keeping))
    }
}

fn anything() -> away::Room {
    Arc::new(|_| Ok(()))
}

async fn until(log: &Log, enough: impl Fn(&[Told]) -> bool) -> Vec<Told> {
    for _ in 0..4_000 {
        let now = log.lock().unwrap().clone();
        if enough(&now) {
            return now;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("it never came: {:?}", log.lock().unwrap());
}

/// Those that are here, in the order they came.
fn came(told: &[Told]) -> Vec<&str> {
    let here = |told| match told {
        &Told::Here { ref media, .. } => Some(media.0.as_str()),
        _ => None,
    };
    told.iter().filter_map(here).collect()
}

/// A long recording is on its way as the playhead jumps to where another is
/// needed: that one is fetched at once, and the first gone on with.
#[tokio::test(flavor = "multi_thread")]
async fn the_playhead_jumps_and_what_it_needs_comes_first() {
    let files = [
        ("Media/Intro.wav", recording(1, 600_000)),
        ("Media/Outro.wav", recording(2, 100_000)),
        ("Media/Bridge.wav", recording(3, 50_000)),
    ];
    let rig = Rig::new(&files, true, Some(1_000_000)).await;
    let song = [("Media/Intro.wav", 0.0), ("Media/Bridge.wav", 200.0), ("Media/Outro.wav", 400.0)];
    let (says, log, keeping) = rig.keeps(wanted(&song, 0.0, Takes::Whole), anything());
    let has_begun = |told: &[Told]| told.iter().any(|told| matches!(told, Told::Fetching { have, .. } if *have > 0));
    let told = until(&log, has_begun).await;
    assert_eq!(came(&told), [""; 0]);
    says.send(wanted(&song, 395.0, Takes::Whole)).unwrap();
    let told = until(&log, |told| came(told).len() == 3).await;
    assert_eq!(came(&told), ["Media/Outro.wav", "Media/Intro.wav", "Media/Bridge.wav"]);
    let intro: Vec<u64> = told
        .iter()
        .filter_map(|told| match told {
            Told::Fetching { media, have, .. } if media.0 == "Media/Intro.wav" => Some(*have),
            _ => None,
        })
        .collect();
    assert!(intro.is_sorted(), "gone on with, not begun again: {intro:?}");
    let kept: BTreeMap<_, _> = files
        .iter()
        .map(|(name, _)| (*name, fs::read(rig.here().join(name)).unwrap()))
        .collect();
    assert_eq!(kept, files.into_iter().collect());
    drop(says);
    tokio::time::timeout(Duration::from_secs(5), keeping)
        .await
        .expect("nobody wants any more")
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_gets_small_copies_and_no_more_than_there_is_room_for() {
    let rig = Rig::new(
        &[
            ("Media/Kick.wav", recording(1, 200_000)),
            ("Media/Proxies/Kick.ogg", recording(2, 5_000)),
            ("Media/Snare.wav", recording(3, 200_000)),
            ("Media/Bass.wav", recording(4, 200_000)),
            ("Media/Proxies/Bass.ogg", recording(5, 9_000)),
        ],
        true,
        None,
    )
    .await;
    let song = [("Media/Kick.wav", 0.0), ("Media/Snare.wav", 1.0), ("Media/Bass.wav", 2.0)];
    let room = |bytes: u64| {
        if bytes > 6_000 {
            Err(TransferError::NoRoom { needs: 3_000 })
        } else {
            Ok(())
        }
    };
    let (says, log, _keeping) = rig.keeps(wanted(&song, 0.0, Takes::Small), Arc::new(room));
    let told = until(&log, |told| told.iter().any(|told| matches!(told, Told::Failed { .. }))).await;
    assert_eq!(came(&told), ["Media/Kick.wav"]);
    assert!(
        told.contains(&Told::NotThere {
            media: "Media/Snare.wav".into()
        }),
        "it has no small copy"
    );
    assert!(told.contains(&Told::Failed {
        media: "Media/Bass.wav".into(),
        why: TransferError::NoRoom { needs: 3_000 }.into(),
    }));
    assert_eq!(fs::metadata(rig.here().join("Media/Proxies/Kick.ogg")).unwrap().len(), 5_000);
    assert!(!rig.here().join("Media/Kick.wav").exists(), "never the whole one");
    drop(says);
}

/// This computer was turned off halfway: the next evening goes on from there.
#[tokio::test(flavor = "multi_thread")]
async fn what_an_earlier_evening_left_is_gone_on_with() {
    let take = recording(6, 500_000);
    let rig = Rig::new(&[("Media/Take.wav", take.clone())], true, Some(2_000_000)).await;
    let whole = Whole {
        hash: Hash::of(&take),
        size: take.len() as u64,
    };
    let part = part_of(whole, &rig.here().join("Media"));
    fs::create_dir_all(part.parent().unwrap()).unwrap();
    fs::write(&part, &take[..300_000]).unwrap();
    let (_says, log, _keeping) = rig.keeps(wanted(&[("Media/Take.wav", 0.0)], 0.0, Takes::Whole), anything());
    let told = until(&log, |told| came(told).len() == 1).await;
    assert_eq!(
        told[0],
        Told::Fetching {
            media: "Media/Take.wav".into(),
            have: 300_000,
            of: 500_000,
        }
    );
    assert_eq!(fs::read(rig.here().join("Media/Take.wav")).unwrap(), take);
}
