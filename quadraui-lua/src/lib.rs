//! A host-agnostic Lua 5.4 binding over the quadraui widget kind registry.
//!
//! A Rust host owns the event loop, the window and the placement
//! (`LuaUiHost`); this crate never runs a loop of its own. A Lua script
//! only builds descriptors (`ui.widget`/`ui.tree`, validated against the
//! derived wire schema -- [`quadraui_binding_core::wire::schema::wire_schema`])
//! and receives the registry's typed [`quadraui::UiEvent`]s through
//! per-widget callbacks ([`events`]). What the script builds is retained
//! keyed by [`quadraui::WidgetId`] ([`store::Store`]), so updating one
//! widget -- or one keyed row of a widget's own list/table -- produces a
//! patch sized by what changed, not by the whole tree.
//!
//! Every kind this crate can build comes from the registry
//! ([`quadraui_binding_core::widget_kinds::widget_leaf_kinds`]) and its
//! derived schema -- nothing here names a kind by hand, so a kind
//! registered later through
//! [`quadraui_binding_core::widget_kinds::register_widget_kind_with_schema`]
//! is covered the same way the static kinds are.
//!
//! ```lua
//! local switch = ui.widget("switch", { id = "sw:1", value = false })
//! switch:on("SwitchToggled", function(event)
//!     switch:set({ value = event.value })
//! end)
//! ```

pub mod events;
pub mod store;

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use mlua::{Function, Lua, LuaSerdeExt, Table, UserData, UserDataMethods, Value as LuaValue};
use quadraui::WidgetId;
use serde_json::{json, Map, Value};

pub use events::EventRouter;
pub use store::{Change, RowChange, Store, StoreError};

/// What this binding needs from the Rust application embedding it. The
/// host owns the event loop, the window and the placement; this crate
/// never runs a loop, opens a window or paints anything of its own.
pub trait LuaUiHost {
    /// Asks the host to repaint at its own next convenient point --
    /// something in the retained store changed since the last one.
    fn request_repaint(&self);
    /// Reports an error this binding caught on its own rather than
    /// raising back into whatever Lua call is in progress -- today, only
    /// an isolated event-callback failure (`events::dispatch`), which has
    /// no Lua call stack left to raise into by the time it's caught.
    fn report_error(&self, message: &str);
    /// Schedules `callback` to run again once the host's own loop next
    /// gets to it. The host decides how (a timer, an idle task, whatever
    /// it already runs) and when; this binding never drives one itself.
    fn schedule_callback(&self, callback: mlua::RegistryKey);
}

/// A schema validation failure, naming the kind and (when the error is
/// about one) the field. Everything in this crate that can fail a
/// Lua-provided descriptor against the derived wire schema returns this.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaError(pub String);

impl fmt::Display for SchemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SchemaError {}

/// Follows a `{"$ref": "#/$defs/..."}` indirection (what a derived kind or
/// field schema for a named Rust type is) down to the concrete schema
/// object underneath, the same resolution `jsonschema` itself does when
/// validating -- needed here only for the property-name introspection
/// [`SchemaCache::properties_of`] does directly in Rust, not for
/// validation itself (`jsonschema::validator_for` resolves `$ref` on its
/// own).
fn resolve_ref<'a>(doc: &'a Value, schema: &'a Value) -> &'a Value {
    match schema.get("$ref").and_then(Value::as_str) {
        Some(reference) => {
            let name = reference.trim_start_matches("#/$defs/");
            match doc.get("$defs").and_then(|defs| defs.get(name)) {
                Some(target) => resolve_ref(doc, target),
                None => schema,
            }
        }
        None => schema,
    }
}

/// Merges `fragment`'s own top-level keys onto a clone of `doc`, keeping
/// `doc`'s `$defs` -- so a schema fragment with an internal `$ref` to
/// `#/$defs/...` (a nested descriptor field, a style value, ...) resolves
/// the same way it does inside the full wire-schema document, without
/// re-deriving or copying `$defs` itself.
fn merged_schema(doc: &Value, fragment: &Value) -> Value {
    let mut merged = doc.clone();
    if let (Value::Object(target), Value::Object(fields)) = (&mut merged, fragment) {
        for (key, value) in fields {
            target.insert(key.clone(), value.clone());
        }
    }
    merged
}

