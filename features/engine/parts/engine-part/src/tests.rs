use super::*;

#[test]
fn an_action_of_a_part_this_app_lacks_is_refused_by_both_names() {
    let action = Action::Read(actions::read::ReadAction::GetChart);
    let why = not_in_this_app(&action, CHART).to_string();
    assert!(why.contains("chart") && why.contains(&action.name().to_string()), "{why}");
}
