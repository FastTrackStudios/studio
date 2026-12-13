//! Integration test for `daw_convert::file::convert`: the format is chosen by
//! the file's extension, and `.rpp` is the only target.

const INPUT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/dawproject/test.dawproject");

#[test]
fn dawproject_to_rpp() {
    let out = std::env::temp_dir().join("daw_convert_test_dawproject.rpp");
    daw_convert::file::convert(INPUT, &out).expect("convert dawproject -> rpp");

    let rpp = std::fs::read_to_string(&out).unwrap();
    assert!(rpp.starts_with("<REAPER_PROJECT"), "not an RPP: {}", &rpp[..rpp.len().min(40)]);
    assert!(rpp.contains("<TRACK"), "no tracks emitted");
    let _ = std::fs::remove_file(&out);
}

#[test]
fn unsupported_output_errors() {
    let err = daw_convert::file::convert(INPUT, "out.als").unwrap_err();
    assert!(matches!(err, daw_convert::file::ConvertError::UnsupportedOutput(_)));
}

#[test]
fn unsupported_input_errors() {
    let err = daw_convert::convert_to_rpp("song.mp3").unwrap_err();
    assert!(err.to_string().contains("Unsupported input format"), "{err}");
}

#[test]
fn a_logic_bundle_goes_to_the_logic_converter_trailing_slash_or_not() {
    // No such bundle: the error is the Logic reader's, so the extension was routed to it.
    for path in ["missing.logicx", "missing.logicx/"] {
        let err = daw_convert::convert_to_rpp(path).unwrap_err().to_string();
        assert!(err.contains("not a valid .logicx bundle"), "{path}: {err}");
    }
}
