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
    shares.offer(first.clone(), 48_000);
    let address = shares.give(&wanted()).unwrap();
    let (_tap, next) = live_tap::outgoing(4_410);
    shares.offer(next.clone(), 44_100);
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
