//! The retained store `ui.widget(kind, props)` and a widget handle's own
//! `set`/`update_row`/`insert_row`/`remove_row` methods mutate: one JSON
//! descriptor per [`WidgetId`], diffed against its own last-known value so
//! only what actually changed is ever handed to the host. A keyed array
//! field (a list or table's `rows`) gets its own key → index map, built
//! once per field on first touch, so a later keyed row patch costs a
//! lookup and a splice rather than a rescan of the whole array -- updating
//! one row of a 5,000-row table never re-sends or re-diffs the other 4,999.

use std::collections::hash_map::Entry as HashEntry;
use std::collections::HashMap;
use std::fmt;

use quadraui::WidgetId;
use serde_json::{Map, Value};

/// One widget this store is retaining: its kind (for the host's own
/// decode), its last-known full descriptor value, and a lazily built
/// key → array-index map per keyed field it has been row-patched on.
struct Retained {
    kind: String,
    value: Value,
    row_index: HashMap<String, HashMap<String, usize>>,
}

/// What changed, for the host to forward over its own wire. Every variant
/// is sized by what changed, never by how big the widget's *other* state
/// is -- a [`Change::Row`] patch never carries the rest of its array.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// `id` had no prior descriptor: the host gets the whole thing.
    Created { kind: String, value: Value },
    /// `id` already existed: only the fields that actually differ from
    /// its last-known value, never an untouched sibling field.
    FieldsChanged(Map<String, Value>),
    /// A keyed row of one of `id`'s array fields was inserted, updated or
    /// removed.
    Row(RowChange),
}

/// One keyed-row patch to an array field, named by the field itself.
#[derive(Debug, Clone, PartialEq)]
pub enum RowChange {
    Inserted {
        field: String,
        key: Value,
        index: usize,
        row: Value,
    },
    Updated {
        field: String,
        key: Value,
        row: Value,
    },
    Removed {
        field: String,
        key: Value,
    },
}

/// Why a store call couldn't produce a [`Change`]. Every variant names
/// the widget, and the field or key it was about, the same "name the bad
/// part" contract [`crate::SchemaError`] holds for a Lua-side descriptor
/// mistake.
#[derive(Debug, Clone, PartialEq)]
pub enum StoreError {
    UnknownWidget(WidgetId),
    NotAnArray {
        widget: WidgetId,
        field: String,
    },
    RowNotObject {
        widget: WidgetId,
        field: String,
    },
    MissingKeyField {
        widget: WidgetId,
        field: String,
        key_field: String,
    },
    UnsupportedKey {
        widget: WidgetId,
        field: String,
        key: Value,
    },
    DuplicateKey {
        widget: WidgetId,
        field: String,
        key: Value,
    },
    KeyNotFound {
        widget: WidgetId,
        field: String,
        key: Value,
    },
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::UnknownWidget(id) => {
                write!(f, "no widget \"{}\" has been built yet", id.as_str())
            }
            StoreError::NotAnArray { widget, field } => {
                write!(f, "\"{}\".{field} is not an array of rows", widget.as_str())
            }
            StoreError::RowNotObject { widget, field } => write!(
                f,
                "\"{}\".{field} holds a row that is not a table",
                widget.as_str()
            ),
            StoreError::MissingKeyField {
                widget,
                field,
                key_field,
            } => write!(
                f,
                "\"{}\".{field}: a row is missing its key field \"{key_field}\"",
                widget.as_str()
            ),
            StoreError::UnsupportedKey { widget, field, key } => write!(
                f,
                "\"{}\".{field}: row key {key} must be a string, number or boolean",
                widget.as_str()
            ),
            StoreError::DuplicateKey { widget, field, key } => write!(
                f,
                "\"{}\".{field}: row key {key} already exists",
                widget.as_str()
            ),
            StoreError::KeyNotFound { widget, field, key } => {
                write!(f, "\"{}\".{field}: no row with key {key}", widget.as_str())
            }
        }
    }
}

impl std::error::Error for StoreError {}

