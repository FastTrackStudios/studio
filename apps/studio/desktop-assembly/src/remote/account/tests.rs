use home_machine::machines::{Listed, Rights};

use super::*;

const ME: &str = "me";

fn devices(keys: &[&str]) -> Result<Devices, Refused> {
    let listed = keys.iter().map(|key| Listed {
        key: (*key).into(),
        name: format!("The {key}"),
        kind: "linux".into(),
        since: 1,
    });
    Ok(Devices {
        account: "ann".into(),
        listed: listed.collect(),
    })
}

/// One that can sign in, and others may come to, in a folder of its own. It
/// asks nobody.
fn remote() -> (tempfile::TempDir, Remote) {
    let folder = tempfile::tempdir().unwrap();
    let remote = Remote::new(folder.path().into(), "This one".into());
    let server = SignIn {
        issuer: "http://127.0.0.1:9".into(),
        client_id: "apps".into(),
    };
    remote.on_account(server).unwrap();
    remote.change(|machines| machines.on = true).unwrap();
    (folder, remote)
}

fn hears(remote: &Remote, answer: &Result<Devices, Refused>) {
    remote.hear(remote.account().unwrap(), ME, answer);
}

/// What the next start of the app would read.
fn kept(folder: &tempfile::TempDir) -> Machines {
    super::super::read(&folder.path().join(MACHINES)).unwrap()
}

#[test]
fn the_accounts_devices_are_let_in_and_one_taken_off_is_out_at_once_and_after_a_restart() {
    let (folder, remote) = remote();
    hears(&remote, &devices(&[ME, "laptop", "phone"]));
    assert_eq!(remote.now().machines.may("phone"), Rights::OWN);
    assert!(remote.status().account.unwrap().signed_in);
    assert_eq!(kept(&folder).may("phone"), Rights::OWN);

    hears(&remote, &devices(&[ME, "laptop"]));
    for machines in [remote.now().machines.clone(), kept(&folder)] {
        assert_eq!(machines.may("phone"), Rights::default());
        assert_eq!(machines.may("laptop"), Rights::OWN);
    }
}

#[test]
fn a_server_that_cant_be_reached_takes_nothing_away_and_says_why() {
    let (_folder, remote) = remote();
    hears(&remote, &devices(&[ME, "laptop"]));
    hears(&remote, &Err(Refused::Unreachable));
    assert_eq!(remote.now().machines.may("laptop"), Rights::OWN);
    assert!(remote.status().account.unwrap().problem.is_some());
    hears(&remote, &devices(&[ME, "laptop"]));
    assert_eq!(remote.status().account.unwrap().problem, None);
}

#[test]
fn a_device_taken_off_the_account_knows_none_of_its_others_and_says_so() {
    let gone = [Err(Refused::NotOnAccount), devices(&["laptop"])];
    for answer in gone {
        let (folder, remote) = remote();
        hears(&remote, &devices(&[ME, "laptop"]));
        hears(&remote, &answer);
        let account = remote.status().account.unwrap();
        assert!(!account.signed_in);
        assert_eq!(account.problem, Some(Refused::NotOnAccount.to_string()));
        assert!(kept(&folder).known.is_empty());
    }
}

#[test]
fn an_answer_from_before_the_person_signed_out_doesnt_sign_them_in_again() {
    let (folder, remote) = remote();
    hears(&remote, &devices(&[ME, "laptop"]));
    remote.apply(|machines| {
        machines.leave_account();
        machines.leaving = true;
    });
    hears(&remote, &devices(&[ME, "laptop"]));
    assert!(!remote.status().account.unwrap().signed_in);
    assert!(kept(&folder).leaving, "the server is still to be told, after a restart too");
    // It has been.
    hears(&remote, &devices(&["laptop"]));
    assert_eq!(kept(&folder), Machines::default(), "nobody is left to be let in");
    assert_eq!(
        remote.status().account.unwrap().problem,
        None,
        "nobody is told what they did themselves"
    );
}

#[test]
fn a_sign_in_is_sent_only_where_nobody_else_can_read_it() {
    for server in ["https://auth.example.test", "http://127.0.0.1:8080", "http://localhost"] {
        assert!(is_safe(server), "{server}");
    }
    for server in [
        "http://auth.example.test",
        "http://127.0.0.1.example.test",
        "http://localhost.example.test:80",
        "",
    ] {
        assert!(!is_safe(server), "{server}");
    }
}

#[test]
fn an_account_with_an_unconfirmed_address_says_where_to_confirm_it_until_the_person_gives_up() {
    let (_folder, remote) = remote();
    assert_eq!(remote.status().account.unwrap().confirm_at, None);
    remote.hold_login(remote.account().unwrap(), &remote.runtime().unwrap());
    let account = remote.status().account.unwrap();
    assert_eq!(account.confirm_at.as_deref(), Some("http://127.0.0.1:9/account/profile"));
    assert!(!account.signed_in);

    remote.sign_out().unwrap();
    assert_eq!(remote.status().account, Some(Signed::default()));
}

#[test]
fn a_device_of_the_account_is_forgotten_only_once_the_server_has_taken_it_off() {
    let (folder, remote) = remote();
    hears(&remote, &devices(&[ME, "laptop"]));
    remote.change(|machines| machines.let_in("desk", "The desk", Rights::OWN)).unwrap();

    let why = remote.forget("laptop").unwrap_err();
    assert!(why.starts_with("it's still on your account"), "{why}");
    assert_eq!(kept(&folder).may("laptop"), Rights::OWN);
    // One paired with a code is nobody else's business.
    remote.forget("desk").unwrap();
    assert_eq!(kept(&folder).may("desk"), Rights::default());
}

#[test]
fn signed_in_or_out_in_one_program_here_is_so_in_the_other() {
    let (folder, window) = remote();
    let answers = Remote::new(folder.path().into(), "This one".into());
    let server = SignIn {
        issuer: "http://127.0.0.1:9".into(),
        client_id: "apps".into(),
    };
    answers.on_account(server).unwrap();
    assert!(answers.account().unwrap().talk().every_minute.is_none(), "nothing is asked before");
    hears(&window, &devices(&[ME, "phone"]));
    // A local write sees the sign-in before the poll. It must still start the account refresh.
    answers.keep_quiet_here(true).unwrap();
    answers.look_again_on_the_disk();
    assert_eq!(answers.now().machines.may("phone"), Rights::OWN);
    assert!(answers.account().unwrap().talk().every_minute.is_some(), "it asks from now on");

    window.apply(Machines::leave_account);
    // The other writes down that it heard from the server: nobody comes back.
    answers.apply(|machines| _ = machines.keep_time(now_ms().unsigned_abs()));
    for machines in [answers.now().machines.clone(), kept(&folder)] {
        assert_eq!(machines.may("phone"), Rights::default());
        assert!(machines.account.is_none());
    }
}

#[test]
fn a_phone_kept_by_a_wrong_name_is_put_right_when_it_calls_and_stays_so() {
    let (folder, remote) = remote();
    remote
        .change(|machines| machines.let_in("phone", "localhost", Rights::OWN))
        .unwrap();
    remote.called("phone", "iPhone 16 Pro");
    remote.called("stranger", "Somebody");
    hears(&remote, &devices(&[ME, "phone"]));
    for machines in [remote.now().machines.clone(), kept(&folder)] {
        let names: Vec<_> = machines.known.iter().map(|machine| machine.name.as_str()).collect();
        assert_eq!(names, ["iPhone 16 Pro"]);
    }
}
