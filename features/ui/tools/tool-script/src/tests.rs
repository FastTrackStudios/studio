//! A Luau tool and a WebAssembly tool, each pressed, moved and let go over
//! a geometry with an item: what they answer, as named calls.

use action_call::Call;
use tool::{Along, Anchor, Axis, Button, Geometry, Held, Input, Out, Point, Rect, Tool};

use crate::*;

/// One item, 100 px wide from x 100, on a lane; 100 px a second.
fn geometry() -> Geometry {
    let mut geometry = Geometry::default();
    geometry.anchors.push(Anchor::new(
        "item:12",
        "item",
        Rect {
            x: 100.0,
            y: 0.0,
            w: 100.0,
            h: 40.0,
        },
    ));
    geometry.axes.push(Axis {
        along: Along::X,
        unit: "seconds".into(),
        points: vec![(0.0, 0.0), (1000.0, 10.0)],
    });
    geometry
}

fn press(x: f64) -> Input {
    Input::Press {
        at: Point { x, y: 10.0 },
        mark: None,
        anchors: Vec::new(),
        held: Held::NONE,
        button: Button::Left,
        clicks: 1,
    }
}

/// Splits the item pressed where it's let go; previews nothing, passes a
/// press on nothing.
const SPLITTER: &str = r#"
local item = nil
function input(event)
  if event.input == "press" then
    for _, anchor in event.under do
      if anchor.kind == "item" then item = tonumber(string.sub(anchor.id, 6)) end
    end
    if item == nil then return "pass" end
    return { cursor = "col-resize" }
  elseif event.input == "move" then
    return { preview = {}, readout = string.format("split at %.1f", event.seconds) }
  elseif event.input == "release" and item ~= nil then
    local at = event.seconds
    local id = item
    item = nil
    return { commit = { { action = "item.split_item", id = id, at = at, new_id = 99 } } }
  end
  return nil
end
"#;

#[test]
fn a_luau_tool_answers_each_input_with_named_calls() {
    let mut splitter = ScriptTool::from_file("splitter.luau", SPLITTER.as_bytes()).expect("loads");
    let geometry = geometry();
    assert_eq!(splitter.id(), "ext.splitter");
    assert_eq!(splitter.input(&geometry, &press(500.0)), Out::Pass, "nothing under: the profile's");
    assert_eq!(splitter.input(&geometry, &press(150.0)), Out::Cursor("col-resize".into()));
    assert_eq!(
        splitter.input(
            &geometry,
            &Input::Move {
                at: Point { x: 170.0, y: 10.0 },
                held: Held::NONE
            }
        ),
        Out::Preview {
            actions: Vec::new(),
            readout: Some("split at 1.7".into())
        }
    );
    let Out::Commit(calls) = splitter.input(
        &geometry,
        &Input::Release {
            at: Point { x: 180.0, y: 10.0 },
            held: Held::NONE,
        },
    ) else {
        panic!("a commit")
    };
    let expected: Call =
        serde_json::from_value(serde_json::json!({"action": "item.split_item", "id": 12, "at": 1.8, "new_id": 99})).unwrap();
    assert_eq!(calls, [expected]);
    assert!(splitter.failed().is_none());
}

#[test]
fn a_luau_tool_is_sandboxed_and_said_when_it_fails() {
    assert!(
        matches!(ScriptTool::from_file("nothing.luau", b"local x = 1"), Err(ScriptError::Load(_))),
        "no input()"
    );
    assert!(
        ScriptTool::from_file("bad.luau", b"function input(e) return io.open('x') end").is_ok(),
        "loads: io is only missing when called"
    );
    let mut bad = ScriptTool::from_file("bad.luau", b"function input(e) return io.open('x') end").unwrap();
    assert_eq!(bad.input(&geometry(), &press(150.0)), Out::Cancel, "no files from a tool");
    assert!(matches!(bad.failed(), Some(ScriptError::Run(_))));
    assert!(matches!(ScriptTool::from_file("notes.txt", b""), Err(ScriptError::Kind(_))));
}

/// Answers every event with a fixed commit, whatever it is: the module's
/// ABI (memory, alloc, input) and nothing else.
const WAT: &str = r#"
(module
  (memory (export "memory") 1)
  (data (i32.const 0) "{\"commit\":[{\"action\":\"item.split_item\",\"id\":12,\"at\":2,\"new_id\":99}]}")
  (global $next (mut i32) (i32.const 1024))
  (func (export "alloc") (param $len i32) (result i32)
    (local $at i32)
    (local.set $at (global.get $next))
    (global.set $next (i32.add (global.get $next) (local.get $len)))
    (local.get $at))
  (func (export "input") (param $ptr i32) (param $len i32) (result i64)
    (i64.const 68)))
"#;

#[test]
fn a_webassembly_tool_answers_through_its_memory() {
    let bytes = wat::parse_str(WAT).expect("wat");
    let mut fixed = ScriptTool::from_file("fixed.wasm", &bytes).expect("loads");
    let Out::Commit(calls) = fixed.input(&geometry(), &press(150.0)) else {
        panic!("a commit: {:?}", fixed.failed())
    };
    assert_eq!(calls[0].name, "item.split_item");
    assert!(matches!(
        ScriptTool::from_file("empty.wasm", &wat::parse_str("(module)").unwrap()),
        Err(ScriptError::Load(_))
    ));
}

#[test]
fn a_reply_is_nothing_pass_a_cursor_a_preview_a_commit_or_done() {
    use serde_json::json;
    assert_eq!(reply(&json!(null)), Ok(Out::Nothing));
    assert_eq!(reply(&json!("pass")), Ok(Out::Pass));
    assert_eq!(reply(&json!({"cancel": true})), Ok(Out::Cancel));
    assert_eq!(reply(&json!({"done": true})), Ok(Out::Done(Vec::new())));
    assert!(matches!(reply(&json!({"commit": "item.split_item"})), Err(ScriptError::Reply(_))));
    assert!(matches!(reply(&json!(3)), Err(ScriptError::Reply(_))));
}

#[test]
fn an_event_says_where_and_whats_under_it() {
    let event = event(&geometry(), &press(150.0));
    assert_eq!(event["input"], "press");
    assert_eq!(event["seconds"], 1.5);
    assert_eq!(event["under"][0]["id"], "item:12");
    assert_eq!(event["clicks"], 1);
}

/// The splitter, under the tool contract's own promises.
struct SplitterRig(ScriptTool);

impl tool_conformance::Rig for SplitterRig {
    type Tool = ScriptTool;
    fn tool(&mut self) -> &mut ScriptTool {
        &mut self.0
    }
    fn geometry(&self) -> Geometry {
        geometry()
    }
    fn start(&self) -> Vec<Input> {
        vec![
            press(150.0),
            Input::Move {
                at: Point { x: 170.0, y: 10.0 },
                held: Held::NONE,
            },
        ]
    }
    fn finish(&self) -> Input {
        Input::Release {
            at: Point { x: 180.0, y: 10.0 },
            held: Held::NONE,
        }
    }
}

fn splitter_rig() -> SplitterRig {
    SplitterRig(ScriptTool::from_file("splitter.luau", SPLITTER.as_bytes()).expect("loads"))
}

tool_conformance::suite!(splitter_rig);