/// The derived wire schema, plus one compiled [`jsonschema::Validator`]
/// per widget kind and per named schema root -- built once (and rebuilt
/// on [`LuaUi::refresh_schema`]), not once per `ui.widget`/`ui.tree` call.
struct SchemaCache {
    doc: Value,
    kinds: HashMap<String, jsonschema::Validator>,
    roots: HashMap<String, jsonschema::Validator>,
}

impl SchemaCache {
    fn build() -> Self {
        let doc = quadraui_binding_core::wire::schema::wire_schema();
        let mut kinds = HashMap::new();
        if let Some(kind_schemas) = doc.get("kinds").and_then(Value::as_object) {
            for (kind, schema) in kind_schemas {
                if let Ok(validator) = jsonschema::validator_for(&merged_schema(&doc, schema)) {
                    kinds.insert(kind.clone(), validator);
                }
            }
        }
        let mut roots = HashMap::new();
        if let Some(root_schemas) = doc.get("roots").and_then(Value::as_object) {
            for (root, reference) in root_schemas {
                let mut schema = doc.clone();
                if let Value::Object(target) = &mut schema {
                    target.insert("$ref".to_string(), reference["$ref"].clone());
                }
                if let Ok(validator) = jsonschema::validator_for(&schema) {
                    roots.insert(root.clone(), validator);
                }
            }
        }
        Self { doc, kinds, roots }
    }

    fn properties_of(&self, kind: &str) -> Option<&Map<String, Value>> {
        let schema = self.doc.get("kinds")?.get(kind)?;
        resolve_ref(&self.doc, schema)
            .get("properties")?
            .as_object()
    }

    /// Full validation for `ui.widget(kind, props)`: `kind` must be a
    /// known registry kind, `props` must carry no field outside its
    /// schema's own `properties`, and must satisfy the schema itself
    /// (every required field present, every field's value the right
    /// type).
    fn validate_object(&self, kind: &str, value: &Value) -> Result<(), SchemaError> {
        let validator = self
            .kinds
            .get(kind)
            .ok_or_else(|| SchemaError(format!("unknown widget kind \"{kind}\"")))?;
        if let (Some(props), Some(obj)) = (self.properties_of(kind), value.as_object()) {
            for key in obj.keys() {
                if !props.contains_key(key) {
                    return Err(SchemaError(format!(
                        "{kind}.{key}: unknown field for widget kind \"{kind}\""
                    )));
                }
            }
        }
        let errors: Vec<String> = validator
            .iter_errors(value)
            .map(|error| format!("{kind}{}: {error}", error.instance_path()))
            .collect();
        if errors.is_empty() {
            Ok(())
        } else {
            Err(SchemaError(errors.join("; ")))
        }
    }

    /// Partial validation for `handle:set(props)`: checks only the named
    /// fields against their own property schema (an unknown field name, or
    /// a value of the wrong type), without requiring the fields a patch
    /// doesn't mention to be present -- a patch is never the whole
    /// descriptor.
    fn validate_fields(&self, kind: &str, fields: &Map<String, Value>) -> Result<(), SchemaError> {
        let props = self
            .properties_of(kind)
            .ok_or_else(|| SchemaError(format!("unknown widget kind \"{kind}\"")))?;
        for (field, value) in fields {
            let Some(field_schema) = props.get(field) else {
                return Err(SchemaError(format!(
                    "{kind}.{field}: unknown field for widget kind \"{kind}\""
                )));
            };
            let schema = merged_schema(&self.doc, field_schema);
            let Ok(validator) = jsonschema::validator_for(&schema) else {
                continue;
            };
            let errors: Vec<String> = validator
                .iter_errors(value)
                .map(|error| format!("{kind}.{field}{}: {error}", error.instance_path()))
                .collect();
            if !errors.is_empty() {
                return Err(SchemaError(errors.join("; ")));
            }
        }
        Ok(())
    }

