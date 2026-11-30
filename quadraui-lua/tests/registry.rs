//! Black-box coverage over `quadraui_lua::LuaUi`, driven the way a host
//! would: load a Lua chunk, run it, read back what it built. Every test
//! here goes through the real `ui` global -- nothing reaches into
//! `quadraui_lua`'s internals.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Mutex, MutexGuard};

use mlua::LuaSerdeExt;
use quadraui::WidgetId;
use quadraui_lua::LuaUiHost;
use serde_json::Value;

#[derive(Default)]
struct RecordingHost {
    repaints: RefCell<u32>,
    errors: RefCell<Vec<String>>,
}

impl LuaUiHost for RecordingHost {
    fn request_repaint(&self) {
        *self.repaints.borrow_mut() += 1;
    }
    fn report_error(&self, message: &str) {
        self.errors.borrow_mut().push(message.to_string());
    }
    fn schedule_callback(&self, _callback: mlua::RegistryKey) {}
}

/// Serializes the tests that read the process-wide widget-kind registry
/// against the one that registers a runtime kind into it. `cargo test`
/// runs this file's tests on parallel threads, and a kind registered
/// mid-walk shows up in `wire_schema()` without being known to a `LuaUi`
/// built before the registration.
static KIND_REGISTRY: Mutex<()> = Mutex::new(());

fn lock_kind_registry() -> MutexGuard<'static, ()> {
    KIND_REGISTRY
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn new_ui() -> (quadraui_lua::LuaUi, Rc<RecordingHost>) {
    let host = Rc::new(RecordingHost::default());
    let ui = quadraui_lua::LuaUi::new(Rc::clone(&host) as Rc<dyn LuaUiHost>)
        .expect("LuaUi::new should install the ui global cleanly");
    (ui, host)
}

/// Resolves a `$ref` against the document's own `$defs`, the same
/// indirection the exported wire schema uses for every nested descriptor
/// field.
fn resolve<'a>(doc: &'a Value, schema: &'a Value) -> &'a Value {
    match schema.get("$ref").and_then(Value::as_str) {
        Some(reference) => {
            let name = reference.trim_start_matches("#/$defs/");
            resolve(doc, &doc["$defs"][name])
        }
        None => schema,
    }
}

/// A minimal instance of `schema`: only its required properties, each at
/// the simplest value of its own type. Mirrors
/// `quadraui_binding_core::wire::schema::tests::minimal` (duplicated here,
/// not imported: that helper is private to a `#[cfg(test)]` module in a
/// different crate), so a new widget kind's minimal sample is generated
/// from its schema automatically, with nothing here naming the kind.
fn minimal(doc: &Value, schema: &Value, depth: usize) -> Value {
    assert!(depth < 40, "minimal sample recursion too deep: {schema}");
    let schema = resolve(doc, schema);
    if let Some(value) = schema.get("const") {
        return value.clone();
    }
    if let Some(values) = schema.get("enum").and_then(Value::as_array) {
        return values[0].clone();
    }
    for key in ["oneOf", "anyOf"] {
        if let Some(options) = schema.get(key).and_then(Value::as_array) {
            let option = options
                .iter()
                .find(|o| resolve(doc, o).get("type") != Some(&serde_json::json!("null")))
                .unwrap_or(&options[0]);
            return minimal(doc, option, depth + 1);
        }
    }
    if let Some(parts) = schema.get("allOf").and_then(Value::as_array) {
        let mut merged = serde_json::Map::new();
        for part in parts {
            if let Value::Object(fields) = minimal(doc, part, depth + 1) {
                merged.extend(fields);
            }
        }
        return Value::Object(merged);
    }
    let ty = match schema.get("type") {
        Some(Value::Array(types)) => types
            .iter()
            .find(|t| *t != "null")
            .cloned()
            .unwrap_or(serde_json::json!("null")),
        Some(ty) => ty.clone(),
        None if schema.get("properties").is_some() => serde_json::json!("object"),
        None => return serde_json::json!({}),
    };
    match ty.as_str().unwrap_or("null") {
        "string" => serde_json::json!("x"),
        "integer" => serde_json::json!(schema
            .get("minimum")
            .cloned()
            .unwrap_or(serde_json::json!(0))),
        "number" => serde_json::json!(0.0),
        "boolean" => serde_json::json!(false),
        "array" => match schema.get("prefixItems").and_then(Value::as_array) {
            Some(items) => Value::Array(
                items
                    .iter()
                    .map(|item| minimal(doc, item, depth + 1))
                    .collect(),
            ),
            None => serde_json::json!([]),
        },
        "object" => {
            let mut out = serde_json::Map::new();
            for name in schema
                .get("required")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                let prop = &schema["properties"][name];
                out.insert(name.to_string(), minimal(doc, prop, depth + 1));
            }
            Value::Object(out)
        }
        _ => Value::Null,
    }
}

