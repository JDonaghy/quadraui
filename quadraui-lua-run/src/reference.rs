//! `--api-reference`/`--lua-stubs`: a compact reference for a script
//! author, and a LuaLS `---@class` stub file for editor completion --
//! both generated straight from
//! [`quadraui_binding_core::wire::schema::wire_schema`] (the same derived
//! schema `quadraui-lua` validates every `ui.widget` call against) and
//! [`quadraui_binding_core::widget_kinds::WIDGET_KINDS`]. Neither function
//! names a kind by hand: a kind registered later through
//! `register_widget_kind_with_schema` is picked up here the same way the
//! static kinds are, the next time either is generated.
//!
//! Both are capped in practice (not enforced here, but see
//! `reference_and_stubs_fit_in_an_agent_prompt` in `tests/run_script.rs`)
//! at well under 20 KB: one or two terse lines per kind, no doc-comment
//! prose carried through from the Rust source.

use serde_json::Value;

/// Follows a `{"$ref": "#/$defs/..."}` indirection down to the concrete
/// schema object underneath -- the same resolution `quadraui-lua`'s own
/// `SchemaCache::properties_of` needs, done here independently since this
/// binary reads the schema document directly rather than through that
/// crate's (private) cache.
fn resolve<'a>(doc: &'a Value, schema: &'a Value) -> &'a Value {
    match schema.get("$ref").and_then(Value::as_str) {
        Some(reference) => {
            let name = reference.trim_start_matches("#/$defs/");
            match doc.get("$defs").and_then(|defs| defs.get(name)) {
                Some(target) => resolve(doc, target),
                None => schema,
            }
        }
        None => schema,
    }
}

/// The first line of a Rust doc comment turned JSON Schema
/// `"description"` -- everything after that first line is prose (code
/// examples, cross-references) this reference has no room for.
fn first_line(description: &str) -> &str {
    description
        .lines()
        .next()
        .unwrap_or("")
        .trim_end_matches('.')
        .trim()
}

/// A short, Lua-reader-facing type label for one field's schema:
/// `"enum(a|b|c)"` when it's a closed set of string literals, `"union"`
/// for an untagged `oneOf`/`anyOf`, else the JSON Schema `"type"` itself
/// (`"string"`, `"bool"`, `"number"`, `"array"`, `"object"`), or `"any"`
/// when none of those resolve.
fn type_label(doc: &Value, schema: &Value) -> String {
    let schema = resolve(doc, schema);
    if let Some(values) = schema.get("enum").and_then(Value::as_array) {
        let names: Vec<&str> = values.iter().filter_map(Value::as_str).collect();
        if !names.is_empty() {
            return format!("enum({})", names.join("|"));
        }
    }
    if schema.get("oneOf").is_some() || schema.get("anyOf").is_some() {
        return "union".to_string();
    }
    match schema.get("type").and_then(Value::as_str) {
        Some("boolean") => "bool".to_string(),
        Some("integer") | Some("number") => "number".to_string(),
        Some(other) => other.to_string(),
        None => "any".to_string(),
    }
}

/// One widget kind's name, one-line summary, and `(field, type, required)`
/// triples -- sorted by field name, the same deterministic order both
/// `api_reference` and `lua_stubs` render in.
struct KindDoc {
    name: String,
    summary: String,
    fields: Vec<(String, String, bool)>,
}