    fn validate_root(&self, root: &str, value: &Value) -> Result<(), SchemaError> {
        let validator = self
            .roots
            .get(root)
            .ok_or_else(|| SchemaError(format!("unknown schema root \"{root}\"")))?;
        let errors: Vec<String> = validator
            .iter_errors(value)
            .map(|error| format!("{root}{}: {error}", error.instance_path()))
            .collect();
        if errors.is_empty() {
            Ok(())
        } else {
            Err(SchemaError(errors.join("; ")))
        }
    }
}

/// Shared state every `ui.widget` handle and the top-level `ui` functions
/// hold an [`Rc`] to.
struct State {
    schema: RefCell<SchemaCache>,
    store: RefCell<Store>,
    events: RefCell<EventRouter>,
    /// Every [`Change`] a mutation (`ui.widget`, `handle:set`,
    /// `handle:update_row`/`insert_row`/`remove_row`) has produced since
    /// the host last called [`LuaUi::take_changes`] -- the host's only
    /// view of what to forward over its own wire, sized by what changed
    /// rather than by the widget's whole retained descriptor.
    changes: RefCell<Vec<(WidgetId, Change)>>,
    host: Rc<dyn LuaUiHost>,
}

/// Converts a Lua table into a `serde_json::Value` through `mlua`'s serde
/// bridge -- the sole decode medium between a Lua script and the JSON-
/// shaped wire schema this crate validates against.
fn table_to_json(lua: &Lua, table: Table) -> mlua::Result<Value> {
    lua.from_value(LuaValue::Table(table))
}

fn lua_value_to_json(lua: &Lua, value: LuaValue) -> mlua::Result<Value> {
    lua.from_value(value)
}

fn json_object(value: Value) -> mlua::Result<Map<String, Value>> {
    value
        .as_object()
        .cloned()
        .ok_or_else(|| mlua::Error::RuntimeError("expected a table of fields".to_string()))
}

/// The `id` a descriptor identifies itself by: its own top-level `"id"`
/// field, almost always -- but a composite kind can nest its identity
/// inside a field that is itself a descriptor (a `tree_table`'s `id`
/// lives on its wrapped `table`, not on `tree_table` itself), so a plain
/// object field is searched depth-first before giving up. Never descends
/// into an array: a row inside a list/table field may carry its own
/// `"id"` key (for this crate's own row-keying, see [`crate::store`]),
/// and that must never be mistaken for the widget's own id.
fn find_id(value: &Value) -> Option<&str> {
    if let Some(id) = value.get("id").and_then(Value::as_str) {
        return Some(id);
    }
    if let Value::Object(fields) = value {
        for nested in fields.values() {
            if let Some(id) = find_id(nested) {
                return Some(id);
            }
        }
    }
    None
}

fn widget_id_of(kind: &str, value: &Value) -> mlua::Result<WidgetId> {
    match find_id(value) {
        Some(id) => Ok(WidgetId::new(id)),
        None => Err(mlua::Error::RuntimeError(format!(
            "{kind}.id: a widget descriptor needs a string \"id\" field"
        ))),
    }
}

fn row_change_json(change: RowChange) -> Value {
    match change {
        RowChange::Inserted {
            field,
            key,
            index,
            row,
        } => {
            json!({"type": "row_inserted", "field": field, "key": key, "index": index, "row": row})
        }
        RowChange::Updated { field, key, row } => {
            json!({"type": "row_updated", "field": field, "key": key, "row": row})
        }
        RowChange::Removed { field, key } => {
            json!({"type": "row_removed", "field": field, "key": key})
        }
    }
}

/// A built widget: `ui.widget(kind, props)`'s return value, carrying no
/// state of its own besides its id and kind -- every mutation goes
/// straight through to the shared [`Store`]/[`EventRouter`].
struct WidgetHandle {
    id: WidgetId,
    kind: String,
    state: Rc<State>,
}

