use super::*;

const NOW: u64 = 1_800_000_000;

fn fresh(n: u8) -> Fresh {
    Fresh {
        endpoint: [n; 32],
        home: [n + 100; 32],
        secret: [n + 50; 16],
    }
}

fn wanted(password: Option<&str>) -> Wanted {
    Wanted {
        label: "For the singer".into(),
        hears: Hears::Everything,
        password: password.map(str::to_owned),
        lasts: None,
    }
}

#[test]
fn a_link_is_read_as_it_was_written_and_only_whole() {
    let mut links = Links::default();
    for password in [None, Some("green tea")] {
        let given = links.give(&wanted(password), fresh(1), NOW).unwrap();
        let invitation = given.invitation();
        let address = invitation.address("https://example.org/listen");
        let (page, text) = address.split_once('#').unwrap();
        assert_eq!(page, "https://example.org/listen", "nothing of it is sent to a server");
        assert!(text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'), "{text}");
        assert_eq!(Invitation::read(text), Ok(invitation.clone()));
        assert_eq!(Invitation::read(&format!(" #{text}\n")), Ok(invitation));
        assert_eq!(Invitation::read(&text[..text.len() - 1]), Err(NotALink));
        assert_eq!(Invitation::read(&format!("{text}A")), Err(NotALink));
    }
    assert_eq!(Invitation::read(""), Err(NotALink));
    assert_eq!(
        Invitation::read(&BASE64_URL_SAFE_NO_PAD.encode([9; 49])),
        Err(NotALink),
        "a later version"
    );
}

#[test]
fn a_proof_is_good_for_one_caller_at_one_endpoint_with_the_password() {
    let mut links = Links::default();
    let given = links.give(&wanted(Some("green tea ")), fresh(1), NOW).unwrap().clone();
    let (me, other) = ([7; 32], [8; 32]);
    let proof = given.invitation().key("green tea").proof(&me, &given.home);
    assert!(given.key.is_proved_by(&proof, &me, &given.home));
    assert!(!given.key.is_proved_by(&proof, &other, &given.home), "overheard, it's no use");
    assert!(!given.key.is_proved_by(&proof, &me, &other), "nor at another");
    for wrong in ["", "Green tea", "coffee"] {
        let proof = given.invitation().key(wrong).proof(&me, &given.home);
        assert!(!given.key.is_proved_by(&proof, &me, &given.home), "{wrong:?}");
    }
    let next = links.give(&wanted(Some("green tea")), fresh(2), NOW).unwrap();
    assert!(!next.key.is_proved_by(&proof, &me, &given.home), "nor for another link");
}

#[test]
fn a_link_lasts_a_day_unless_chosen_and_ends_at_once_when_ended() {
    let mut links = Links::default();
    let day = links.give(&wanted(None), fresh(1), NOW).unwrap().number;
    let short = Wanted {
        lasts: Some(Duration::from_secs(3_600)),
        ..wanted(None)
    };
    let hour = links.give(&short, fresh(2), NOW).unwrap().number;
    assert_eq!(links.get(day).unwrap().lasts(NOW), LASTS);
    assert!(!links.tidy(NOW + 3_599));
    assert!(links.tidy(NOW + 3_600));
    assert!(links.get(hour).is_none() && links.get(day).is_some());
    assert_eq!(links.end(day), Ok(()));
    assert_eq!(links.end(day), Err(LinkRefused::Unknown));
    let again = links.give(&wanted(None), fresh(3), NOW).unwrap().number;
    assert!(again > hour, "a number is never another link's again");
    for lasts in [0, 59, LASTS_AT_MOST.as_secs() + 1] {
        let wanted = Wanted {
            lasts: Some(Duration::from_secs(lasts)),
            ..wanted(None)
        };
        assert_eq!(links.give(&wanted, fresh(4), NOW), Err(LinkRefused::Lasts), "{lasts}");
    }
}

#[test]
fn there_are_only_so_many() {
    let mut links = Links::default();
    for n in 0..MOST_LINKS {
        links.give(&wanted(None), fresh(n as u8), NOW).unwrap();
    }
    assert_eq!(links.give(&wanted(None), fresh(99), NOW), Err(LinkRefused::TooMany));
    assert!(
        links.give(&wanted(None), fresh(99), NOW + LASTS.as_secs()).is_ok(),
        "the old ones are over"
    );
}

#[test]
fn a_password_of_nothing_is_none() {
    let mut links = Links::default();
    for typed in ["", "  "] {
        assert!(!links.give(&wanted(Some(typed)), fresh(1), NOW).unwrap().asks_password);
    }
}

#[test]
fn a_password_found_by_trying_is_refused() {
    let mut links = Links::default();
    for typed in ["1234", " tea "] {
        assert_eq!(
            links.give(&wanted(Some(typed)), fresh(1), NOW),
            Err(LinkRefused::ShortPassword),
            "{typed}"
        );
    }
    assert_eq!(links.iter().count(), 0);
}

#[test]
fn what_is_printed_says_no_secret_and_what_is_kept_comes_back() {
    let mut links = Links::default();
    let given = links.give(&wanted(Some("green tea")), fresh(1), NOW).unwrap().clone();
    let printed = format!("{links:?} {given:?} {:?} {:?}", given.invitation(), given.key);
    assert!(
        !printed.contains("singer") && !printed.contains("51") && !printed.contains("[1,"),
        "{printed}"
    );
    let kept = serde_json::to_string(&links).unwrap();
    assert!(!kept.contains("green tea"), "the password itself isn't kept");
    assert_eq!(serde_json::from_str::<Links>(&kept).unwrap(), links);
}
