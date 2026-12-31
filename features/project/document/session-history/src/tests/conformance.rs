//! The project's and the tracks' promises, kept by the session: in memory,
//! and kept in a folder's history as it goes.

use crate::SessionHistory;
use project::{Project, ProjectAction, ProjectError, ProjectState};
use track::{TrackAction, TrackError, TrackList, Tracks};

/// A session in a folder of its own, removed when it's dropped.
struct InAFolder {
    session: SessionHistory,
    _folder: tempfile::TempDir,
}

fn in_a_folder() -> InAFolder {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let session = SessionHistory::new(1);
    session.create(&folder.path().join("Song")).expect("a new session");
    InAFolder { session, _folder: folder }
}

impl Project for InAFolder {
    fn execute(&self, action: ProjectAction) -> Result<(), ProjectError> {
        Project::execute(&self.session, action)
    }

    fn execute_all(&self, actions: Vec<ProjectAction>) -> Result<(), ProjectError> {
        Project::execute_all(&self.session, actions)
    }

    fn state(&self) -> ProjectState {
        self.session.state()
    }

    fn prepare_batch(&self, _actions: Vec<ProjectAction>) -> Option<project::ProjectState> {
        None
    }

    fn remember_as(&self, owner: u64) {
        self.session.remember_as(owner);
    }

    fn steps(&self, offset: usize, limit: usize) -> project::SharedSteps {
        self.session.steps(offset, limit)
    }

    fn skipped(&self) -> Option<project::Skipped> {
        self.session.skipped()
    }

    fn take_replaced(&self) -> Vec<project::Replaced> {
        self.session.take_replaced()
    }

    fn step_view(&self) -> Option<project::StepView> {
        None
    }

    fn latest(&self) -> project::Latest {
        project::Latest::now(self.state())
    }

    fn begin_named_group(&self, name: &str) {
        self.session.begin_named_group(name);
    }

    fn begin_group(&self) {
        Project::begin_group(&self.session);
    }

    fn end_group(&self) {
        Project::end_group(&self.session);
    }
}

impl TrackList for InAFolder {
    fn execute(&self, action: TrackAction) -> Result<(), TrackError> {
        TrackList::execute(&self.session, action)
    }

    fn tracks(&self) -> Tracks {
        self.session.tracks()
    }
}

mod in_memory {
    mod project_promises {
        project_conformance::suite!(|| crate::SessionHistory::new(1));
    }

    mod automation_promises {
        automation_conformance::suite!(|| crate::SessionHistory::new(1));
    }

    mod track_promises {
        track_conformance::suite!(|| crate::SessionHistory::new(1));
    }
}

mod in_a_folder {
    mod project_promises {
        project_conformance::suite!(crate::tests::conformance::in_a_folder);
    }

    mod automation_promises {
        automation_conformance::suite!(crate::tests::conformance::in_a_folder);
    }

    mod track_promises {
        track_conformance::suite!(crate::tests::conformance::in_a_folder);
    }
}
