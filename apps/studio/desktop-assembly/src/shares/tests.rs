use std::sync::atomic::{AtomicU64, Ordering};

use audio::AudioBuffer;
use time::{Block, SampleRate};

use super::*;

/// A computer whose song is changed by hand, with one more way to be wrong:
/// it may not say which song that is.
#[derive(Default)]
struct Desk {
    turn: AtomicU64,
    is_away: std::sync::atomic::AtomicBool,
    heard: Mutex<Option<SongHeard>>,
}

impl Stage for Desk {
    fn turn(&self) -> Option<u64> {
        (!self.is_away.load(Ordering::Acquire)).then(|| self.turn.load(Ordering::Acquire))
    }

    fn heard(&self) -> Option<SongHeard> {
        self.heard.lock().unwrap().clone()
    }
}

impl Desk {
    /// Another song's turn: from here on it may be heard.
    fn changes(&self) {
        self.turn.fetch_add(1, Ordering::AcqRel);
        *self.heard.lock().unwrap() = None;
    }

    /// It's in, from the frame `from` on.
    fn is_in(&self, folder: &Path, from: u64) {
        let turn = self.turn.load(Ordering::Acquire);
        let folder = folder.to_path_buf();
        *self.heard.lock().unwrap() = Some(SongHeard { turn, folder, from });
    }
}

fn offer(mix: &live_tap::Outgoing, rate: u32) -> Offer {
    Offer {
        everything: mix.clone(),
        song: live_tap::outgoing(1).1,
        rate,
        stage: Arc::new(Desk::default()),
    }
}

fn here(folder: &Path) -> Shares {
    Shares::reached(folder.into(), Reach::From("127.0.0.1:0".parse().unwrap()))
}

fn wanted() -> Wanted {
    Wanted {
        label: "For the singer".into(),
        hears: Hears::Everything,
        password: None,
        lasts: None,
    }
}

#[test]
fn a_link_is_kept_until_it_is_ended_and_nobody_else_reads_it() {
    let folder = tempfile::tempdir().unwrap();
    let shares = here(folder.path());
    assert!(shares.give(&wanted()).is_err(), "there's nothing to hear yet");
    assert_eq!(shares.all(), (vec![], None));
    assert!(!shares.now().links.iter().any(|_| true), "one nobody answers isn't kept");

    let (_tap, mix) = live_tap::outgoing(4_800);
    shares.offer(offer(&mix, 48_000));
    assert_eq!(mix.readers(), 0, "no link: nothing reads the mix");
    let address = shares.give(&wanted()).unwrap();
    assert!(address.starts_with(&format!("{PAGE}#")));
    assert!(!address.contains("singer"));
    let (all, problem) = shares.all();
    assert_eq!((all.len(), &all[0].address, all[0].listening, problem), (1, &address, 0, None));
    assert_eq!(mix.readers(), 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let kept = std::fs::metadata(folder.path().join(LINKS)).unwrap();
        assert_eq!(kept.permissions().mode() & 0o777, 0o600);
    }

    // Session is started again.
    let again = here(folder.path());
    assert_eq!(again.all().0[0].address, address);
    let (_tap, mix) = live_tap::outgoing(4_800);
    again.offer(offer(&mix, 48_000));
    assert_eq!(mix.readers(), 1, "it's answered again");
    again.end(all[0].number).unwrap();
    assert_eq!(again.all().0, []);
    assert_eq!(mix.readers(), 0);
    assert!(again.end(all[0].number).is_err(), "once");
    assert_eq!(here(folder.path()).all().0, [], "for good");
}

/// Whoever calls a link isn't told where this machine is, before they've
/// shown anything too.
#[test]
fn a_link_is_reached_through_the_relay_alone() {
    let folder = tempfile::tempdir().unwrap();
    let relays = vec![OUR_RELAY.into()];
    assert_eq!(Shares::new(folder.path().into()).0.reach, Reach::Relayed { relays });
}

/// The device goes on at another rate: the link stays, and is answered with
/// the new sound. An agent that looks at the settings isn't given it.
#[test]
fn a_link_goes_on_with_another_mix() {
    let folder = tempfile::tempdir().unwrap();
    let shares = here(folder.path());
    let (_tap, first) = live_tap::outgoing(4_800);
    shares.offer(offer(&first, 48_000));
    let address = shares.give(&wanted()).unwrap();
    let (_tap, next) = live_tap::outgoing(4_410);
    shares.offer(offer(&next, 44_100));
    assert_eq!((first.readers(), next.readers()), (0, 1));
    let (all, problem) = shares.all();
    assert_eq!((all[0].address.as_str(), problem), (address.as_str(), None));
    let told = serde_json::to_string(&all).unwrap();
    let (_, secret) = address.split_once('#').unwrap();
    assert!(told.contains("For the singer") && !told.contains(secret), "{told}");
}

#[test]
fn links_that_cannot_be_read_let_nobody_in() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join(LINKS), "{").unwrap();
    let (all, problem) = here(folder.path()).all();
    assert_eq!(all, []);
    assert!(problem.is_some_and(|why| why.starts_with("the listen links can't be read")));
}

const RATE: u32 = 1_000;

