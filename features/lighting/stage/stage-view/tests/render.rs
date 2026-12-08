//! The stage drawn for a picture built by hand, rendered to HTML: each
//! fixture lit as its bytes say, a lit head's beam, a window with no
//! engine said so.

use dioxus::prelude::*;
use stage_picture::{Kind, StageFixture, StagePicture};
use stage_view::StageView;

fn picture() -> StagePicture {
    let fixture = |chan, name: &str, x, kind, intensity, colour, pan| StageFixture {
        chan,
        name: name.into(),
        x,
        y: if kind == Kind::Mover { 3.0 } else { 0.0 },
        kind,
        intensity,
        colour,
        pan,
        tilt: pan.map(|_| 60.0),
        patched: true,
        cell: None,
    };
    StagePicture {
        fixtures: vec![
            fixture(1, "Par 1", -1.0, Kind::Wash, 1.0, [255, 0, 0], None),
            fixture(2, "Par 2", 1.0, Kind::Wash, 0.5, [0, 0, 255], None),
            fixture(9, "Spot 1", 0.0, Kind::Mover, 1.0, [255, 255, 230], Some(-90.0)),
        ],
    }
}

fn app() -> Element {
    rsx! { StageView { picture: Some(picture()), width: 800.0, height: 450.0 } }
}

fn dark() -> Element {
    rsx! { StageView { picture: None, width: 800.0, height: 450.0 } }
}

#[test]
fn each_fixture_is_lit_as_its_bytes_say_and_a_head_throws_its_beam() {
    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);
    assert!(
        html.contains(r##"data-fixture="Par 1" data-colour="#ff0000" data-intensity="100""##),
        "red at full"
    );
    assert!(
        html.contains(r##"data-fixture="Par 2" data-colour="#000080" data-intensity="50""##),
        "blue at half"
    );
    assert!(html.contains(r#"data-beam="Spot 1""#), "the head's beam");
    let mut none = VirtualDom::new(dark);
    none.rebuild_in_place();
    assert!(dioxus_ssr::render(&none).contains("no engine"), "said, not drawn dark");
}
