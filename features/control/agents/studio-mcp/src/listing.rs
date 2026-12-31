//! The tool list is sent in full on every set change. Keep the summary and
//! the validation rules there. A single lookup (including MCP describe)
//! still gets the original operation and its complete field documentation.
use architect_surface::{Fault, Op, Subscription, Surface};
use serde_json::Value;
use std::sync::Arc;

pub(super) struct Listing {
    original: Arc<dyn Surface>,
    tools: Vec<Op>,
}

impl Listing {
    pub fn new(original: Arc<dyn Surface>) -> Self {
        let mut tools = original.ops().to_vec();
        for op in &mut tools {
            op.description.clone_from(&op.summary);
            brief(&mut op.input);
        }
        Self { original, tools }
    }
}

/// Only strip schema annotations, never a property named "description".
fn brief(schema: &mut Value) {
    let Some(fields) = schema.as_object_mut() else { return };
    if fields.get("description").is_some_and(Value::is_string) {
        fields.remove("description");
    }
    for (key, value) in fields {
        match key.as_str() {
            "properties" | "$defs" | "patternProperties" | "definitions" => {
                if let Some(defs) = value.as_object_mut() {
                    for field in defs.values_mut() {
                        brief(field)
                    }
                }
            }
            "anyOf" | "oneOf" | "allOf" | "prefixItems" => {
                if let Some(items) = value.as_array_mut() {
                    for item in items {
                        brief(item)
                    }
                }
            }
            "items" | "additionalProperties" | "not" | "if" | "then" | "else" => brief(value),
            _ => (),
        }
    }
}

impl Surface for Listing {
    fn ops(&self) -> &[Op] {
        &self.tools
    }
    fn op(&self, name: &str) -> Result<&Op, Fault> {
        self.original.op(name)
    }
    fn call(&self, op: &str, args: Value) -> Result<Value, Fault> {
        self.original.call(op, args)
    }
    fn begin_group(&self, label: &str) -> Result<(), Fault> {
        self.original.begin_group(label)
    }
    fn end_group(&self, label: &str, keep: bool) -> Result<(), Fault> {
        self.original.end_group(label, keep)
    }
    fn subscribe(&self, op: &str, args: Value) -> Result<Subscription, Fault> {
        self.original.subscribe(op, args)
    }
}

#[test]
fn listing_keeps_a_description_argument_and_constant_data() {
    use serde_json::json;
    let mut schema = json!({"properties":{"description":{"type":"string","description":"note"}},"required":["description"],"const":{"description":"value"}});
    brief(&mut schema);
    assert_eq!(
        schema,
        json!({"properties":{"description":{"type":"string"}},"required":["description"],"const":{"description":"value"}})
    );
}
