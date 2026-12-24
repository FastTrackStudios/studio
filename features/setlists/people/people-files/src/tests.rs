//! The files keep the store's promises, each test in a fresh folder, and
//! are files a person would find.

use std::fs;

use people::Access;

use super::*;

/// A store in a folder of its own, removed with it.
struct InTemp {
    folder: tempfile::TempDir,
    store: FolderPeople,
}

fn new(elsewhere: Elsewhere) -> InTemp {
    let folder = tempfile::tempdir().expect("a temporary folder");
    // A folder not made yet, as on a first run.
    let store = FolderPeople::new(folder.path().join("Setlists"), elsewhere);
    InTemp { folder, store }
}

fn fresh() -> InTemp {
    new(Box::new(|_: &PersonKey| None))
}

impl InTemp {
    fn path(&self, file: &str) -> PathBuf {
        self.folder.path().join("Setlists").join(file)
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.path(file);
        fs::create_dir_all(path.parent().expect("a folder")).expect("it's made");
        fs::write(path, text).expect("it's written");
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.path(file)).unwrap_or_else(|why| panic!("{file}: {why}"))
    }
}

impl PeopleStore for InTemp {
    fn execute(&self, action: PeopleAction) -> Result<(), PeopleError> {
        self.store.execute(action)
    }
    fn people(&self) -> People {
        self.store.people()
    }
    fn problems(&self) -> Vec<PeopleProblem> {
        self.store.problems()
    }
}

people_conformance::suite!(new);

fn add(key: &str, name: &str) -> PeopleAction {
    PeopleAction::AddPerson {
        person: Person::named(key, name),
    }
}

#[test]
fn people_and_teams_are_files_a_person_would_find() {
    let store = fresh();
    store.execute(add("amy-north", "Amy North")).unwrap();
    store
        .execute(PeopleAction::CreateTeam {
            team: TeamId::new("tech"),
            name: "Tech".into(),
            owner: PersonKey::new("amy-north"),
        })
        .unwrap();
    assert_eq!(
        store.read("People/amy-north.person"),
        "// A person: Studio reads and writes it.\nversion 2\nkey amy-north\nname \"Amy North\"\n"
    );
    assert!(
        store
            .read("Teams/tech.team")
            .contains("people ({person amy-north, access owner})\n")
    );
    store.execute(PeopleAction::RemoveTeam { team: TeamId::new("tech") }).unwrap();
    assert!(!store.path("Teams/tech.team").exists());
}

/// What a person wrote or moved by hand is what's answered, and is written
/// back where it is.
#[test]
fn a_file_moved_by_hand_stays_where_it_was_put() {
    let store = fresh();
    store.write("Students/Lee.person", "version 1\nkey lee-cho\nname \"Lee Cho\"\n");
    store.write("Rosters/All.team", "version 2\nid all\nname All\npeople (lee-cho not-synced-yet)\n");
    let people = store.people();
    let team = people.team(&TeamId::new("all")).expect("the roster");
    assert_eq!(team.people.len(), 2, "someone whose file isn't here yet doesn't stop the team");
    assert!(team.people.iter().all(|member| member.access == Access::Member));
    store
        .execute(PeopleAction::RenamePerson {
            person: PersonKey::new("lee-cho"),
            name: "Lee Park".into(),
        })
        .unwrap();
    assert!(store.read("Students/Lee.person").contains("name \"Lee Park\"\n"));
    assert!(!store.path("People").exists());
    assert_eq!(store.problems(), []);
}

#[test]
fn a_file_that_doesnt_read_is_a_problem_and_is_never_written_over() {
    let store = fresh();
    let broken = "version 2\nkey amy-north\nname \"Amy North\"\nphone 5\n";
    store.write("People/amy-north.person", broken);
    store.write("People/sam.person", "version 2\nkey sam\nname Sam\n");
    store.write("People/zz.person", "version 2\nkey sam\nname Other\n");
    let people = store.people();
    assert_eq!(people.people().map(|person| person.name.as_str()).collect::<Vec<_>>(), ["Sam"]);
    let problems = store.problems();
    assert_eq!((problems[0].line, problems[0].column), (4, 1));
    assert!(
        problems[1].path.ends_with("zz.person") && problems[1].why.contains("already"),
        "{problems:?}"
    );
    store.execute(add("amy-north", "Amy North")).unwrap();
    assert_eq!(store.read("People/amy-north.person"), broken);
    assert!(store.read("People/amy-north (2).person").contains("key amy-north\n"));
}

#[test]
fn two_people_with_one_account_is_a_problem() {
    let store = fresh();
    for (key, name) in [("amy", "Amy"), ("amy-north", "Amy North"), ("lee", "Lee")] {
        let account = if key == "lee" { "u-lee" } else { "u-amy" };
        store.write(
            &format!("People/{key}.person"),
            &format!("version 2\nkey {key}\nname \"{name}\"\naccount {account}\n"),
        );
    }
    assert_eq!(store.people().people().count(), 3, "both load: a lineup may name either");
    let problems = store.problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].path.ends_with("amy-north.person") && problems[0].why.contains("`amy` has the same account"));
    // Taking it off one of them settles it.
    store
        .execute(PeopleAction::LinkAccount {
            person: PersonKey::new("amy-north"),
            account: None,
        })
        .unwrap();
    assert_eq!(store.problems(), []);
}

/// What was sent with a published setlist isn't who's on the team now.
#[test]
fn whats_published_is_never_read_or_written() {
    let store = fresh();
    let sent = "version 2\nid tech\nname \"As sent\"\n";
    store.write("Published/sunday/tech.team", sent);
    store.write("Teams/tech.team", "version 2\nid tech\nname Tech\n");
    assert_eq!(
        store.people().team(&TeamId::new("tech")).map(|team| team.name.clone()),
        Some("Tech".into())
    );
    assert_eq!(store.problems(), []);
    store.execute(PeopleAction::RemoveTeam { team: TeamId::new("tech") }).unwrap();
    assert_eq!(store.read("Published/sunday/tech.team"), sent);
    assert_eq!(store.people().teams().count(), 0);
}

/// The setlists' store writes in this folder too: a file it's halfway
/// through is its own.
#[test]
fn a_file_another_store_is_writing_is_never_written_over() {
    let store = fresh();
    store.write("People/amy.person.writing", "half of ano");
    store.write("People/amy.person.2.writing", "and another");
    store.execute(add("amy", "Amy")).unwrap();
    assert!(store.read("People/amy.person").contains("name \"Amy\"\n"));
    assert_eq!(store.read("People/amy.person.writing"), "half of ano");
    assert_eq!(store.read("People/amy.person.2.writing"), "and another");
    assert_eq!(
        fs::read_dir(store.path("People")).unwrap().count(),
        3,
        "nothing of ours is left beside it"
    );
}