impl UserData for WidgetHandle {
    fn add_methods<'lua, M: UserDataMethods<'lua, Self>>(methods: &mut M) {
        methods.add_method("id", |_, this, ()| Ok(this.id.as_str().to_string()));
        methods.add_method("kind", |_, this, ()| Ok(this.kind.clone()));

        methods.add_method("set", |lua, this, props: Table| {
            let fields = json_object(table_to_json(lua, props)?)?;
            this.state
                .schema
                .borrow()
                .validate_fields(&this.kind, &fields)
                .map_err(|err| mlua::Error::RuntimeError(err.0))?;
            let changed = this
                .state
                .store
                .borrow_mut()
                .set_fields(this.id, fields)
                .map_err(|err| mlua::Error::RuntimeError(err.to_string()))?;
            this.state
                .changes
                .borrow_mut()
                .push((this.id, Change::FieldsChanged(changed.clone())));
            this.state.host.request_repaint();
            lua.to_value(&json!({"type": "fields_changed", "fields": Value::Object(changed)}))
        });

        methods.add_method(
            "update_row",
            |lua, this, (field, key, row): (String, LuaValue, Table)| {
                let key = lua_value_to_json(lua, key)?;
                let row = json_object(table_to_json(lua, row)?)?;
                let change = this
                    .state
                    .store
                    .borrow_mut()
                    .update_row(this.id, &field, key, row)
                    .map_err(|err| mlua::Error::RuntimeError(err.to_string()))?;
                this.state
                    .changes
                    .borrow_mut()
                    .push((this.id, Change::Row(change.clone())));
                this.state.host.request_repaint();
                lua.to_value(&row_change_json(change))
            },
        );

        methods.add_method("insert_row", |lua, this, (field, row): (String, Table)| {
            let row = json_object(table_to_json(lua, row)?)?;
            let change = this
                .state
                .store
                .borrow_mut()
                .insert_row(this.id, &field, row)
                .map_err(|err| mlua::Error::RuntimeError(err.to_string()))?;
            this.state
                .changes
                .borrow_mut()
                .push((this.id, Change::Row(change.clone())));
            this.state.host.request_repaint();
            lua.to_value(&row_change_json(change))
        });

        methods.add_method(
            "remove_row",
            |lua, this, (field, key): (String, LuaValue)| {
                let key = lua_value_to_json(lua, key)?;
                let change = this
                    .state
                    .store
                    .borrow_mut()
                    .remove_row(this.id, &field, key)
                    .map_err(|err| mlua::Error::RuntimeError(err.to_string()))?;
                this.state
                    .changes
                    .borrow_mut()
                    .push((this.id, Change::Row(change.clone())));
                this.state.host.request_repaint();
                lua.to_value(&row_change_json(change))
            },
        );

        methods.add_method("on", |lua, this, (kind, callback): (String, Function)| {
            this.state
                .events
                .borrow_mut()
                .on(lua, this.id, kind, callback)
        });

        methods.add_method("off", |lua, this, kind: String| {
            this.state.events.borrow_mut().off(lua, this.id, &kind)
        });
    }
}

/// Installs the `ui` global table (`ui.widget`, `ui.tree`) into `lua`,
/// closing over `state` so every builder call reaches the same schema
/// cache, store and event router a [`LuaUi`] was constructed with.
fn install(lua: &Lua, state: Rc<State>) -> mlua::Result<()> {
    let ui = lua.create_table()?;

    let widget_state = Rc::clone(&state);
    let widget_fn = lua.create_function(move |lua, (kind, props): (String, Option<Table>)| {
        let value = match props {
            Some(table) => table_to_json(lua, table)?,
            None => Value::Object(Map::new()),
        };
        widget_state
            .schema
            .borrow()
            .validate_object(&kind, &value)
            .map_err(|err| mlua::Error::RuntimeError(err.0))?;
        let id = widget_id_of(&kind, &value)?;
        let change = widget_state
            .store
            .borrow_mut()
            .upsert(id, kind.clone(), value);
        widget_state.changes.borrow_mut().push((id, change));
        widget_state.host.request_repaint();
        Ok(WidgetHandle {
            id,
            kind,
            state: Rc::clone(&widget_state),
        })
    })?;
    ui.set("widget", widget_fn)?;

    let tree_state = Rc::clone(&state);
    let tree_fn = lua.create_function(move |lua, node: Table| {
        let value = table_to_json(lua, node.clone())?;
        tree_state
            .schema
            .borrow()
            .validate_root("LayoutNode", &value)
            .map_err(|err| mlua::Error::RuntimeError(err.0))?;
        Ok(node)
    })?;
    ui.set("tree", tree_fn)?;

    lua.globals().set("ui", ui)?;
    Ok(())
}

