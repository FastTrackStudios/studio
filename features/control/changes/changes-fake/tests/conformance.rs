use changes_fake::LogChanges;
use session::Author;

struct Rig {
    changes: LogChanges,
    steps: u32,
}

impl changes_conformance::Rig for Rig {
    type Changes = LogChanges;

    fn changes(&self) -> &LogChanges {
        &self.changes
    }

    fn step(&mut self, by: Author) -> Vec<String> {
        self.steps += 1;
        let names = vec![format!("track.add_track_{}", self.steps), "mixer.set_volume".to_string()];
        self.changes.record(by, names.clone(), None);
        names
    }
}

fn new() -> Rig {
    Rig {
        changes: LogChanges::default(),
        steps: 0,
    }
}

changes_conformance::suite!(new);