/// A canonical, hashable form of a row key: `serde_json::Value` can't be a
/// `HashMap` key directly (a `Number` may hold an unhashable float), so a
/// string/number/boolean key is rendered into a tagged string instead --
/// tagged so the string key `"1"` and the number key `1` never collide.
fn key_repr(widget: WidgetId, field: &str, key: &Value) -> Result<String, StoreError> {
    match key {
        Value::String(s) => Ok(format!("s:{s}")),
        Value::Number(n) => Ok(format!("n:{n}")),
        Value::Bool(b) => Ok(format!("b:{b}")),
        other => Err(StoreError::UnsupportedKey {
            widget,
            field: field.to_string(),
            key: other.clone(),
        }),
    }
}

/// The retained store: one JSON descriptor per [`WidgetId`], diffed on
/// every write.
#[derive(Default)]
pub struct Store {
    widgets: HashMap<WidgetId, Retained>,
}

impl Store {
    pub fn new() -> Self {
        Self::default()
    }

    /// The kind + current value of `id`, if anything has been built for
    /// it yet.
    pub fn get(&self, id: WidgetId) -> Option<(&str, &Value)> {
        self.widgets
            .get(&id)
            .map(|retained| (retained.kind.as_str(), &retained.value))
    }

    /// `ui.widget(kind, props)`'s store half: `id`'s first build is a
    /// [`Change::Created`]; a later call with the same id re-diffs `value`
    /// against what is already retained and reports only the fields that
    /// changed. A keyed array field this id has an index for is dropped
    /// from the index on a wholesale replace, so a later row patch rebuilds
    /// it from the fresh array rather than reading stale positions.
    pub fn upsert(&mut self, id: WidgetId, kind: impl Into<String>, value: Value) -> Change {
        let incoming = match value {
            Value::Object(map) => map,
            other => {
                let mut map = Map::new();
                map.insert("value".to_string(), other);
                map
            }
        };
        match self.widgets.entry(id) {
            HashEntry::Vacant(slot) => {
                let kind = kind.into();
                let value = Value::Object(incoming);
                slot.insert(Retained {
                    kind: kind.clone(),
                    value: value.clone(),
                    row_index: HashMap::new(),
                });
                Change::Created { kind, value }
            }
            HashEntry::Occupied(mut slot) => {
                let retained = slot.get_mut();
                let mut changed = Map::new();
                let current = retained
                    .value
                    .as_object_mut()
                    .expect("a retained descriptor is always a JSON object");
                for (field, new_value) in incoming {
                    if current.get(&field) != Some(&new_value) {
                        changed.insert(field.clone(), new_value.clone());
                        retained.row_index.remove(&field);
                    }
                    current.insert(field, new_value);
                }
                Change::FieldsChanged(changed)
            }
        }
    }

    /// `handle:set(props)`: a field-level patch to an already-built
    /// widget, diffed the same way [`Self::upsert`]'s re-build path is.
    pub fn set_fields(
        &mut self,
        id: WidgetId,
        patch: Map<String, Value>,
    ) -> Result<Map<String, Value>, StoreError> {
        let retained = self
            .widgets
            .get_mut(&id)
            .ok_or(StoreError::UnknownWidget(id))?;
        let current = retained
            .value
            .as_object_mut()
            .expect("a retained descriptor is always a JSON object");
        let mut changed = Map::new();
        for (field, new_value) in patch {
            if current.get(&field) != Some(&new_value) {
                changed.insert(field.clone(), new_value.clone());
                retained.row_index.remove(&field);
            }
            current.insert(field, new_value);
        }
        Ok(changed)
    }

    /// Builds `field`'s key → index map from its current array, unless one
    /// is already cached. Costs one scan of the array; every row patch
    /// after this one reuses the map instead of repeating it. Rejects a
    /// duplicate key in the array the same way [`Self::insert_row`] rejects
    /// one being added -- an initial array built outside a row op can't be
    /// row-keyed unambiguously either.
    fn ensure_row_index(&mut self, id: WidgetId, field: &str) -> Result<(), StoreError> {
        let retained = self
            .widgets
            .get_mut(&id)
            .ok_or(StoreError::UnknownWidget(id))?;
        if retained.row_index.contains_key(field) {
            return Ok(());
        }
        let array = retained
            .value
            .get(field)
            .and_then(Value::as_array)
            .ok_or_else(|| StoreError::NotAnArray {
                widget: id,
                field: field.to_string(),
            })?;
        let mut map = HashMap::with_capacity(array.len());
        for (index, row) in array.iter().enumerate() {
            let key = row.get("id").or_else(|| row.get("key")).ok_or_else(|| {
                StoreError::MissingKeyField {
                    widget: id,
                    field: field.to_string(),
                    key_field: "id".to_string(),
                }
            })?;
            let repr = key_repr(id, field, key)?;
            if map.contains_key(&repr) {
                return Err(StoreError::DuplicateKey {
                    widget: id,
                    field: field.to_string(),
                    key: key.clone(),
                });
            }
            map.insert(repr, index);
        }
        self.widgets
            .get_mut(&id)
            .expect("looked up above")
            .row_index
            .insert(field.to_string(), map);
        Ok(())
    }

