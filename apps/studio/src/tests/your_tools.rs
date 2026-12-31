//! Tools of yours in a window: loaded from the Tools folder's files, added
//! to the arrangement's own, bound in the mouse map, and what they ask for
//! run by name (a preview's only when it's the view's).

use tool::{Anchor, Button, Geometry, Held, Input, Out, Point, Rect};

use crate::your_tools;

/// Mutes the item it's pressed on, on release; previews a time selection
/// (the view's own) as it moves, and a mute (the song's) to be refused.
const MUTER: &str = r#"
local item = nil
function input(event)
  if event.input == "press" then
    for _, anchor in event.under do
      if anchor.kind == "item" then item = tonumber(string.sub(anchor.id, 6)) end
    end
    if item == nil then return "pass" end
    return nil
  elseif event.input == "release" and item ~= nil then
    local id = item
    item = nil
    return { commit = { { action = "item.set_item_mute", id = id, muted = true } } }
  end
  return nil
end
"#;

fn geometry() -> Geometry {
    let mut geometry = Geometry::default();
    geometry.anchors.push(Anchor::new(
        "item:7",
        "item",
        Rect {
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 40.0,
        },
    ));
    geometry
}

#[test]
fn a_tool_file_is_a_tool_by_its_name_and_a_bad_one_is_left_out() {
    let files = vec![
        ("muter.luau".to_owned(), MUTER.as_bytes().to_vec()),
        ("broken.luau".to_owned(), b"function".to_vec()),
    ];
    assert_eq!(your_tools::ids(&files), ["ext.muter"]);
    let made = (your_tools::maker(files))();
    assert_eq!(made.iter().map(|tool| tool.id().to_owned()).collect::<Vec<_>>(), ["ext.muter"]);
    assert!(your_tools::is_tool("x.wasm") && your_tools::is_tool("x.lua") && !your_tools::is_tool("x.styx"));
}

#[test]
fn what_a_tool_of_yours_commits_is_a_named_call_the_arrangement_runs() {
    let mut made = (your_tools::maker(vec![("muter.luau".to_owned(), MUTER.as_bytes().to_vec())]))();
    let tool = &mut made[0];
    let geometry = geometry();
    let at = Point { x: 50.0, y: 10.0 };
    assert_eq!(
        tool.input(
            &geometry,
            &Input::Press {
                at,
                mark: None,
                anchors: Vec::new(),
                held: Held::NONE,
                button: Button::Left,
                clicks: 1
            }
        ),
        Out::Nothing
    );
    let Out::Commit(acts) = tool.input(&geometry, &Input::Release { at, held: Held::NONE }) else {
        panic!("a commit")
    };
    let [timeline_view_model::tools::Act::Call { call, live: false }] = acts.as_slice() else {
        panic!("{acts:?}")
    };
    let action = actions::Action::from_call(call.clone()).expect("an action by name");
    assert_eq!(action.name().to_string(), "item.set_item_mute");
    assert_eq!(your_tools::refused(&action, false), None, "a commit may change the song");
    assert!(your_tools::refused(&action, true).is_some(), "a preview may not");
    let view = actions::Action::from_call(action_call::Call::new("timeline.scroll_to").with("at", action_call::Value::Float(1.0)))
        .expect("a view action");
    assert_eq!(your_tools::refused(&view, true), None, "a preview may move the view");
}

#[test]
fn a_tool_of_yours_bound_in_the_mouse_map_is_what_a_drag_from_there_picks() {
    use timeline_view_model::bindings::{Bindings, Held as Keys, Place};
    let change = key_bindings::MouseBinding {
        place: "item".into(),
        held: Keys::ALT.modifiers(),
        does: "ext.muter".into(),
    };
    let (bindings, unapplied) = Bindings::default().with(&[change]);
    assert!(unapplied.is_empty());
    assert_eq!(bindings.does(Place::Item, Keys::ALT), None, "the copy it replaced");
    assert!(bindings.yours.contains(&(Place::Item, Keys::ALT, "ext.muter".into())));
    let profile = timeline_view_model::tools::profile(&bindings);
    assert!(
        profile
            .picks
            .iter()
            .any(|pick| pick.tool == "ext.muter" && pick.over == "item" && pick.held.is_some_and(|held| held.alt))
    );
}

/// A tool of yours as the arrangement holds it, under the tool contract's
/// own promises.
struct MuterRig(your_tools::YourTool);

impl tool_conformance::Rig for MuterRig {
    type Tool = your_tools::YourTool;
    fn tool(&mut self) -> &mut your_tools::YourTool {
        &mut self.0
    }
    fn geometry(&self) -> Geometry {
        geometry()
    }
    fn start(&self) -> Vec<Input> {
        vec![Input::Press {
            at: Point { x: 50.0, y: 10.0 },
            mark: None,
            anchors: Vec::new(),
            held: Held::NONE,
            button: Button::Left,
            clicks: 1,
        }]
    }
    fn finish(&self) -> Input {
        Input::Release {
            at: Point { x: 50.0, y: 10.0 },
            held: Held::NONE,
        }
    }
}

