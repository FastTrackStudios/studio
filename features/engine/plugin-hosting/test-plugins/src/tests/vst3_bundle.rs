//! The VST3 test plug-in is laid out as VST3's module layout says, so any
//! VST3 host (ours, a DAW) finds it.

#[test]
fn the_vst3_gain_delay_is_a_bundle_with_its_library_where_the_platform_looks() {
    let built = crate::vst3();
    let bundle = &built.gain_delay;
    assert_eq!(bundle.parent(), Some(built.folder.as_path()));
    assert_eq!(bundle.extension().and_then(|it| it.to_str()), Some("vst3"));
    let contents = bundle.join("Contents");
    let library = if cfg!(target_os = "macos") {
        contents.join("MacOS").join("FTS Test VST3 Gain Delay")
    } else if cfg!(target_os = "windows") {
        contents.join("x86_64-win").join("FTS Test VST3 Gain Delay.vst3")
    } else {
        contents
            .join(format!("{}-linux", std::env::consts::ARCH))
            .join("FTS Test VST3 Gain Delay.so")
    };
    assert!(library.is_file(), "{} isn't there", library.display());
    assert_eq!(crate::vst3().gain_delay, *bundle, "built once");
}
