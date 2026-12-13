use rpp::{RNodeTree, create_rchunk, read_rpp_chunk, stringify_rpp_node};

/// `.rpp` text with track notes added: `notes[i]` becomes the `<NOTES>` of the
/// project's `i`th track (`None` leaves a track without notes).
///
/// The builder has no notes field, so the notes go in through `rpp`'s chunk
/// tree, which writes back what it read; nothing else in the text changes.
///
/// # Errors
///
/// The text is not a REAPER project.
pub fn with_track_notes(rpp_text: &str, notes: &[Option<String>]) -> Result<String, String> {
    let mut root = read_rpp_chunk(rpp_text).map_err(|e| e.to_string())?;
    let mut track = 0;
    for child in &mut root.children {
        let RNodeTree::Chunk(chunk) = child else { continue };
        if chunk.name().as_deref() != Some("TRACK") {
            continue;
        }
        if let Some(Some(text)) = notes.get(track) {
            let mut block = create_rchunk(vec!["NOTES".to_owned(), "0".to_owned(), "2".to_owned()]);
            block.set_text_notes(text);
            chunk.add_node(RNodeTree::Chunk(block));
        }
        track += 1;
    }
    Ok(stringify_rpp_node(&RNodeTree::Chunk(root)))
}

#[cfg(test)]
mod tests {
    use rpp::builder::ReaperProjectBuilder;
    use rpp::{RppSerialize, parse_rpp_file};

    use super::*;

    fn two_tracks() -> String {
        ReaperProjectBuilder::new()
            .track("Kick", |t| t)
            .track("Snare", |t| t)
            .build()
            .to_rpp_string()
    }

    #[test]
    fn a_track_gets_its_notes_and_the_others_are_left_alone() {
        let text = with_track_notes(&two_tracks(), &[None, Some("EQ\nComp".to_owned())]).expect("notes added");
        let tree = read_rpp_chunk(&text).expect("still a project");
        let tracks = tree.find_all_chunks_by_name("TRACK");
        assert_eq!(tracks.len(), 2);
        assert!(tracks[0].find_first_chunk_by_name("NOTES").is_none());
        assert_eq!(
            tracks[1].find_first_chunk_by_name("NOTES").map(|n| n.get_text_notes()),
            Some("EQ\nComp".to_owned())
        );
    }

    #[test]
    fn the_typed_parser_still_reads_a_project_with_notes() {
        let text = with_track_notes(&two_tracks(), &[Some("Channel EQ".to_owned()), None]).expect("notes added");
        let parsed = parse_rpp_file(&text).expect("parses");
        let project = rpp::ReaperProject::from_rpp_project(&parsed).expect("decodes");
        let names: Vec<_> = project.tracks.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["Kick", "Snare"]);
    }

    #[test]
    fn text_that_is_not_a_project_is_an_error() {
        assert!(with_track_notes("NAME \"x\"", &[]).is_err());
    }
}
