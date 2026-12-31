//! `daw-convert convert <input> <output>`: another DAW's project to a REAPER project.
//!
//! The input's extension picks the converter (`.logicx` Logic Pro, `.ptx`
//! `.ptf` `.pts` Pro Tools, `.als` Ableton Live, `.aaf`, `.dawproject`); the
//! output is a `.rpp`. This crate is the command's parsing and running, so it
//! can be tested; `main` is the thin binary around it.
//!
//! Two of old Studio's commands on REAPER files are here too: `summary`
//! (what a `.rpp` holds) and `combine` (a setlist's `.RPL`, a list of
//! projects, as one project).

use std::path::{Path, PathBuf};

/// What the command line asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Convert `input` to the REAPER project `output`.
    Convert {
        /// The project to read.
        input: PathBuf,
        /// The `.rpp` to write.
        output: PathBuf,
        /// Name every audio file under this folder (Logic Pro and Pro Tools).
        audio_base: Option<PathBuf>,
    },
    /// Say what the REAPER project `project` holds.
    Summary {
        /// The `.rpp` to read.
        project: PathBuf,
    },
    /// Write the projects `list` names, one after another, as one.
    Combine {
        /// The `.RPL`: a path a line.
        list: PathBuf,
        /// The `.rpp` to write.
        output: PathBuf,
        /// Measures between one song and the next.
        gap: u32,
        /// Each song from its start marker to its end marker only.
        trim: bool,
    },
    /// Say how to use the command.
    Help,
}

/// What went wrong.
#[derive(Debug, thiserror::Error)]
pub enum CliError {
    /// The command line is not one the command knows; the text says what to type.
    #[error("{0}\n\n{USAGE}")]
    Usage(String),
    /// The conversion failed, or its result could not be written.
    #[error("{0}")]
    Convert(String),
}

/// How to use the command.
pub const USAGE: &str = "\
usage: daw-convert convert <input> <output.rpp> [--audio-base <folder>]
       daw-convert summary <project.rpp>
       daw-convert combine <list.rpl> <output.rpp> [--gap <measures>] [--trim]

  input        a Logic Pro project (.logicx), Pro Tools session (.ptx .ptf .pts),
               Ableton Live set (.als), .aaf or .dawproject
  output       the REAPER project to write (.rpp)
  --audio-base name every audio file under <folder> instead of where the project
               keeps it: the project folder as it will be on the machine that
               opens the .rpp (Logic Pro and Pro Tools)
  summary      the tempo, tracks, items, markers and regions of a REAPER project
  combine      the projects a .rpl lists, one after another, as one project
  --gap        measures between one song and the next (none)
  --trim       each song from its start marker to its end marker only";

/// Read a command line (without the program name).
///
/// # Errors
///
/// [`CliError::Usage`] when it is not a command the program knows.
pub fn parse<I: IntoIterator<Item = String>>(args: I) -> Result<Command, CliError> {
    let mut args = args.into_iter();
    match args.next().as_deref() {
        None | Some("-h" | "--help" | "help") => Ok(Command::Help),
        Some("convert") => {
            let (mut paths, mut audio_base) = (Vec::new(), None);
            while let Some(arg) = args.next() {
                match arg.as_str() {
                    "--audio-base" => {
                        let folder = args
                            .next()
                            .ok_or_else(|| CliError::Usage("--audio-base needs a folder".to_owned()))?;
                        audio_base = Some(PathBuf::from(folder));
                    }
                    flag if flag.starts_with("--") => return Err(CliError::Usage(format!("unknown option {flag}"))),
                    _ => paths.push(PathBuf::from(arg)),
                }
            }
            match <[PathBuf; 2]>::try_from(paths) {
                Ok([input, output]) => Ok(Command::Convert { input, output, audio_base }),
                Err(paths) => Err(CliError::Usage(format!(
                    "convert takes an input and an output, not {} paths",
                    paths.len()
                ))),
            }
        }
        Some("summary") => match (args.next(), args.next()) {
            (Some(project), None) => Ok(Command::Summary { project: project.into() }),
            _ => Err(CliError::Usage("summary takes one project".to_owned())),
        },
        Some("combine") => {
            let (mut paths, mut gap, mut trim) = (Vec::new(), 0, false);
            while let Some(arg) = args.next() {
                match arg.as_str() {
                    "--gap" => {
                        gap = args
                            .next()
                            .and_then(|measures| measures.parse().ok())
                            .ok_or_else(|| CliError::Usage("--gap needs a number of measures".to_owned()))?;
                    }
                    "--trim" => trim = true,
                    flag if flag.starts_with("--") => return Err(CliError::Usage(format!("unknown option {flag}"))),
                    _ => paths.push(PathBuf::from(arg)),
                }
            }
            let [list, output] =
                <[PathBuf; 2]>::try_from(paths).map_err(|_| CliError::Usage("combine takes a list and an output".to_owned()))?;
            Ok(Command::Combine { list, output, gap, trim })
        }
        Some(other) => Err(CliError::Usage(format!("unknown command {other}"))),
    }
}

