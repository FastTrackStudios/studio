//! What the set's songs are done with, one step after another, with no
//! engine: which is worked out, made ready and let go, and when.

use super::*;

/// Songs `/1`, `/2`…, the set on the first of them.
fn songs(count: usize, budget: u64) -> Songs {
    let folders: Vec<PathBuf> = (1..=count).map(|n| PathBuf::from(format!("/no such/{n}"))).collect();
    Songs {
        budget: Some(budget),
        songs: folders.iter().map(|folder| Kept::new(folder)).collect(),
        coming: folders,
        working: false,
    }
}

/// Every step taken until nothing's left, each song taking `bytes(n)`; the
/// most held at any moment, and what was done.
fn run(songs: &mut Songs, bytes: impl Fn(usize) -> u64) -> (u64, Vec<String>) {
    let (mut most, mut done) = (0, Vec::new());
    for _ in 0..100 {
        let step = songs.next();
        let named = |key: &Path| key.file_name().unwrap().to_string_lossy().into_owned();
        match step {
            Step::Size(key) => {
                let n = named(&key).parse().unwrap();
                songs.get(&key).unwrap().bytes = Some(bytes(n));
            }
            Step::Prepare(key) => {
                done.push(format!("+{}", named(&key)));
                songs.get(&key).unwrap().prepared = Prepared::Ready { missing: 0 };
            }
            Step::Release(key) => {
                done.push(format!("-{}", named(&key)));
                songs.get(&key).unwrap().prepared = Prepared::OverBudget;
            }
            Step::Hear(key) => songs.get(&key).unwrap().to_hear = false,
            Step::Done => return (most, done),
        }
        most = most.max(songs.used());
    }
    panic!("it never comes to an end: {done:?}");
}

/// The set goes on to its song `n`.
fn go_to(songs: &mut Songs, n: usize) {
    songs.coming = songs.songs[n - 1..].iter().map(|song| song.key.clone()).collect();
    if !songs.songs[n - 1].is_ready() {
        songs.songs[n - 1].prepared = Prepared::Loading;
    }
}

#[test]
fn a_set_that_fits_is_made_ready_whole_and_stays() {
    let mut set = songs(5, 100);
    assert_eq!(
        run(&mut set, |_| 20),
        (100, ["+1", "+2", "+3", "+4", "+5"].map(String::from).to_vec())
    );
    go_to(&mut set, 3);
    assert_eq!(run(&mut set, |_| 20).1, [""; 0], "nothing let go, nothing made ready");
}

#[test]
fn a_set_that_does_not_fit_keeps_current_and_next_two_and_lets_go_behind_first() {
    let mut set = songs(6, 100);
    assert_eq!(run(&mut set, |_| 30), (90, ["+1", "+2", "+3"].map(String::from).to_vec()));
    assert_eq!(set.songs[5].prepared, Prepared::OverBudget);
    go_to(&mut set, 2);
    assert_eq!(run(&mut set, |_| 30), (90, ["-1", "+4"].map(String::from).to_vec()));
    // Gone to one never made ready: it's in memory, so it counts.
    go_to(&mut set, 6);
    let (_, done) = run(&mut set, |_| 30);
    assert_eq!(done, ["-2", "-3", "-4", "+6"], "the last song has nothing after it");
}

#[test]
fn a_song_that_cannot_be_made_ready_takes_no_ones_place() {
    let mut set = songs(5, 100);
    set.songs[1].prepared = Prepared::Failed {
        why: "it doesn't read".into(),
    };
    assert_eq!(run(&mut set, |_| 30).1, ["+1", "+3", "+4"]);
    assert!(set.songs[1].is_failed(), "and still says why");
}

#[test]
fn a_smaller_budget_lets_songs_go_and_a_bigger_one_brings_them_back() {
    let mut set = songs(4, 100);
    run(&mut set, |_| 20);
    set.budget = Some(50);
    assert_eq!(run(&mut set, |_| 20).1, ["-3", "-4"]);
    assert_eq!(set.used(), 40);
    set.budget = Some(100);
    assert_eq!(run(&mut set, |_| 20).1, ["+3", "+4"]);
}

#[test]
fn a_song_asked_for_is_held_before_the_next_in_line() {
    let mut set = songs(6, 100);
    set.songs[5].bytes = Some(40);
    set.songs[5].asked = Some(true);
    assert_eq!(run(&mut set, |_| 40).1, ["+1", "+6"]);
    set.songs[5].asked = Some(false);
    assert_eq!(run(&mut set, |_| 40).1, ["-6", "+2"]);
}