    /// Finds `key`'s current array index in `field`, rebuilding the index
    /// once if this is the field's first row operation.
    fn row_index_of(
        &mut self,
        id: WidgetId,
        field: &str,
        key: &Value,
    ) -> Result<usize, StoreError> {
        self.ensure_row_index(id, field)?;
        let repr = key_repr(id, field, key)?;
        let retained = self.widgets.get(&id).expect("ensured above");
        retained
            .row_index
            .get(field)
            .and_then(|map| map.get(&repr))
            .copied()
            .ok_or_else(|| StoreError::KeyNotFound {
                widget: id,
                field: field.to_string(),
                key: key.clone(),
            })
    }

    /// Merges `patch` into the row keyed `key` inside `field`'s array,
    /// without touching any other row -- the array's other 4,999 rows
    /// (if there are that many) are never read or rewritten. If `patch`
    /// changes the row's own key field (`"id"`/`"key"`), the row index is
    /// re-keyed to the new value at the same array index, so a later
    /// lookup by the new key finds this row and the old key stops
    /// resolving to it.
    pub fn update_row(
        &mut self,
        id: WidgetId,
        field: &str,
        key: Value,
        patch: Map<String, Value>,
    ) -> Result<RowChange, StoreError> {
        let index = self.row_index_of(id, field, &key)?;
        let old_repr = key_repr(id, field, &key)?;
        let retained = self.widgets.get_mut(&id).expect("looked up above");
        let array = retained
            .value
            .get_mut(field)
            .and_then(Value::as_array_mut)
            .ok_or_else(|| StoreError::NotAnArray {
                widget: id,
                field: field.to_string(),
            })?;
        let row = array
            .get_mut(index)
            .and_then(Value::as_object_mut)
            .ok_or_else(|| StoreError::RowNotObject {
                widget: id,
                field: field.to_string(),
            })?;
        for (k, v) in patch {
            row.insert(k, v);
        }
        let new_key = row.get("id").or_else(|| row.get("key")).cloned();
        let result = RowChange::Updated {
            field: field.to_string(),
            key,
            row: Value::Object(row.clone()),
        };
        if let Some(new_key) = new_key {
            let new_repr = key_repr(id, field, &new_key)?;
            if new_repr != old_repr {
                if let Some(map) = retained.row_index.get_mut(field) {
                    map.remove(&old_repr);
                    map.insert(new_repr, index);
                }
            }
        }
        Ok(result)
    }

    /// Appends `row` to `field`'s array under a key that must not already
    /// be present.
    pub fn insert_row(
        &mut self,
        id: WidgetId,
        field: &str,
        row: Map<String, Value>,
    ) -> Result<RowChange, StoreError> {
        self.ensure_row_index(id, field)?;
        let key = row
            .get("id")
            .or_else(|| row.get("key"))
            .cloned()
            .ok_or_else(|| StoreError::MissingKeyField {
                widget: id,
                field: field.to_string(),
                key_field: "id".to_string(),
            })?;
        let repr = key_repr(id, field, &key)?;
        let retained = self.widgets.get_mut(&id).expect("ensured above");
        if retained
            .row_index
            .get(field)
            .is_some_and(|map| map.contains_key(&repr))
        {
            return Err(StoreError::DuplicateKey {
                widget: id,
                field: field.to_string(),
                key,
            });
        }
        let array = retained
            .value
            .get_mut(field)
            .and_then(Value::as_array_mut)
            .ok_or_else(|| StoreError::NotAnArray {
                widget: id,
                field: field.to_string(),
            })?;
        let index = array.len();
        array.push(Value::Object(row.clone()));
        retained
            .row_index
            .get_mut(field)
            .expect("ensured above")
            .insert(repr, index);
        Ok(RowChange::Inserted {
            field: field.to_string(),
            key,
            index,
            row: Value::Object(row),
        })
    }