/// The embeddable Lua runtime: one `mlua::Lua`, its `ui` global, the
/// retained [`Store`] every `ui.widget` handle mutates, and the
/// [`EventRouter`] [`Self::dispatch_event`] delivers through. The host
/// owns everything about *when* this runs -- loading a script, calling
/// into it, and dispatching an event into it are all synchronous calls
/// the host makes from its own loop.
pub struct LuaUi {
    lua: Lua,
    state: Rc<State>,
}

impl LuaUi {
    /// Builds a fresh `mlua::Lua::new()` runtime (the full `ALL_SAFE`
    /// standard library) with the `ui` global installed, backed by
    /// `host`. Equivalent to `Self::with_lua(Lua::new(), host)`.
    pub fn new(host: Rc<dyn LuaUiHost>) -> mlua::Result<Self> {
        Self::with_lua(Lua::new(), host)
    }

    /// Like [`Self::new`], but installs the `ui` global onto a
    /// caller-supplied `Lua` instead of building one with the default
    /// standard library. The caller owns everything about how `lua` was
    /// constructed -- a restricted `StdLib` subset, a hook already
    /// installed, a script already loaded into it -- this crate only ever
    /// adds its own `ui` global on top, the same thing [`Self::new`]
    /// itself does to a fresh `Lua::new()`.
    pub fn with_lua(lua: Lua, host: Rc<dyn LuaUiHost>) -> mlua::Result<Self> {
        let state = Rc::new(State {
            schema: RefCell::new(SchemaCache::build()),
            store: RefCell::new(Store::new()),
            events: RefCell::new(EventRouter::new()),
            changes: RefCell::new(Vec::new()),
            host,
        });
        install(&lua, Rc::clone(&state))?;
        Ok(Self { lua, state })
    }

    /// The underlying `mlua::Lua`, for the host to load and run its own
    /// scripts against -- this crate only ever adds the `ui` global, it
    /// never takes over loading or scheduling.
    pub fn lua(&self) -> &Lua {
        &self.lua
    }

    /// Rebuilds the schema cache from the registry's current kinds, so a
    /// kind registered (through
    /// [`quadraui_binding_core::widget_kinds::register_widget_kind_with_schema`])
    /// after this runtime was constructed becomes buildable from
    /// `ui.widget` without recreating the whole runtime.
    pub fn refresh_schema(&self) {
        *self.state.schema.borrow_mut() = SchemaCache::build();
    }

    /// The kind and current retained descriptor for `id`, if `ui.widget`
    /// has built one.
    pub fn widget(&self, id: WidgetId) -> Option<(String, Value)> {
        self.state
            .store
            .borrow()
            .get(id)
            .map(|(kind, value)| (kind.to_string(), value.clone()))
    }

    /// Delivers `event` to whatever Lua callback is registered for its
    /// widget id and kind (`handle:on`), if any. A callback that errors
    /// is caught and reported through [`LuaUiHost::report_error`]; it
    /// never unwinds into this call. A callback that itself calls
    /// `handle:on`/`handle:off` (registering or unregistering a handler
    /// from inside its own dispatch) is safe too: [`events::dispatch`]
    /// only ever holds the `events` borrow long enough to look up the
    /// callback, never while the callback itself runs.
    pub fn dispatch_event(&self, event: &quadraui::UiEvent) {
        events::dispatch(&self.lua, &self.state.events, &*self.state.host, event);
    }