fn kind_docs(doc: &Value) -> Vec<KindDoc> {
    let Some(kinds) = doc.get("kinds").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut names: Vec<&String> = kinds.keys().collect();
    names.sort();
    names
        .into_iter()
        .map(|name| {
            let resolved = resolve(doc, &kinds[name]);
            let summary = resolved
                .get("description")
                .and_then(Value::as_str)
                .map(first_line)
                .unwrap_or("")
                .to_string();
            let required: Vec<&str> = resolved
                .get("required")
                .and_then(Value::as_array)
                .map(|values| values.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            let mut fields = Vec::new();
            if let Some(props) = resolved.get("properties").and_then(Value::as_object) {
                let mut field_names: Vec<&String> = props.keys().collect();
                field_names.sort();
                for field in field_names {
                    let type_str = type_label(doc, &props[field]);
                    fields.push((field.clone(), type_str, required.contains(&field.as_str())));
                }
            }
            KindDoc {
                name: name.clone(),
                summary,
                fields,
            }
        })
        .collect()
}

/// Every [`quadraui::UiEvent`] tag an event root's `oneOf` carries --
/// what `handle:on(kind, fn)`'s own `kind` argument names, read generically
/// off `required[0]` of each `oneOf` branch rather than naming a variant
/// by hand (every branch is `{"required": ["<VariantName>"], ...}` --
/// serde's default external-tag shape for a one-field struct/tuple
/// variant, which is exactly what every [`quadraui::UiEvent`] variant is).
fn event_kinds(doc: &Value) -> Vec<String> {
    let Some(ui_event) = doc.get("roots").and_then(|roots| roots.get("UiEvent")) else {
        return Vec::new();
    };
    let resolved = resolve(doc, ui_event);
    let mut out: Vec<String> = resolved
        .get("oneOf")
        .and_then(Value::as_array)
        .map(|variants| {
            variants
                .iter()
                .filter_map(|variant| {
                    variant
                        .get("required")
                        .and_then(Value::as_array)
                        .and_then(|required| required.first())
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

/// `quadra-lua --api-reference`'s output: the `app`/`ui`/widget-handle
/// surface by hand (this binary's own contract, which no registry
/// describes), then every widget kind's fields and every event kind,
/// both generated from the registry.
pub fn api_reference() -> String {
    let doc = quadraui_binding_core::wire::schema::wire_schema();
    let mut out = String::new();
    out.push_str("quadra-lua API reference (generated from the quadraui widget kind registry)\n\n");
    out.push_str("app.input                   stdin parsed as JSON, or nil (TTY/empty stdin)\n");
    out.push_str("app.submit(value)           serializes value to stdout as JSON, exits 0\n");
    out.push_str("app.cancel()                exits 1 with nothing on stdout\n");
    out.push_str("app.screen(id)              renders the named ui.widget(...) full-viewport\n\n");
    out.push_str("ui.widget(kind, props)      builds/updates a retained widget -- kinds below\n");
    out.push_str("ui.tree(node)               validates a layout-tree node (row/column/...)\n");
    out.push_str("handle:id() / :kind()       this widget's own id / kind\n");
    out.push_str("handle:set(fields)          patches the named fields\n");
    out.push_str("handle:on(event, fn)        registers fn(payload) for one event kind below\n");
    out.push_str("handle:off(event)           unregisters\n");
    out.push_str("handle:update_row(field, key, row)\n");
    out.push_str("handle:insert_row(field, row)\n");
    out.push_str("handle:remove_row(field, key)\n\n");

    out.push_str("Widget kinds (ui.widget(\"<kind>\", {...}); \"!\" marks a required field):\n");
    for kind in kind_docs(&doc) {
        let fields: Vec<String> = kind
            .fields
            .iter()
            .map(|(name, ty, required)| {
                if *required {
                    format!("{name}!:{ty}")
                } else {
                    format!("{name}:{ty}")
                }
            })
            .collect();
        if kind.summary.is_empty() {
            out.push_str(&format!("- {}: {}\n", kind.name, fields.join(", ")));
        } else {
            out.push_str(&format!(
                "- {} ({}): {}\n",
                kind.name,
                kind.summary,
                fields.join(", ")
            ));
        }
    }

    out.push_str("\nEvent kinds (handle:on's own tag argument):\n");
    out.push_str(&event_kinds(&doc).join(", "));
    out.push('\n');
    out
}

/// `quadra-lua --lua-stubs`'s output: a LuaLS `---@class`/`---@field`
/// annotation file an editor resolves `ui`/`app`/a widget's own fields
/// against -- the same registry `api_reference` reads, rendered as
/// annotations instead of prose.
pub fn lua_stubs() -> String {
    let doc = quadraui_binding_core::wire::schema::wire_schema();
    let mut out = String::new();
    out.push_str(
        "-- quadra-lua LuaLS stubs (generated from the quadraui widget kind registry)\n\n",
    );

    out.push_str("---@class App\n");
    out.push_str("---@field input any\n");
    out.push_str("---@field submit fun(value: any)\n");
    out.push_str("---@field cancel fun()\n");
    out.push_str("---@field screen fun(self: App, id: string)\n");
    out.push_str("app = {}\n\n");

    out.push_str("---@class WidgetHandle\n");
    out.push_str("---@field id fun(self: WidgetHandle): string\n");
    out.push_str("---@field kind fun(self: WidgetHandle): string\n");
    out.push_str("---@field set fun(self: WidgetHandle, fields: table): table\n");
    out.push_str("---@field on fun(self: WidgetHandle, event: string, fn: fun(payload: any))\n");
    out.push_str("---@field off fun(self: WidgetHandle, event: string)\n");
    out.push_str(
        "---@field update_row fun(self: WidgetHandle, field: string, key: any, row: table)\n",
    );
    out.push_str("---@field insert_row fun(self: WidgetHandle, field: string, row: table)\n");
    out.push_str("---@field remove_row fun(self: WidgetHandle, field: string, key: any)\n\n");

    out.push_str("---@class Ui\n");
    out.push_str("---@field widget fun(kind: string, props: table): WidgetHandle\n");
    out.push_str("---@field tree fun(node: table): table\n");
    out.push_str("ui = {}\n\n");

    for kind in kind_docs(&doc) {
        let class_name = pascal_case(&kind.name);
        if !kind.summary.is_empty() {
            out.push_str(&format!("--- {}\n", kind.summary));
        }
        out.push_str(&format!("---@class {class_name}Props\n"));
        for (field, ty, required) in &kind.fields {
            let lua_type = lua_annotation_type(ty);
            let optional = if *required { "" } else { "?" };
            out.push_str(&format!("---@field {field}{optional} {lua_type}\n"));
        }
        out.push_str(&format!(
            "--- ui.widget(\"{}\", props: {class_name}Props): WidgetHandle\n\n",
            kind.name
        ));
    }

    out.push_str("--- Event kinds (handle:on's own tag argument):\n--- ");
    out.push_str(&event_kinds(&doc).join(", "));
    out.push('\n');
    out
}

/// `"data_table"` -> `"DataTable"` -- the class-name convention
/// [`lua_stubs`] uses for each kind's props stub.
fn pascal_case(kind: &str) -> String {
    kind.split('_')
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect()
}

/// Maps [`type_label`]'s short labels onto a LuaLS annotation type.
fn lua_annotation_type(label: &str) -> &str {
    match label {
        "bool" => "boolean",
        "number" => "number",
        "string" => "string",
        "array" | "object" => "table",
        _ if label.starts_with("enum(") => "string",
        _ => "any",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quadraui_binding_core::widget_kinds::WIDGET_KINDS;

    /// The property this issue's own acceptance list asks for: a kind
    /// added to the registry can never fall out of either generated
    /// document, because both walk the same `wire_schema()["kinds"]` map
    /// `WIDGET_KINDS` itself feeds.
    #[test]
    fn every_widget_kind_appears_in_both_generated_documents() {
        let reference = api_reference();
        let stubs = lua_stubs();
        for kind in WIDGET_KINDS {
            assert!(
                reference.contains(kind),
                "--api-reference is missing kind \"{kind}\""
            );
            assert!(
                stubs.contains(kind) || stubs.contains(&pascal_case(kind)),
                "--lua-stubs is missing kind \"{kind}\""
            );
        }
    }

    #[test]
    fn both_documents_fit_comfortably_in_an_agent_prompt() {
        const BUDGET_BYTES: usize = 20 * 1024;
        let reference = api_reference();
        let stubs = lua_stubs();
        assert!(
            reference.len() < BUDGET_BYTES,
            "--api-reference is {} bytes, over the {BUDGET_BYTES}-byte budget",
            reference.len()
        );
        assert!(
            stubs.len() < BUDGET_BYTES,
            "--lua-stubs is {} bytes, over the {BUDGET_BYTES}-byte budget",
            stubs.len()
        );
    }

    #[test]
    fn pascal_case_handles_a_multi_word_kind() {
        assert_eq!(pascal_case("tree_table_controller"), "TreeTableController");
        assert_eq!(pascal_case("switch"), "Switch");
    }
}
