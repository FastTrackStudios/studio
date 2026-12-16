//! The project's and the tracks' promises, kept by the shared document.

mod project_promises {
    project_conformance::suite!(|| crate::ProjectDocument::new(1));
}

mod automation_promises {
    automation_conformance::suite!(|| crate::ProjectDocument::new(1));
}

mod track_promises {
    track_conformance::suite!(|| crate::ProjectDocument::new(1));
}