/// `mix` as a link for `folder` has it, `front` asked as it is there.
fn takes(mix: &mut live_tap::OutgoingReader, front: &Front, folder: &Path) -> Vec<f32> {
    std::iter::from_fn(|| mix.take(10))
        .flat_map(|taken| match front.is_in(folder, taken.clock) {
            true => taken.samples,
            false => vec![0.; taken.samples.len()],
        })
        .collect()
}

/// Song A is shared. Song B, played in its place, isn't heard: not its first
/// sample, nor what rings as A comes back; nor is what's read late.
#[test]
fn a_link_for_one_song_is_silent_while_another_is_played() {
    let (disk, desk) = (tempfile::tempdir().unwrap(), Arc::new(Desk::default()));
    let disk_path = front::whole(disk.path());
    let (a, b) = (disk_path.join("a"), disk_path.join("b"));
    for song in [&a, &b] {
        std::fs::create_dir(song).unwrap();
    }
    let (mut tap, mix) = live_tap::outgoing(20 * RATE as usize);
    let front = Front::new(desk.clone(), mix.clone(), RATE);
    let mut reader = mix.read();
    let mut at = 0;
    let mut plays = |level: f32, seconds: u32| {
        for _ in 0..seconds * RATE / 10 {
            let mut out = AudioBuffer::new(2, 10);
            (0..2).for_each(|channel| out.channel_mut(channel).fill(level));
            let block = Block {
                start: at,
                frames: 10,
                rate: SampleRate::constant(RATE),
            };
            tap.push(&block, &out, [], 0);
            at += 10;
        }
        at
    };
    let of = |samples: &[f32], level: f32| samples.iter().filter(|sample| **sample == level).count() / 2;
    let theirs = |samples: &[f32]| (of(samples, 0.), of(samples, 0.5), samples.len() / 2);

    plays(0.5, 1);
    assert_eq!(
        theirs(&takes(&mut reader, &front, &a)),
        (1_000, 0, 1_000),
        "nobody has said what it is"
    );
    desk.is_in(&a, 0);
    front.look();
    plays(0.5, 3);
    assert_eq!(
        theirs(&takes(&mut reader, &front, &a)),
        (1_000, 2_000, 3_000),
        "a second, and it's heard"
    );
    // An edit of A: just then it isn't known.
    *desk.heard.lock().unwrap() = None;
    front.look();
    plays(0.5, 1);
    assert_eq!(theirs(&takes(&mut reader, &front, &a)), (0, 1_000, 1_000));

    // What A still plays isn't read before B's turn: it's let go with it.
    plays(0.5, 1);
    desk.changes();
    plays(0.25, 2);
    assert_eq!(
        theirs(&takes(&mut reader, &front, &a)),
        (3_000, 0, 3_000),
        "B, before anyone has looked"
    );
    let lands = plays(0.25, 0) + 2_000;
    desk.is_in(&b, lands);
    front.look();
    plays(0.25, 4);
    let mut other = mix.read_from(4_000, 0);
    assert_eq!(theirs(&takes(&mut reader, &front, &a)), (4_000, 0, 4_000), "B");
    assert_eq!(
        of(&takes(&mut other, &front, &b), 0.25),
        1_000,
        "a link for B: from a second after it lands"
    );

    // Back to A, and what was read late is B's all the same.
    plays(0.25, 1);
    desk.changes();
    desk.is_in(&a, 0);
    front.look();
    plays(0.5, 2);
    assert_eq!(theirs(&takes(&mut reader, &front, &a)), (2_000, 1_000, 3_000));

    // Away at another computer, or a reference is heard: no song of this one.
    desk.is_away.store(true, Ordering::Release);
    plays(0.75, 1);
    assert_eq!(theirs(&takes(&mut reader, &front, &a)), (1_000, 0, 1_000));
    front.look();
    desk.is_away.store(false, Ordering::Release);
    front.look();
    plays(0.5, 2);
    assert_eq!(theirs(&takes(&mut reader, &front, &a)), (1_000, 1_000, 2_000));
}

/// The song's link reads the song's own sound, and is kept for that song.
#[test]
fn a_songs_link_hears_the_song_alone_and_says_which_to_its_owner() {
    let folder = tempfile::tempdir().unwrap();
    let (_tap, everything) = live_tap::outgoing(4_800);
    let (_song_tap, song) = live_tap::outgoing(4_800);
    let to_hear = || Offer {
        everything: everything.clone(),
        song: song.clone(),
        rate: 48_000,
        stage: Arc::new(Desk::default()),
    };
    let shares = here(folder.path());
    shares.offer(to_hear());
    let hears = only(folder.path(), "A song".into());
    let address = shares.give(&Wanted { hears, ..wanted() }).unwrap();
    assert_eq!((everything.readers(), song.readers()), (0, 1));
    assert_eq!(shares.all().0[0].song.as_deref(), Some("A song"));
    assert!(!address.contains("song"), "not told to who has it");
    // Session is started again, and it's still for that song alone.
    drop(shares);
    let again = here(folder.path());
    again.offer(to_hear());
    assert_eq!(everything.readers(), 0);
    assert_eq!(again.all().0[0].song.as_deref(), Some("A song"));
}