    /// Drains every [`Change`] queued since the last call to this method --
    /// `ui.widget`'s own first build and every resend, and every widget
    /// handle's `set`/`update_row`/`insert_row`/`remove_row` -- in the
    /// order they happened, for the host to forward over its own wire.
    /// Draining clears the queue, so the host sees each change exactly
    /// once; a one-row update to a large table queues only that row's own
    /// [`RowChange`], never the rest of the array.
    pub fn take_changes(&self) -> Vec<(WidgetId, Change)> {
        std::mem::take(&mut self.state.changes.borrow_mut())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell as Cell;

    #[derive(Default)]
    struct RecordingHost {
        repaints: Cell<u32>,
        errors: Cell<Vec<String>>,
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

    fn ui_with(host: Rc<RecordingHost>) -> LuaUi {
        LuaUi::new(host).expect("LuaUi::new should install the ui global")
    }

    #[test]
    fn ui_widget_builds_a_minimal_switch_and_retains_it() {
        let host = Rc::new(RecordingHost::default());
        let ui = ui_with(Rc::clone(&host));
        ui.lua()
            .load(r#"ui.widget("switch", { id = "sw:1", value = false })"#)
            .exec()
            .expect("a valid switch descriptor should build");

        let (kind, value) = ui.widget(WidgetId::new("sw:1")).expect("widget was built");
        assert_eq!(kind, "switch");
        assert_eq!(value["value"], json!(false));
        assert!(*host.repaints.borrow() >= 1);
    }

    #[test]
    fn an_unknown_kind_names_itself_in_the_error() {
        let host = Rc::new(RecordingHost::default());
        let ui = ui_with(host);
        let err = ui
            .lua()
            .load(r#"ui.widget("not_a_real_kind", { id = "x" })"#)
            .exec()
            .unwrap_err();
        assert!(err.to_string().contains("not_a_real_kind"), "{err}");
    }

    #[test]
    fn an_unknown_prop_names_the_field() {
        let host = Rc::new(RecordingHost::default());
        let ui = ui_with(host);
        let err = ui
            .lua()
            .load(r#"ui.widget("switch", { id = "sw:1", valeu = true })"#)
            .exec()
            .unwrap_err();
        assert!(err.to_string().contains("valeu"), "{err}");
    }

    #[test]
    fn a_wrong_type_names_the_field() {
        let host = Rc::new(RecordingHost::default());
        let ui = ui_with(host);
        let err = ui
            .lua()
            .load(r#"ui.widget("switch", { id = "sw:1", value = "not-a-bool" })"#)
            .exec()
            .unwrap_err();
        assert!(err.to_string().contains("value"), "{err}");
    }

    #[test]
    fn handle_set_patches_and_reports_the_changed_fields_only() {
        let host = Rc::new(RecordingHost::default());
        let ui = ui_with(host);
        ui.lua()
            .load(
                r#"
                local h = ui.widget("slider", { id = "sl:1", value = 0.0, min = 0.0, max = 10.0 })
                last_change = h:set({ value = 5.0 })
                "#,
            )
            .exec()
            .expect("build then set should both succeed");

        let (_, value) = ui.widget(WidgetId::new("sl:1")).unwrap();
        assert_eq!(value["value"], json!(5.0));

        let change: mlua::Table = ui.lua().globals().get("last_change").unwrap();
        let fields: mlua::Table = change.get("fields").unwrap();
        assert_eq!(fields.get::<_, f64>("value").unwrap(), 5.0);
        // The patch names only what changed, not the untouched siblings.
        assert!(fields.get::<_, Option<f64>>("min").unwrap().is_none());
    }

    #[test]
    fn a_keyed_row_update_on_a_5000_row_table_is_an_o1_sized_patch() {
        let host = Rc::new(RecordingHost::default());
        let ui = ui_with(host);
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
        assert_eq!(change.get::<_, String>("key").unwrap(), "row-2500");
        let row: mlua::Table = change.get("row").unwrap();
        assert_eq!(row.get::<_, String>("text").unwrap(), "Updated");
        // The patch is exactly the one row -- not the other 4,999.
        assert_eq!(row.pairs::<String, mlua::Value>().count(), 3);

        let (_, value) = ui.widget(WidgetId::new("ml:big")).unwrap();
        let rows = value["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 5000);
        assert_eq!(rows[2499]["text"], json!("Updated"));

        // The queue the host actually reads (`take_changes`) carries the
        // same O(1)-sized patch, not a copy of the whole table: this is
        // what reaches the host, not just what `update_row` returned to
        // the calling script.
        let changes = ui.take_changes();
        let (changed_id, row_change) = changes
            .last()
            .expect("the update_row call above should have queued a change");
        assert_eq!(*changed_id, WidgetId::new("ml:big"));
        match row_change {
            Change::Row(RowChange::Updated { field, key, row }) => {
                assert_eq!(field, "rows");
                assert_eq!(key, &json!("row-2500"));
                assert_eq!(
                    row.as_object().unwrap().len(),
                    3,
                    "the queued patch must carry only the one row, not the table"
                );
            }
            other => panic!("expected a RowChange::Updated patch in the queue, got {other:?}"),
        }
    }

    #[test]
    fn take_changes_drains_every_mutation_path_in_order() {
        let host = Rc::new(RecordingHost::default());
        let ui = ui_with(host);
        ui.lua()
            .load(
                r#"
                local h = ui.widget("slider", { id = "sl:q", value = 0.0, min = 0.0, max = 10.0 })
                h:set({ value = 1.0 })
                "#,
            )
            .exec()
            .expect("build then set should both succeed");

        let changes = ui.take_changes();
        assert_eq!(
            changes.len(),
            2,
            "one Created, one FieldsChanged: {changes:?}"
        );
        assert!(matches!(changes[0].1, Change::Created { .. }));
        assert!(matches!(changes[1].1, Change::FieldsChanged(_)));

        // Draining clears the queue -- a second call with no new mutation
        // sees nothing.
        assert!(ui.take_changes().is_empty());
    }

    #[test]
    fn a_registered_callback_error_is_isolated_and_reported() {
        let host = Rc::new(RecordingHost::default());
        let ui = ui_with(Rc::clone(&host));
        ui.lua()
            .load(
                r#"
                local h = ui.widget("switch", { id = "sw:err", value = false })
                h:on("SwitchToggled", function(event) error("boom") end)
                "#,
            )
            .exec()
            .unwrap();

        ui.dispatch_event(&quadraui::UiEvent::SwitchToggled {
            widget: WidgetId::new("sw:err"),
            value: true,
        });

        let errors = host.errors.borrow();
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("boom"), "{errors:?}");
    }

    /// A one-shot handler that unregisters itself (`h:off(...)`) from
    /// inside its own callback must not panic the host: `handle:off` needs
    /// `events.borrow_mut()`, and `dispatch_event` must have already
    /// released its own borrow before the callback runs.
    #[test]
    fn a_callback_calling_off_on_itself_during_dispatch_does_not_panic() {
        let host = Rc::new(RecordingHost::default());
        let ui = ui_with(Rc::clone(&host));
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

        // Must not panic -- this call returning at all is what this test
        // is checking.
        ui.dispatch_event(&quadraui::UiEvent::SwitchToggled {
            widget: WidgetId::new("sw:oneshot"),
            value: true,
        });
        // The handler unregistered itself, so a second event is a no-op.
        ui.dispatch_event(&quadraui::UiEvent::SwitchToggled {
            widget: WidgetId::new("sw:oneshot"),
            value: true,
        });

        assert!(host.errors.borrow().is_empty());
        let fired: i64 = ui.lua().globals().get("fired").unwrap();
        assert_eq!(fired, 1, "the handler should have run exactly once");
    }

    /// A callback that builds a *new* widget and registers a handler on it
    /// (`:on`) from inside its own dispatch must not panic either -- the
    /// same `events.borrow_mut()` reentrancy, through a different method.
    #[test]
    fn a_callback_registering_a_new_handler_during_dispatch_does_not_panic() {
        let host = Rc::new(RecordingHost::default());
        let ui = ui_with(Rc::clone(&host));
        ui.lua()
            .load(
                r#"
                local h = ui.widget("switch", { id = "sw:spawner", value = false })
                spawned_saw = nil
                h:on("SwitchToggled", function(event)
                    local spawned = ui.widget("switch", { id = "sw:spawned", value = false })
                    spawned:on("SwitchToggled", function(inner) spawned_saw = inner.value end)
                end)
                "#,
            )
            .exec()
            .unwrap();

        ui.dispatch_event(&quadraui::UiEvent::SwitchToggled {
            widget: WidgetId::new("sw:spawner"),
            value: true,
        });
        assert!(host.errors.borrow().is_empty());

        ui.dispatch_event(&quadraui::UiEvent::SwitchToggled {
            widget: WidgetId::new("sw:spawned"),
            value: true,
        });
        assert!(host.errors.borrow().is_empty());

        let spawned_saw: Option<bool> = ui.lua().globals().get("spawned_saw").unwrap();
        assert_eq!(
            spawned_saw,
            Some(true),
            "the handler registered inside the first callback should have run"
        );
    }
}