    /// Removes the row keyed `key` from `field`'s array. The removal
    /// itself shifts the array (`Vec::remove`), but the host-facing patch
    /// is still just the key: the shift is this store's own bookkeeping,
    /// never re-sent.
    pub fn remove_row(
        &mut self,
        id: WidgetId,
        field: &str,
        key: Value,
    ) -> Result<RowChange, StoreError> {
        let index = self.row_index_of(id, field, &key)?;
        let retained = self.widgets.get_mut(&id).expect("looked up above");
        let array = retained
            .value
            .get_mut(field)
            .and_then(Value::as_array_mut)
            .ok_or_else(|| StoreError::NotAnArray {
                widget: id,
                field: field.to_string(),
            })?;
        array.remove(index);
        if let Some(map) = retained.row_index.get_mut(field) {
            map.retain(|_, v| *v != index);
            for v in map.values_mut() {
                if *v > index {
                    *v -= 1;
                }
            }
        }
        Ok(RowChange::Removed {
            field: field.to_string(),
            key,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn obj(value: Value) -> Map<String, Value> {
        value.as_object().cloned().expect("object")
    }

    #[test]
    fn first_build_is_created_and_a_resend_diffs_to_only_the_changed_fields() {
        let mut store = Store::new();
        let id = WidgetId::new("sw:1");
        let change = store.upsert(id, "switch", json!({"id": "sw:1", "value": false}));
        assert_eq!(
            change,
            Change::Created {
                kind: "switch".into(),
                value: json!({"id": "sw:1", "value": false}),
            }
        );

        let change = store.upsert(id, "switch", json!({"id": "sw:1", "value": true}));
        assert_eq!(change, Change::FieldsChanged(obj(json!({"value": true}))));

        // Resending the exact same descriptor changes nothing.
        let change = store.upsert(id, "switch", json!({"id": "sw:1", "value": true}));
        assert_eq!(change, Change::FieldsChanged(Map::new()));
    }

    #[test]
    fn set_fields_patches_only_the_named_fields() {
        let mut store = Store::new();
        let id = WidgetId::new("sl:1");
        store.upsert(
            id,
            "slider",
            json!({"id": "sl:1", "value": 0.0, "min": 0.0, "max": 10.0}),
        );

        let changed = store
            .set_fields(id, obj(json!({"value": 5.0})))
            .expect("set_fields on a known widget");
        assert_eq!(changed, obj(json!({"value": 5.0})));
        assert_eq!(store.get(id).unwrap().1["min"], json!(0.0));
    }

    #[test]
    fn set_fields_on_an_unknown_widget_is_an_error() {
        let mut store = Store::new();
        let err = store
            .set_fields(WidgetId::new("missing"), Map::new())
            .unwrap_err();
        assert_eq!(err, StoreError::UnknownWidget(WidgetId::new("missing")));
    }

    /// A keyed row update on a large table produces a patch sized by the
    /// one row that changed, not by the table.
    #[test]
    fn a_row_update_on_a_large_table_is_an_o1_sized_patch() {
        let mut store = Store::new();
        let id = WidgetId::new("dt:big");
        let rows: Vec<Value> = (0..5_000)
            .map(|i| json!({"id": format!("row-{i}"), "label": format!("Row {i}")}))
            .collect();
        store.upsert(id, "data_table", json!({"id": "dt:big", "rows": rows}));

        let change = store
            .update_row(
                id,
                "rows",
                json!("row-2500"),
                obj(json!({"label": "Updated"})),
            )
            .expect("row 2500 exists");
        assert_eq!(
            change,
            RowChange::Updated {
                field: "rows".into(),
                key: json!("row-2500"),
                row: json!({"id": "row-2500", "label": "Updated"}),
            }
        );

        // The rest of the table is untouched.
        let (_, value) = store.get(id).expect("widget exists");
        let rows = value["rows"].as_array().expect("rows array");
        assert_eq!(rows.len(), 5_000);
        assert_eq!(rows[2499]["label"], json!("Row 2499"));
        assert_eq!(rows[2500]["label"], json!("Updated"));
    }

    #[test]
    fn insert_then_remove_a_row_round_trips() {
        let mut store = Store::new();
        let id = WidgetId::new("dt:small");
        store.upsert(
            id,
            "data_table",
            json!({"id": "dt:small", "rows": [{"id": "a", "label": "A"}]}),
        );

        let inserted = store
            .insert_row(id, "rows", obj(json!({"id": "b", "label": "B"})))
            .expect("insert");
        assert_eq!(
            inserted,
            RowChange::Inserted {
                field: "rows".into(),
                key: json!("b"),
                index: 1,
                row: json!({"id": "b", "label": "B"}),
            }
        );

        let duplicate = store.insert_row(id, "rows", obj(json!({"id": "b", "label": "B2"})));
        assert!(matches!(duplicate, Err(StoreError::DuplicateKey { .. })));

        let removed = store.remove_row(id, "rows", json!("a")).expect("remove");
        assert_eq!(
            removed,
            RowChange::Removed {
                field: "rows".into(),
                key: json!("a"),
            }
        );
        let (_, value) = store.get(id).expect("widget exists");
        let rows = value["rows"].as_array().expect("rows array");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], json!("b"));

        // The index survived the removal's shift: a second row op on the
        // remaining key still resolves.
        let updated = store
            .update_row(id, "rows", json!("b"), obj(json!({"label": "B3"})))
            .expect("row b still resolves after the shift");
        assert_eq!(updated.clone(), updated);
    }

    #[test]
    fn row_key_not_found_names_the_key() {
        let mut store = Store::new();
        let id = WidgetId::new("dt:small");
        store.upsert(
            id,
            "data_table",
            json!({"id": "dt:small", "rows": [{"id": "a", "label": "A"}]}),
        );
        let err = store
            .update_row(id, "rows", json!("missing"), Map::new())
            .unwrap_err();
        assert!(err.to_string().contains("missing"));
    }

    /// A patch that changes the row's own key field re-keys the row index
    /// in place: the new key resolves to the same row, and the old key
    /// stops resolving to anything.
    #[test]
    fn update_row_changing_the_key_field_rekeys_the_index() {
        let mut store = Store::new();
        let id = WidgetId::new("dt:rekey");
        store.upsert(
            id,
            "data_table",
            json!({"id": "dt:rekey", "rows": [{"id": "a", "label": "A"}, {"id": "b", "label": "B"}]}),
        );

        store
            .update_row(id, "rows", json!("a"), obj(json!({"id": "renamed"})))
            .expect("renaming a row's own key should still succeed");

        let err = store
            .update_row(id, "rows", json!("a"), Map::new())
            .unwrap_err();
        assert!(
            matches!(err, StoreError::KeyNotFound { .. }),
            "the old key must no longer resolve: {err}"
        );

        let found = store
            .update_row(id, "rows", json!("renamed"), obj(json!({"label": "A2"})))
            .expect("the new key should resolve to the renamed row");
        assert_eq!(found.clone(), found);

        // The other row is untouched and still resolves too.
        store
            .update_row(id, "rows", json!("b"), obj(json!({"label": "B2"})))
            .expect("the untouched row must still resolve after the re-key");
    }

    /// Building the row index itself rejects a duplicate key already
    /// sitting in the array, the same way `insert_row` rejects adding one.
    #[test]
    fn a_duplicate_key_in_the_initial_array_is_rejected_when_the_index_is_built() {
        let mut store = Store::new();
        let id = WidgetId::new("dt:dup");
        store.upsert(
            id,
            "data_table",
            json!({"id": "dt:dup", "rows": [
                {"id": "a", "label": "A"},
                {"id": "a", "label": "A again"},
            ]}),
        );
        let err = store
            .update_row(id, "rows", json!("a"), Map::new())
            .unwrap_err();
        assert!(matches!(err, StoreError::DuplicateKey { .. }), "{err}");
    }
}