/// Run a command; the text is what to tell the person.
///
/// # Errors
///
/// [`CliError::Convert`] when the conversion fails or the output cannot be written.
pub fn run(command: &Command) -> Result<String, CliError> {
    let (input, output, audio_base) = match command {
        Command::Help => return Ok(USAGE.to_owned()),
        Command::Summary { project } => return summary(project),
        Command::Combine { list, output, gap, trim } => return combine(list, output, *gap, *trim),
        Command::Convert { input, output, audio_base } => (input, output, audio_base.as_deref()),
    };
    is_rpp(output)?;
    let text = rpp_text(input, audio_base)?;
    std::fs::write(output, text).map_err(|e| CliError::Convert(format!("cannot write {}: {e}", output.display())))?;
    let mut said = format!("{} -> {}", input.display(), output.display());
    // Written already: what can't be told isn't a failure.
    for note in daw_convert::conversion_notes(&input.to_string_lossy()).unwrap_or_default() {
        said.push_str("\nnote: ");
        said.push_str(&note);
    }
    Ok(said)
}

fn is_rpp(output: &Path) -> Result<(), CliError> {
    if extension_is(output, "rpp") {
        return Ok(());
    }
    Err(CliError::Convert(format!(
        "the output must be a .rpp file, not {}",
        output.display()
    )))
}

/// What the REAPER project at `path` holds, a line a thing.
fn summary(path: &Path) -> Result<String, CliError> {
    let failed = |why: &dyn std::fmt::Display| CliError::Convert(format!("{}: {why}", path.display()));
    let text = std::fs::read_to_string(path).map_err(|why| failed(&why))?;
    let project = rpp::parse_project_text(&text).map_err(|why| failed(&why))?;
    let mut said = path.display().to_string();
    if let Some((bpm, numerator, denominator, _)) = project.properties.tempo {
        said.push_str(&format!("\ntempo {bpm} {numerator}/{denominator}"));
    }
    said.push_str(&format!("\ntracks {}", project.tracks.len()));
    for (number, track) in (1..).zip(&project.tracks) {
        let effects = track.fx_chain.as_ref().map_or(0, |chain| chain.nodes.len());
        said.push_str(&format!(
            "\n  {number} {} ({} items, {effects} effects)",
            track.name,
            track.items.len()
        ));
    }
    said.push_str(&format!("\nmarkers {}", project.markers_regions.markers.len()));
    said.push_str(&format!("\nregions {}", project.markers_regions.regions.len()));
    Ok(said)
}

fn combine(list: &Path, output: &Path, gap: u32, trim: bool) -> Result<String, CliError> {
    is_rpp(output)?;
    let options = rpp::setlist_rpp::CombineOptions {
        gap_measures: gap,
        trim_to_bounds: trim,
    };
    let songs = rpp::setlist_rpp::combine_rpl_to_file(list, output, &options)
        .map_err(|why| CliError::Convert(format!("{}: {why}", list.display())))?;
    let mut said = format!("{} -> {}", list.display(), output.display());
    for song in songs {
        said.push_str(&format!(
            "\n{} from {:.3} s for {:.3} s",
            song.name, song.global_start_seconds, song.duration_seconds
        ));
    }
    Ok(said)
}

/// The `.rpp` text of `input`.
fn rpp_text(input: &Path, audio_base: Option<&Path>) -> Result<String, CliError> {
    // A bundle is a folder, so a path may come with its trailing slash.
    let path = input.to_string_lossy();
    let path = path.trim_end_matches('/');
    let converted = match audio_base {
        None => daw_convert::convert_to_rpp(path),
        Some(base) => {
            let base = base.to_string_lossy();
            if extension_is(Path::new(path), "logicx") {
                daw_convert::logic_to_rpp_with_audio_base(path, &base)
            } else if ["ptx", "ptf", "pts"].iter().any(|e| extension_is(Path::new(path), e)) {
                daw_convert::protools_to_rpp_with_audio_base(path, &base)
            } else {
                return Err(CliError::Usage(
                    "--audio-base applies to Logic Pro and Pro Tools projects".to_owned(),
                ));
            }
        }
    };
    converted.map_err(|e| CliError::Convert(format!("{}: {e}", input.display())))
}

fn extension_is(path: &Path, extension: &str) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(extension))
}

#[cfg(test)]
mod tests;