fn muter_rig() -> MuterRig {
    MuterRig(your_tools::YourTool::load("muter.luau", MUTER.as_bytes()).expect("loads"))
}

tool_conformance::suite!(muter_rig);

/// A script's own handle, on the lane the multi-tool's zones are over.
const HANDLE: &str = r#"
local from = nil
function input(event)
  if event.input == "press" then
    from = event.x
    return nil
  elseif event.input == "move" and from ~= nil then
    return { preview = { { action = "timeline.scroll_to", at = 1.0 } } }
  elseif event.input == "release" and from ~= nil then
    local start = from
    from = nil
    if event.x == start then return nil end
    return { commit = { { action = "item.set_item_mute", id = 7, muted = true } } }
  elseif event.input == "cancel" then
    from = nil
    return { cancel = true }
  end
  return nil
end
"#;

/// What the host makes of each input, whoever's tool it is: whether a
/// gesture is held, whether a preview is shown, and how many steps are
/// written.
fn course(
    tool: Box<dyn tool::Tool<Action = timeline_view_model::tools::Act>>,
    geometry: &Geometry,
    inputs: &[tool_host::host::Raw],
) -> Vec<(bool, bool, usize)> {
    let profile = tool::Profile {
        name: "one".into(),
        picks: vec![tool::Pick {
            over: "envelope-lane".into(),
            held: None,
            on: tool::Trigger::default(),
            tool: tool.id().to_owned(),
        }],
    };
    let mut host = tool_host::host::Host::new(vec![tool], profile);
    inputs
        .iter()
        .map(|raw| {
            let effects = host.input(geometry, raw);
            let shown = matches!(&effects.preview, tool_host::host::Preview::Show { actions, .. } if !actions.is_empty());
            (effects.holding.is_some(), shown, effects.commit.len())
        })
        .collect()
}

/// The multi-tool's own zone and a script's, side by side in one place:
/// every gesture runs the same course through the tool host.
#[test]
fn a_scripts_handle_and_a_built_in_one_run_the_same_course() {
    use timeline_view_model::tools::{Envelope, Scene};
    use tool_host::host::Raw;
    let envelope = {
        let mut envelope = automation::Envelope::new(automation::EnvelopeId(7), automation::Target::Pan(track::TrackId(1)));
        envelope.points = vec![curve::Point::new(0.0, 0.0), curve::Point::new(1.0, 0.5)];
        envelope.visible = true;
        envelope
    };
    let actions = [
        track::TrackAction::AddTrack {
            track: track::Track::new(track::TrackId(1), "One"),
        }
        .into(),
        automation::AutomationAction::AddEnvelope { envelope }.into(),
    ];
    let mut scene = Scene {
        project: project::ProjectState::default().apply_all(&actions).expect("a song"),
        pixels_per_second: 100.0,
        multi_tool: true,
        ..Scene::default()
    };
    scene.timeline.presence.time_selection = Some(timeline::Range { start: 0.0, end: 1.0 });
    let mut geometry = Geometry::default();
    let lane = Rect {
        x: 0.0,
        y: 0.0,
        w: 400.0,
        h: 40.0,
    };
    geometry
        .anchors
        .push(Anchor::new("envelope:7", "envelope-lane", lane).with("envelope", tool::Value::Num(7.0)));

    let held = Held::NONE;
    let (start, end) = (Point { x: 8.0, y: 4.0 }, Point { x: 14.0, y: 12.0 });
    let down = |at| Raw::Down {
        at,
        held,
        button: Button::Left,
        clicks: 1,
    };
    let key = |name: &str| Raw::Key { name: name.into(), held };
    let cases = [
        ("a drag", vec![down(start), Raw::Move { at: end, held }, Raw::Up { at: end, held }]),
        ("a click", vec![down(start), Raw::Up { at: start, held }]),
        (
            "Escape on the way",
            vec![down(start), Raw::Move { at: end, held }, key("Escape"), Raw::Up { at: end, held }],
        ),
        ("a hover", vec![Raw::Move { at: end, held }, Raw::Up { at: end, held }]),
        (
            "one drag after another",
            vec![
                down(start),
                Raw::Move { at: end, held },
                Raw::Up { at: end, held },
                down(start),
                Raw::Move { at: end, held },
                Raw::Up { at: end, held },
            ],
        ),
    ];
    for (case, inputs) in cases {
        let built_in = Box::new(Envelope::new(std::rc::Rc::new(std::cell::RefCell::new(scene.clone()))));
        let script = Box::new(your_tools::YourTool::load("handle.luau", HANDLE.as_bytes()).expect("loads"));
        assert_eq!(course(built_in, &geometry, &inputs), course(script, &geometry, &inputs), "{case}");
    }
}