/// Calls the real `ui.widget(kind, props)` Lua function with `props`
/// converted straight from JSON through `mlua`'s own serde bridge
/// (`LuaSerdeExt::to_value`) -- rather than re-rendering `props` as Lua
/// source text, which has no way to tell an empty JSON array from an
/// empty JSON object (both are just `{}` as Lua table syntax); the serde
/// bridge marks an empty sequence with `Lua::array_metatable` itself, so
/// a kind whose minimal sample has an empty-but-required array field
/// (`top_items: []`, say) still round-trips correctly.
fn call_ui_widget(lua: &mlua::Lua, kind: &str, props: &Value) -> mlua::Result<()> {
    let ui: mlua::Table = lua.globals().get("ui")?;
    let widget: mlua::Function = ui.get("widget")?;
    let lua_props = lua.to_value(props)?;
    let result: mlua::Result<()> = widget.call((kind.to_string(), lua_props));
    result
}

/// Sets `value`'s `"id"` field to `id`, walking `schema`'s own declared
/// `properties` (not just the fields `minimal` happened to fill in) to
/// find where it belongs -- almost every kind's `"id"` is a top-level
/// field, but one can declare it optional (`find_replace`, defaulted) so
/// `minimal` never put a placeholder there, and a composite kind nests
/// its identity inside a field that is itself a descriptor (`tree_table`'s
/// `id` lives on its wrapped `table`). Only ever descends into an object
/// field's own schema, never an array's, so a row's own `"id"` (this
/// crate's own row-keying convention) is never mistaken for the widget's.
/// Returns whether a property named `"id"` was found anywhere.
fn set_id(doc: &Value, schema: &Value, value: &mut Value, id: &str) -> bool {
    let resolved = resolve(doc, schema);
    let Some(properties) = resolved.get("properties").and_then(Value::as_object) else {
        return false;
    };
    let Value::Object(fields) = value else {
        return false;
    };
    if properties.contains_key("id") {
        fields.insert("id".to_string(), Value::String(id.to_string()));
        return true;
    }
    for (name, field_schema) in properties {
        if let Some(nested) = fields.get_mut(name) {
            if set_id(doc, field_schema, nested, id) {
                return true;
            }
        }
    }
    false
}

/// Every registry kind builds from Lua with a minimal valid prop set
/// generated straight from the schema -- so a new widget kind is covered
/// here automatically, with no edit to this test.
#[test]
fn every_registry_kind_builds_from_a_minimal_schema_sample() {
    let _registry = lock_kind_registry();
    let doc = quadraui_binding_core::wire::schema::wire_schema();
    let kinds = doc["kinds"].as_object().expect("kinds map");
    assert!(
        kinds.len() >= 48,
        "expected every static kind plus any runtime ones"
    );

    // One `LuaUi` for every kind, not one per kind: `LuaUi::new` compiles a
    // schema validator per registry kind, so building a fresh one inside
    // the loop would pay that cost ~48 times over for no reason -- every
    // kind below gets its own widget id, so nothing here collides.
    let (ui, host) = new_ui();
    for (kind, schema) in kinds {
        if kind == "scripted_widget" {
            // Carries no schema of its own to build a minimal sample
            // from -- not one of `quadraui_lua`'s buildable leaf kinds.
            continue;
        }
        let mut props = minimal(&doc, schema, 0);
        let id = format!("{kind}-leaf");
        assert!(
            set_id(&doc, schema, &mut props, &id),
            "{kind}'s schema has no \"id\" property anywhere to set: {props}"
        );
        call_ui_widget(ui.lua(), kind, &props)
            .unwrap_or_else(|err| panic!("minimal {kind} sample {props} failed to build: {err}"));
        let (built_kind, _) = ui
            .widget(WidgetId::new(id))
            .unwrap_or_else(|| panic!("{kind} should have been retained under its own id"));
        assert_eq!(built_kind, *kind);
    }
    assert!(host.errors.borrow().is_empty());
}

