//! The wiring of `sandboxed-plugin`, the program each sandboxed plug-in
//! runs in: which host opens a plug-in of each format in the child.
//! `plugin_sandbox::child` does the rest.

use std::{
    io::{self, BufReader},
    path::PathBuf,
    sync::Arc,
};

use clap_host::{ClapHost, Setup};
use plugin_host::{Descriptor, Format, PluginError};
use plugin_sandbox::child::{self, Opened};

/// Serve one plug-in on this process's stdin and stdout until stdin
/// closes.
///
/// # Errors
///
/// A pipe broke.
pub fn serve() -> io::Result<()> {
    let mut from = BufReader::new(io::stdin().lock());
    child::run(&open, &mut from, &mut io::stdout().lock())
}

/// The host for `plugin`'s format, with only its bundle read (here, in the
/// child: a plug-in that crashes as it's read takes only the child).
fn open(plugin: &Descriptor) -> Result<Opened, PluginError> {
    let unhosted = |why: &str| PluginError::LoadFailed {
        id: plugin.id.to_string(),
        why: why.into(),
    };
    let bundle = plugin.path.as_ref().map(PathBuf::from).ok_or_else(|| unhosted("it has no file"))?;
    match plugin.id.format {
        Format::Clap => {
            let host = ClapHost::new(Setup {
                folders: Vec::new(),
                helper: None,
                // On macOS a plug-in's window must be made on the process's
                // main thread, which runs no AppKit loop here yet.
                editors: !cfg!(target_os = "macos"),
            });
            host.scan_only(&[bundle]);
            Ok(Opened {
                host: Arc::new(host.clone()),
                sound: Arc::new(host),
            })
        }
        Format::Vst3 | Format::Vst | Format::Au | Format::Lv2 | Format::Js | Format::BuiltIn => {
            Err(unhosted("the sandbox doesn't host this format"))
        }
    }
}
