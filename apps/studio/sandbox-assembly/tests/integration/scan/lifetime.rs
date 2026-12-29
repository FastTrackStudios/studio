//! A real plug-in wedged inside the helper, even before it can answer Load.
use std::{
    io::{BufRead, BufReader, Read},
    process::{Command, Stdio},
    sync::mpsc,
    time::Duration,
};

use plugin_host::{Descriptor, Format, InstanceId, PluginId};
use plugin_sandbox::wire::{self, Asked, Request};

/// Stand in for Session. The test kills this process only after the plug-in
/// itself has said it is inside its descriptor.
#[test]
#[ignore = "integration: launched by a_hung_plugin_ends_with_its_parent"]
fn parent() {
    let Ok(mode) = std::env::var("FTS_TEST_PARENT_MODE") else { return };
    let bundle = &test_plugins::bundles().gain_delay;
    let mut command = Command::new(test_plugins::binary("sandboxed-plugin", "sandboxed-plugin"));
    command
        .arg(&mode)
        .env("FTS_SANDBOX_PARENT", std::process::id().to_string())
        .env("FTS_TEST_HANG_ON_DESCRIPTOR", "1")
        .stdin(Stdio::piped());
    if mode == "scan" {
        command.arg("clap").arg(bundle);
        if std::env::var_os("FTS_TEST_HOLD_SCAN_PIPE").is_some() {
            command.stdin(Stdio::inherit());
        }
    }
    let mut helper = command.spawn().unwrap();
    if mode == "serve" {
        let plugin = Descriptor {
            id: PluginId::new(Format::Clap, test_plugins::GAIN_DELAY),
            name: "FTS Test Gain Delay".into(),
            vendor: String::new(),
            version: String::new(),
            instrument: false,
            ports: Default::default(),
            path: Some(bundle.display().to_string()),
            host_extensions: vec![],
        };
        wire::send(
            helper.stdin.as_mut().unwrap(),
            &Asked {
                instance: InstanceId(1),
                request: Request::Load { plugin },
            },
        )
        .unwrap();
    }
    // Keep the write end open until the test exits or kills this parent.
    std::io::stdin().read_exact(&mut [0]).unwrap();
    std::process::exit(0);
}

#[test]
#[ignore = "integration: real sandboxed-plugin and test CLAP"]
fn a_hung_plugin_ends_with_its_parent() {
    use std::io::Write;
    for mode in ["scan", "serve"] {
        for killed in [false, true] {
            let mut command = Command::new(std::env::current_exe().unwrap());
            if killed && mode == "scan" {
                command.env("FTS_TEST_HOLD_SCAN_PIPE", "1");
            }
            let mut parent = command
                .args(["--ignored", "--exact", "scan::lifetime::parent", "--nocapture"])
                .env("FTS_TEST_PARENT_MODE", mode)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let output = parent.stdout.take().unwrap();
            let (send, recv) = mpsc::channel();
            std::thread::spawn(move || {
                for line in BufReader::new(output).lines().map_while(Result::ok) {
                    if line.contains("test plug-in entered descriptor") {
                        let _ = send.send(());
                    }
                }
            });
            let started = recv.recv_timeout(Duration::from_secs(20));
            // Keep the scan pipe open past wait(), which would otherwise
            // close it. The supervisor has to notice the parent itself.
            let mut pipe = parent.stdin.take().unwrap();
            if killed || started.is_err() {
                let _ = parent.kill();
            } else {
                pipe.write_all(&[1]).unwrap();
            }
            let status = parent.wait().unwrap();
            assert!(started.is_ok(), "{mode} did not enter the plug-in, parent {status}");
            assert_eq!(status.success(), !killed);
            // The last writer is the process stuck in the plug-in. EOF
            // proves it exited, including the separate Linux reader.
            assert_eq!(
                recv.recv_timeout(Duration::from_secs(5)),
                Err(mpsc::RecvTimeoutError::Disconnected),
                "{mode} survived, killed={killed}"
            );
        }
    }
}

#[test]
#[ignore = "integration: real sandboxed-plugin and test CLAP"]
fn a_timeout_does_not_stop_the_scan_and_retry_replaces_it_on_disk() {
    use plugin_scan::{ScanCatalog, Setup};
    use std::os::unix::fs::{PermissionsExt, symlink};
    let root = std::env::temp_dir().join(format!("scan-lifetime-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let bundles = test_plugins::bundles();
    let folders = vec![bundles.good.clone()];
    symlink(test_plugins::binary("sandboxed-plugin", "sandboxed-plugin"), root.join("helper")).unwrap();
    let program = root.join("scan");
    std::fs::write(
        &program,
        r#"#!/bin/sh
cd "${0%/*}"
echo "$3" >> reads
if [ ! -e retry ]; then export FTS_TEST_HANG_ON_DESCRIPTOR=1; fi
exec ./helper "$@"
"#,
    )
    .unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let setup = Setup {
        program,
        folders: vec![(Format::Clap, folders.clone())],
        cache: Some(root.join("cache")),
        timeout: Duration::from_secs(3),
        turn: Some(root.join("turn")),
    };
    let scan = ScanCatalog::new(setup.clone());
    let report = scan.scan(Format::Clap);
    assert_eq!(report.failed.len(), 1, "{:?}", report.failed);
    assert_eq!(report.failed[0].why, "didn't answer while scanning");
    assert!(report.found.iter().any(|plugin| plugin.id.id == test_plugins::SYNTH));
    let count = || std::fs::read_to_string(root.join("reads")).unwrap().lines().count();
    let before = count();
    let reopened = ScanCatalog::new(setup.clone());
    assert_eq!(reopened.scan(Format::Clap), report);
    assert_eq!(reopened.timeouts(), [bundles.gain_delay.display().to_string()]);
    assert_eq!(count(), before);
    std::fs::write(root.join("retry"), []).unwrap();
    let retry = reopened.rescan(Format::Clap, &folders, Some(&bundles.gain_delay));
    assert!(retry.failed.is_empty(), "{:?}", retry.failed);
    assert!(retry.found.iter().any(|plugin| plugin.id.id == test_plugins::GAIN_DELAY));
    assert!(reopened.timeouts().is_empty());
    assert_eq!(count(), before + 1);
    assert_eq!(ScanCatalog::new(setup).scan(Format::Clap), retry);
    assert_eq!(count(), before + 1);
    std::fs::remove_dir_all(root).unwrap();
}
