//! The made-up charts read, and each has a document that undoes.

use project::{HistoryAction, Project as _, ProjectAction};

#[test]
fn every_made_up_chart_reads_and_has_its_document() {
    let library = super::made_up();
    assert_eq!(library.len(), library_bundle::MADE_UP.len());
    for entry in &library {
        assert!(entry.opened().page().is_ok_and(|page| !page.sections.is_empty()), "{}", entry.title);
        let live = super::live::live(entry).expect("its document");
        let undone = live.project.execute(ProjectAction::History(HistoryAction::Undo));
        assert!(undone.is_err(), "{}: opening isn't a step to undo", entry.title);
    }
}
