# quadraui-lua — agent guide

For an agent writing a Lua script against this crate's `ui` global (not
modifying quadraui itself — see the main repo's `CLAUDE.md` for that).
Ships inside the published crate, unlike the rest of the repo's agent docs.

**Shape:** `ui.widget(kind, props)` builds a retained widget by a string
`kind` against a schema-derived registry — there is no Rust struct to read
for field names, since this binding is generic over whatever kinds the
host's `quadraui_binding_core::widget_kinds` registry exposes. A handle's
`:set({...})` patches props (diffed, only changed fields sent);
`:update_row`/`:insert_row`/`:remove_row` patch one keyed row without
resending the rest. `:on("EventKind", fn)` registers a callback; a host
may also install its own extension functions (e.g. `app.show_dialog`) not
part of the generic `ui` global — check what the specific host you're
targeting adds.

**Rule: the schema is ground truth for what a `kind` accepts, not the
field name's vibes.** Before assuming a `kind`'s props, check the real
derived schema (`quadraui_binding_core::wire::schema::wire_schema()`) or
the matching Rust primitive's own doc comment in the `quadraui` crate —
the wire kind mirrors that primitive's capabilities (overflow, toggle
state, embedded sub-fields, etc.) even though Lua never sees the Rust
type. If a kind seems to be missing something a similar-looking Rust
primitive has, check the schema before concluding it's absent — don't
hand-roll a workaround in Lua for something the kind already supports
under a field name you haven't looked for yet.

See `examples/hello.lua` + `examples/host.rs` for a worked example:
building a menu bar, list, table and status bar, wiring row-selection to
a status update and double-click to a host-provided dialog.
