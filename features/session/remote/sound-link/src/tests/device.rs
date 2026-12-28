use crate::{LinkError, device::key};

#[test]
fn a_key_is_made_once_kept_private_and_never_replaced() {
    let folder = tempfile::tempdir().expect("a folder");
    let file = folder.path().join("deeper/device.key");
    let made = key(&file).expect("made");
    assert_eq!(key(&file).expect("kept").to_bytes(), made.to_bytes());
    #[cfg(unix)]
    {
        let mode = std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&file).expect("there").permissions());
        assert_eq!(mode & 0o777, 0o600);
    }
    std::fs::write(&file, b"half a key").expect("written");
    let refused = key(&file).expect_err("not a key");
    assert!(matches!(refused, LinkError::NoKey { .. }));
    assert!(!refused.to_string().contains("half"), "what's in the file isn't said");
    assert_eq!(std::fs::read(&file).expect("still there"), b"half a key");
}
