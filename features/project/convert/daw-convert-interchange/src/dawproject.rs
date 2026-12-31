/// The DAWproject at `path` as a REAPER project: opened as Studio opens it
/// (`dawproject-to-project`) and written as Studio exports a song
/// (`project-to-rpp`), so one converter reads the format and one writes the
/// other. Media in its archive keeps the path it has there; the caller puts
/// it beside the project.
pub fn dawproject_to_rpp(path: &str) -> Result<String, Box<dyn std::error::Error>> {
    let data = std::fs::read(path)?;
    let file = interchange::dawproject::parse_project_bytes(&data)?;
    let files = dawproject_to_project::Files {
        media: &|file| file.path.clone(),
        state: &|path| interchange::dawproject::embedded_file(&data, path),
    };
    let opened = dawproject_to_project::open(&file, files);
    for entry in &opened.not_carried {
        tracing::info!(%entry, "not carried from the DAWproject");
    }
    let written = project_to_rpp::write(&opened.project);
    for entry in &written.not_written {
        tracing::info!(%entry, "not written to the REAPER project");
    }
    Ok(written.text)
}
