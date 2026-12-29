use iroh::SecretKey;

use crate::{
    LinkError,
    device::{Reach, key, open_to_guests},
};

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

/// iroh tells whoever is connected every address it's bound to, and those a
/// router or a relay says it has for them.
#[tokio::test]
async fn an_endpoint_behind_a_relay_has_no_address_to_tell() {
    let bound = async |reach: Reach| {
        let endpoint = open_to_guests(SecretKey::generate(), &reach).await.expect("an endpoint");
        endpoint.bound_sockets().len()
    };
    // Nobody answers there: what's bound doesn't wait for it.
    let relays = vec!["https://127.0.0.1:1".to_owned()];
    assert_eq!(bound(Reach::Relayed { relays: relays.clone() }).await, 0);
    assert!(bound(Reach::Anywhere { relays, public: false }).await > 0, "or this proves nothing");
}
