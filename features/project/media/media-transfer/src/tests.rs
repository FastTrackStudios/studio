use super::*;

fn needed(name: &str, plays: &[Range<f64>]) -> Needed {
    Needed {
        media: MediaId(name.into()),
        plays: plays.to_vec(),
    }
}

/// All of `needed`, in the order they'd come.
fn order(mut needed: Vec<Needed>, place: &Place) -> Vec<String> {
    let mut order = Vec::new();
    while let Some(first) = next(&needed, place).map(|first| first.media.clone()) {
        needed.retain(|one| one.media != first);
        order.push(first.0);
    }
    order
}

#[test]
fn a_hash_is_what_the_packs_write_and_nothing_else() {
    let hash = Hash::of(b"abc");
    let text = "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    assert_eq!((hash.to_string(), text.parse()), (text.to_owned(), Ok(hash)));
    let mut pieces = Hashing::default();
    [b"a".as_slice(), b"", b"bc"].iter().for_each(|piece| pieces.take(piece));
    assert_eq!(pieces.done(), hash);
    for not in [
        "",
        "sha256:",
        "sha256:ba",
        &text[7..],
        &text.replace('b', "g"),
        &text.replace("ad", "é"),
    ] {
        assert_eq!(not.parse::<Hash>(), Err(NotAHash), "{not}");
    }
}

#[test]
fn what_the_playhead_reaches_soonest_comes_first_then_the_screen_then_the_song() {
    let song = || {
        vec![
            needed("intro", &[0.0..20.0]),
            needed("outro", &[400.0..420.0]),
            needed("bridge", &[200.0..220.0]),
            needed("chorus", &[90.0..100.0, 150.0..160.0]),
            needed("under the playhead", &[60.0..95.0]),
            needed("nowhere", &[]),
        ]
    };
    let at = |playhead: f64, shown: Range<f64>| Place { playhead, shown };
    assert_eq!(
        order(song(), &at(80.0, 195.0..300.0)),
        ["under the playhead", "chorus", "bridge", "intro", "outro", "nowhere"]
    );
    // It jumped: what's next is another one at once, with nothing to undo.
    assert_eq!(order(song(), &at(399.0, 0.0..30.0))[..2], ["outro", "intro"]);
    assert_eq!(order(song(), &at(105.0, 0.0..1.0))[0], "chorus", "it comes again");
    assert_eq!(next(&[], &at(0.0, 0.0..1.0)), None);
}

fn whole(name: &[u8], size: u64) -> Whole {
    Whole {
        hash: Hash::of(name),
        size,
    }
}

#[test]
fn a_device_takes_what_its_for_and_never_more() {
    let both = Offered {
        media: "Media/Kick.wav".into(),
        whole: Some(whole(b"kick", 9_000)),
        small: Some(whole(b"small kick", 100)),
    };
    let no_small = Offered {
        small: None,
        ..both.clone()
    };
    assert_eq!(Takes::Whole.of(&both), both.whole);
    assert_eq!(Takes::Small.of(&both), both.small);
    assert_eq!(Takes::Small.of(&no_small), None, "not the whole one unasked");
    assert_eq!(Takes::Nothing.of(&both), None);
    assert_eq!((may_export(0), may_export(2)), (Ok(()), Err(TransferError::SmallOnly(2))));
}

#[test]
fn room_is_made_of_small_copies_of_other_songs_oldest_first_and_of_nothing_else() {
    let kept = |name: &[u8], size: u64, small: bool, open: bool, played_ms: u64| Kept {
        file: whole(name, size),
        small,
        open,
        played_ms,
    };
    let here = [
        kept(b"a take", 500, false, false, 0),
        kept(b"last week", 100, true, false, 10),
        kept(b"yesterday", 100, true, false, 20),
        kept(b"in both", 100, true, false, 1),
        kept(b"in both", 100, true, true, 1),
        kept(b"open", 100, true, true, 5),
    ];
    let goes = |more: u64, budget: Option<u64>| make_room(&here, more, budget);
    assert_eq!(goes(100, Some(1_000)), Ok(vec![]), "it fits: 900 are held");
    assert_eq!(goes(101, Some(1_000)), Ok(vec![whole(b"last week", 100)]));
    assert_eq!(goes(300, Some(1_000)), Ok(vec![whole(b"last week", 100), whole(b"yesterday", 100)]));
    assert_eq!(
        goes(301, Some(1_000)),
        Err(TransferError::NoRoom { needs: 1 }),
        "never the take, nor what's open"
    );
    assert_eq!(goes(u64::MAX, None), Ok(vec![]), "no budget");
}
