use alloc::string::ToString;

use super::*;

#[test]
fn every_action_reads_as_json_by_its_name() {
    let read: EffectLibraryAction = serde_json::from_str(r#"{"action": "read_effect_file", "name": "chase"}"#).unwrap();
    assert_eq!(read, EffectLibraryAction::ReadEffectFile { name: "chase".to_string() });
    for (json, writes) in [
        (r#"{"action": "list_effect_files"}"#, false),
        (r#"{"action": "create_effect_file", "name": "a", "source": "x"}"#, true),
        (r#"{"action": "update_effect_file", "name": "a", "source": "x"}"#, true),
        (r#"{"action": "list_matricks_presets"}"#, false),
        (r#"{"action": "read_matricks_preset", "name": "a"}"#, false),
        (r#"{"action": "create_matricks_preset", "name": "a", "source": "x"}"#, true),
        (r#"{"action": "update_matricks_preset", "name": "a", "source": "x"}"#, true),
    ] {
        let action: EffectLibraryAction = serde_json::from_str(json).unwrap();
        assert_eq!(action.writes(), writes, "{json}");
    }
}

#[test]
fn a_name_is_plain_words() {
    for good in ["chase", "dark chase", "wings 2"] {
        assert_eq!(check_name(good), Ok(()));
    }
    for bad in ["", "Chase", " chase", "chase ", "dark  chase", "../etc", "a-b", "a_b"] {
        assert!(matches!(check_name(bad), Err(EffectLibraryError::BadName { .. })), "{bad:?}");
    }
}

#[test]
fn every_action_is_checked() {
    let source = "return {}".to_string();
    assert_eq!(EffectLibraryAction::ListEffectFiles.check(), Ok(()));
    assert!(EffectLibraryAction::ReadEffectFile { name: "A".into() }.check().is_err());
    assert_eq!(
        EffectLibraryAction::CreateEffectFile {
            name: "a".into(),
            source: " \n".into()
        }
        .check(),
        Err(EffectLibraryError::EmptySource)
    );
    let huge = "x".repeat(MAX_SOURCE + 1);
    assert!(matches!(
        EffectLibraryAction::UpdateMatricksPreset {
            name: "a".into(),
            source: huge
        }
        .check(),
        Err(EffectLibraryError::TooLarge { .. })
    ));
    assert_eq!(
        EffectLibraryAction::CreateMatricksPreset {
            name: "a b".into(),
            source
        }
        .check(),
        Ok(())
    );
}

#[test]
fn a_refusal_says_the_line() {
    let refusal = EffectLibraryError::DoesNotLoad {
        name: "chase".into(),
        line: Some(3),
        message: "expected `)`".into(),
    };
    assert_eq!(refusal.to_string(), "`chase` didn't load (line 3): expected `)`");
}
