//! A real plug-in's editor, drawn in a window its sandbox's child owns.
//! Needs a display and an installed CLAP plug-in with an editor, so it's
//! run by hand: under `xvfb-run` (with the X libraries on the library
//! path), `FTS_EDITOR_PLUGINS=<folder>` naming a folder of `.clap`s
//! (`~/.clap` when unset), `cargo test -p studio-sandbox-assembly --test
//! integration -- --ignored editor_in_a_child`. It screenshots the display with `xwd`
//! and counts the colours: a drawn editor has many, an empty window one.
//!
//! Under Xvfb with Mesa's software GL, a DPF plug-in (Dragonfly) can't make
//! its GL view ("Failed to realize Pugl view"), floating in this process
//! too: there the child's window is made at the editor's size (the tree
//! printed on failure shows it, the child's) and stays undrawn. On a
//! display with a GPU it draws.

use std::{path::PathBuf, process::Command, sync::Arc, time::Duration};

use clap_host::ClapHost;
use plugin_host::{Format, PluginHost};
use plugin_sandbox::{SandboxHost, Setup, launch::Program};

#[test]
#[ignore = "integration: needs a display and an installed plug-in"]
fn a_sandboxed_plug_ins_editor_is_drawn_in_its_childs_window() {
    let folder = std::env::var_os("FTS_EDITOR_PLUGINS")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").expect("a home")).join(".clap"));
    let catalog = ClapHost::new(clap_host::Setup {
        folders: vec![folder],
        helper: Some(test_plugins::binary("clap-host", "clap-scan")),
        editors: clap_host::main_thread::Editors::default(),
        actions: None,
        offline: false,
    });
    catalog.scan(vec![Format::Clap]);
    let plugin = catalog
        .plugins()
        .into_iter()
        .find(|plugin| plugin.name.contains("Dragonfly"))
        .or_else(|| catalog.plugins().into_iter().next())
        .expect("a CLAP plug-in in the folder");
    let sandbox = SandboxHost::new(Setup {
        launch: Arc::new(Program {
            program: test_plugins::binary("sandboxed-plugin", "sandboxed-plugin"),
            offline: false,
        }),
        catalog: Arc::new(catalog),
        wait: plugin_sandbox::Wait::Offline,
        answer_within: Duration::from_secs(20),
        regions: std::env::temp_dir(),
        most_processes: plugin_sandbox::MOST_PROCESSES,
        actions: None,
    });
    let instance = sandbox.instantiate(plugin.id.clone()).unwrap();
    let token = sandbox.open_editor(instance).unwrap_or_else(|why| panic!("{}: {why}", plugin.name));
    assert_eq!(sandbox.instance(instance).unwrap().editor, Some(token));
    // Drawn: a few frames' time for the plug-in's own drawing.
    let colours = (0..50)
        .map(|_| {
            std::thread::sleep(Duration::from_millis(100));
            colours_on_screen()
        })
        .find(|colours| *colours > 16)
        .unwrap_or_else(colours_on_screen);
    if colours <= 16 {
        let tree = Command::new("xwininfo")
            .args(["-root", "-tree"])
            .output()
            .map(|out| String::from_utf8_lossy(&out.stdout).into_owned());
        eprintln!("{tree:?}");
    }
    assert!(colours > 16, "{}'s editor drew {colours} colours", plugin.name);
    sandbox.close_editor(instance).unwrap();
    sandbox.release(instance).unwrap();
}

/// How many colours the display shows (`xwd -root`, its pixels' distinct
/// 4-byte values).
fn colours_on_screen() -> usize {
    let shot = Command::new("xwd").args(["-root", "-silent"]).output().expect("xwd");
    let header = u32::from_be_bytes(shot.stdout[0..4].try_into().unwrap()) as usize;
    let colours = u32::from_be_bytes(shot.stdout[76..80].try_into().unwrap()) as usize;
    let pixels = &shot.stdout[header + colours * 12..];
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| u32::from_ne_bytes(*pixel))
        .collect::<std::collections::BTreeSet<_>>()
        .len()
}
