//! Where a macOS bundle's library is: the executable its `Info.plist`
//! names, else the bundle's own name.

use std::path::{Path, PathBuf};

use crate::module::mac_library;

/// A bundle laid out as macOS has one, in a folder of this test's own.
fn bundle(test: &str, name: &str, executable: Option<&str>) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("vst3-host-{test}-{}", std::process::id()));
    let bundle = folder.join(format!("{name}.vst3"));
    let contents = bundle.join("Contents");
    std::fs::create_dir_all(contents.join("MacOS")).expect("a scratch bundle");
    if let Some(executable) = executable {
        let info = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>CFBundleExecutable</key><string>{executable}</string></dict></plist>"#
        );
        std::fs::write(contents.join("Info.plist"), info).expect("its Info.plist");
    }
    bundle
}

fn tidy(bundle: &Path) {
    // A scratch folder left behind is harmless.
    let _ = std::fs::remove_dir_all(bundle.parent().expect("its folder"));
}

#[test]
fn a_bundle_naming_another_executable_is_loaded_by_it() {
    let ozone = bundle("named", "Ozone 12", Some("PluginHooksVST3"));
    assert_eq!(mac_library(&ozone), ozone.join("Contents/MacOS/PluginHooksVST3"));
    tidy(&ozone);
}

#[test]
fn a_bundle_naming_none_is_loaded_by_its_own_name() {
    let plain = bundle("unnamed", "Pro-C 3", None);
    assert_eq!(mac_library(&plain), plain.join("Contents/MacOS/Pro-C 3"));
    tidy(&plain);
}
