//! `daw-convert convert <input> <output>`: another DAW's project to a REAPER project.
//!
//! The input's extension picks the converter (`.logicx` Logic Pro, `.ptx`
//! `.ptf` `.pts` Pro Tools, `.als` Ableton Live, `.aaf`, `.dawproject`); the
//! output is a `.rpp`. This crate is the command's parsing and running, so it
//! can be tested; `main` is the thin binary around it.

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

  input        a Logic Pro project (.logicx), Pro Tools session (.ptx .ptf .pts),
               Ableton Live set (.als), .aaf or .dawproject
  output       the REAPER project to write (.rpp)
  --audio-base name every audio file under <folder> instead of where the project
               keeps it: the project folder as it will be on the machine that
               opens the .rpp (Logic Pro and Pro Tools)";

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
        Command::Convert { input, output, audio_base } => (input, output, audio_base.as_deref()),
    };
    if !extension_is(output, "rpp") {
        return Err(CliError::Convert(format!(
            "the output must be a .rpp file, not {}",
            output.display()
        )));
    }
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
