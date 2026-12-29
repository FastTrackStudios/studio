use super::*;

/// Two programs on one computer, as the doorkeeper and a Session are.
fn two() -> (tempfile::TempDir, Remote, Remote) {
    let folder = tempfile::tempdir().unwrap();
    let one = Remote::new(folder.path().into(), "This one".into());
    let other = Remote::new(folder.path().into(), "This one".into());
    (folder, one, other)
}

fn lets_in(remote: &Remote, key: &str) -> bool {
    remote.now().machines.may(key).listen
}

#[test]
fn what_one_program_here_changes_the_other_goes_by_and_never_undoes() {
    let (folder, answers, window) = two();
    answers.change(|machines| machines.on = true).unwrap();
    answers
        .change(|machines| machines.let_in("phone", "The phone", Rights::OWN))
        .unwrap();
    assert!(!lets_in(&window, "phone"), "it hasn't looked yet");
    window.look_again_on_the_disk();
    assert!(lets_in(&window, "phone"));

    // Forgotten in the window: gone where it's answered at the next look,
    // and what is written there before that doesn't bring it back.
    window.forget("phone").unwrap();
    assert!(lets_in(&answers, "phone"));
    answers.keep_quiet_here(false).unwrap();
    assert!(!lets_in(&answers, "phone"));
    let kept = read(&folder.path().join(MACHINES)).unwrap();
    assert!(kept.known.is_empty() && !kept.quiet_here && kept.on);

    window.turn_on(false).unwrap();
    assert!(answers.status().on);
    answers.look_again_on_the_disk();
    assert!(!answers.status().on);
    // Its own words are no news to it.
    answers.read_anew(&mut answers.now());
    assert!(!answers.now().reconcile);
}

#[test]
fn a_list_that_cant_be_read_any_more_changes_nobody_and_is_said() {
    let (folder, answers, _) = two();
    answers
        .change(|machines| (machines.on, _) = (true, machines.let_in("phone", "The phone", Rights::OWN)))
        .unwrap();
    std::fs::write(folder.path().join(MACHINES), "{").unwrap();
    answers.look_again_on_the_disk();
    assert!(lets_in(&answers, "phone"));
    assert!(answers.status().problem.is_some());
    assert!(answers.keep_quiet_here(true).is_err());
    assert_eq!(std::fs::read(folder.path().join(MACHINES)).unwrap(), b"{");
}

#[test]
fn while_another_program_here_answers_no_line_is_opened_by_its_key() {
    let (folder, window, _) = two();
    window.waits(true);
    let typed = Code::from_random([7; 8]).to_string();
    assert_eq!(window.pair_with(&typed), Err(ANOTHER.into()));
    // It's turned on all the same: the one that answers reads it.
    window.turn_on(true).unwrap();
    assert!(read(&folder.path().join(MACHINES)).unwrap().on);
    let status = window.status();
    assert!(status.on && status.waits && !status.listening);
    assert!(window.now().endpoint.is_none());

    // Its turn, and still nothing to give.
    window.waits(false);
    assert_eq!(window.turn_on(true), Err(ANOTHER.into()));
    assert!(window.now().endpoint.is_none());
}
