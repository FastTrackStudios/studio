use super::*;

fn here(folder: &Path) -> Shares {
    Shares::reached(folder.into(), Reach::From("127.0.0.1:0".parse().unwrap()))
}

fn wanted() -> Wanted {
    Wanted {
        label: "For the singer".into(),
        ..Wanted::default()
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
    shares.offer(mix.clone(), 48_000);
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
    again.offer(mix.clone(), 48_000);
    assert_eq!(mix.readers(), 1, "it's answered again");
    again.end(all[0].number).unwrap();
    assert_eq!(again.all().0, []);
    assert_eq!(mix.readers(), 0);
    assert!(again.end(all[0].number).is_err(), "once");
    assert_eq!(here(folder.path()).all().0, [], "for good");
}

#[test]
fn links_that_cannot_be_read_let_nobody_in() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join(LINKS), "{").unwrap();
    let (all, problem) = here(folder.path()).all();
    assert_eq!(all, []);
    assert!(problem.is_some_and(|why| why.starts_with("the listen links can't be read")));
}
