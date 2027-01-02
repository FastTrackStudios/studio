//! What each setting does, in a line: [`parameters()`](crate::parameters)
//! carries it, so a face, an agent and the command line read the same words.

/// What setting `id` does; nothing for one not described, which a test refuses.
pub(crate) fn about(id: &str) -> &'static str {
    match id {
        "input_db" => "Level into the capture: more drives it harder.",
        "output_db" => "Level after it.",
        _ => "",
    }
}