/// An unknown widget kind raises a Lua error naming it.
#[test]
fn an_unknown_kind_is_rejected_by_name() {
    let (ui, _host) = new_ui();
    let err = ui
        .lua()
        .load(r#"ui.widget("definitely_not_a_kind", { id = "x" })"#)
        .exec()
        .expect_err("an unknown kind must fail to build");
    assert!(err.to_string().contains("definitely_not_a_kind"), "{err}");
}

/// An unknown prop on an otherwise-valid kind raises a Lua error naming
/// the field.
#[test]
fn an_unknown_prop_is_rejected_by_name() {
    let (ui, _host) = new_ui();
    let err = ui
        .lua()
        .load(r#"ui.widget("switch", { id = "sw:1", nope = true })"#)
        .exec()
        .expect_err("an unrecognised prop must fail to build");
    assert!(err.to_string().contains("nope"), "{err}");
}

/// A prop of the wrong type raises a Lua error naming the field.
#[test]
fn a_wrong_typed_prop_is_rejected_by_name() {
    let (ui, _host) = new_ui();
    let err = ui
        .lua()
        .load(r#"ui.widget("switch", { id = "sw:1", value = "nope" })"#)
        .exec()
        .expect_err("a wrong-typed prop must fail to build");
    assert!(err.to_string().contains("value"), "{err}");
}

/// A keyed row update on a 5,000-row table produces a patch sized by the
/// one row that changed: the returned row carries only its own key plus
/// the patched field, and the table's other 4,999 rows are untouched.
#[test]
fn a_keyed_row_update_on_a_5000_row_table_is_an_o1_sized_patch() {
    let (ui, _host) = new_ui();
    ui.lua()
        .load(
            r#"
            local rows = {}
            for i = 1, 5000 do
                rows[i] = { id = "row-" .. i, text = "Row " .. i, fg = { r = 0, g = 0, b = 0, a = 255 } }
            end
            big = ui.widget("message_list", { id = "ml:big", rows = rows })
            "#,
        )
        .exec()
        .expect("building a 5000-row table should succeed");

    let change: mlua::Table = ui
        .lua()
        .load(r#"return big:update_row("rows", "row-2500", { text = "Updated" })"#)
        .eval()
        .expect("update_row on an existing key should succeed");

    assert_eq!(change.get::<_, String>("type").unwrap(), "row_updated");
    let row: mlua::Table = change.get("row").unwrap();
    assert_eq!(row.get::<_, String>("text").unwrap(), "Updated");
    assert_eq!(
        row.pairs::<String, mlua::Value>().count(),
        3,
        "the patch should carry only the row's own fields, not the table"
    );

    let (_, value) = ui.widget(WidgetId::new("ml:big")).unwrap();
    let rows = value["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 5000, "the rest of the table must be untouched");
    assert_eq!(rows[2499]["text"], serde_json::json!("Updated"));
    assert_eq!(rows[0]["text"], serde_json::json!("Row 1"));

    // The host's own read path (`take_changes`) must see the same O(1)
    // patch, not the whole 5,000-row table: this is what actually reaches
    // the host, as opposed to what `update_row` merely returned to Lua.
    let changes = ui.take_changes();
    let (changed_id, change) = changes
        .last()
        .expect("update_row should have queued a change for the host");
    assert_eq!(*changed_id, WidgetId::new("ml:big"));
    match change {
        quadraui_lua::Change::Row(quadraui_lua::RowChange::Updated { field, key, row }) => {
            assert_eq!(field, "rows");
            assert_eq!(key, &serde_json::json!("row-2500"));
            assert_eq!(
                row.as_object().unwrap().len(),
                3,
                "the host's own queue must carry only the one row, not the table"
            );
        }
        other => panic!("expected the host's queue to carry a RowChange::Updated, got {other:?}"),
    }
}

/// A callback error raised from an event handler is caught and reported
/// through the host, never left to unwind into the dispatch call -- and a
/// second event still reaches a second, well-behaved callback afterwards.
#[test]
fn a_callback_error_is_isolated_and_a_later_callback_still_runs() {
    let (ui, host) = new_ui();
    ui.lua()
        .load(
            r#"
            local bad = ui.widget("switch", { id = "sw:bad", value = false })
            bad:on("SwitchToggled", function(event) error("boom") end)

            local good = ui.widget("switch", { id = "sw:good", value = false })
            good_saw = nil
            good:on("SwitchToggled", function(event) good_saw = event.value end)
            "#,
        )
        .exec()
        .unwrap();

    ui.dispatch_event(&quadraui::UiEvent::SwitchToggled {
        widget: WidgetId::new("sw:bad"),
        value: true,
    });
    ui.dispatch_event(&quadraui::UiEvent::SwitchToggled {
        widget: WidgetId::new("sw:good"),
        value: true,
    });

    let errors = host.errors.borrow();
    assert_eq!(errors.len(), 1);
    assert!(errors[0].contains("boom"), "{errors:?}");

    let good_saw: Option<bool> = ui.lua().globals().get("good_saw").unwrap();
    assert_eq!(good_saw, Some(true), "a later callback must still run");
}

/// A one-shot handler that unregisters itself (`h:off(...)`) from inside
/// its own callback must not panic the host: `dispatch_event` has to
/// release its own borrow of the event router before the callback runs,
/// since `handle:off` needs a fresh `borrow_mut()` on that same router.
#[test]
fn a_callback_that_unregisters_itself_during_dispatch_does_not_panic() {
    let (ui, host) = new_ui();
    ui.lua()
        .load(
            r#"
            local h = ui.widget("switch", { id = "sw:oneshot", value = false })
            fired = 0
            h:on("SwitchToggled", function(event)
                fired = fired + 1
                h:off("SwitchToggled")
            end)
            "#,
        )
        .exec()
        .unwrap();

    // Must not panic -- this call returning at all is what this test is
    // checking.
    ui.dispatch_event(&quadraui::UiEvent::SwitchToggled {
        widget: WidgetId::new("sw:oneshot"),
        value: true,
    });
    ui.dispatch_event(&quadraui::UiEvent::SwitchToggled {
        widget: WidgetId::new("sw:oneshot"),
        value: true,
    });

    assert!(host.errors.borrow().is_empty());
    let fired: i64 = ui.lua().globals().get("fired").unwrap();
    assert_eq!(
        fired, 1,
        "the self-unregistering handler should run exactly once"
    );
}

/// A kind registered after a `LuaUi` already exists -- through
/// [`quadraui::register_widget_kind_with_schema`], the same path a binding
/// or scripting host uses to add its own kind at runtime -- is buildable
/// from Lua once [`quadraui_lua::LuaUi::refresh_schema`] has picked it up,
/// with no change to this crate naming it.
#[test]
fn a_kind_registered_after_the_runtime_is_built_becomes_buildable_once_refreshed() {
    fn decode(
        _kind: &str,
        value: Value,
    ) -> Result<Box<dyn quadraui::primitive::DynWidget>, serde_json::Error> {
        let bar: quadraui::ProgressBar = serde_json::from_value(value)?;
        Ok(Box::new(bar))
    }
    fn schema() -> Value {
        serde_json::json!({
            "type": "object",
            "required": ["id"],
            "properties": {"id": {"type": "string"}},
        })
    }

    let _registry = lock_kind_registry();
    let (ui, _host) = new_ui();

    // Not registered yet: unknown to a runtime built before `register_*`
    // ran.
    let err = ui
        .lua()
        .load(r#"ui.widget("lua_test_runtime_kind", { id = "late:1" })"#)
        .exec()
        .expect_err("a not-yet-registered kind must fail to build");
    assert!(err.to_string().contains("lua_test_runtime_kind"), "{err}");

    // Unregisters the runtime kind on drop, even if an assertion below
    // panics, so a failing test doesn't leak the registration into every
    // other test sharing this process.
    struct UnregisterOnDrop(&'static str);
    impl Drop for UnregisterOnDrop {
        fn drop(&mut self) {
            quadraui::unregister_widget_kind(self.0);
        }
    }
    quadraui::register_widget_kind_with_schema("lua_test_runtime_kind", decode, schema)
        .expect("registers a fresh runtime kind");
    let _guard = UnregisterOnDrop("lua_test_runtime_kind");

    ui.refresh_schema();
    call_ui_widget(
        ui.lua(),
        "lua_test_runtime_kind",
        &serde_json::json!({"id": "late:1"}),
    )
    .expect("the now-registered kind should build");
    let (kind, _) = ui
        .widget(WidgetId::new("late:1"))
        .expect("the widget should have been retained");
    assert_eq!(kind, "lua_test_runtime_kind");
}
