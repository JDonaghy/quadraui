//! Delivers the registry's typed [`quadraui::UiEvent`]s to the Lua
//! callbacks a widget handle registered with [`EventRouter::on`], keyed by
//! the widget id the event is about and the event's own kind tag. A
//! callback that errors is caught here and reported through the host
//! ([`crate::LuaUiHost::report_error`]) -- it never unwinds into the host
//! or stops a later event from being dispatched.

use std::cell::RefCell;
use std::collections::HashMap;

use mlua::{Function, Lua, LuaSerdeExt, RegistryKey};
use quadraui::WidgetId;
use serde_json::Value;

use crate::LuaUiHost;

/// Registered Lua callbacks, keyed by the widget id they were registered
/// on and the event kind they asked for.
#[derive(Default)]
pub struct EventRouter {
    callbacks: HashMap<(WidgetId, String), RegistryKey>,
}

impl EventRouter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `callback` for `id`'s `kind` events, replacing (and
    /// releasing) whatever was registered for the same pair before.
    pub fn on(
        &mut self,
        lua: &Lua,
        id: WidgetId,
        kind: String,
        callback: Function,
    ) -> mlua::Result<()> {
        let key = lua.create_registry_value(callback)?;
        if let Some(previous) = self.callbacks.insert((id, kind), key) {
            lua.remove_registry_value(previous)?;
        }
        Ok(())
    }

    /// Unregisters `id`'s `kind` callback, if one is registered.
    pub fn off(&mut self, lua: &Lua, id: WidgetId, kind: &str) -> mlua::Result<()> {
        if let Some(previous) = self.callbacks.remove(&(id, kind.to_string())) {
            lua.remove_registry_value(previous)?;
        }
        Ok(())
    }

    fn lookup(&self, id: WidgetId, kind: &str) -> Option<&RegistryKey> {
        self.callbacks.get(&(id, kind.to_string()))
    }
}

/// Splits a serde-serialized [`quadraui::UiEvent`] into its event-kind tag
/// and payload, mirroring serde's default external-tag representation for
/// an enum with no `#[serde(tag = ...)]`: a unit variant serializes as a
/// bare string with a null payload, every other variant as a single-entry
/// `{"VariantName": payload}` object.
fn split_tagged(value: Value) -> (String, Value) {
    match value {
        Value::String(tag) => (tag, Value::Null),
        Value::Object(mut map) if map.len() == 1 => {
            let key = map.keys().next().cloned().expect("checked len == 1 above");
            let payload = map.remove(&key).expect("key came from this map");
            (key, payload)
        }
        other => ("Unknown".to_string(), other),
    }
}

/// The widget id an event's payload is about, generically over the two
/// shapes a `UiEvent` variant's payload takes: a struct variant's own
/// `"widget"` field, or a tuple variant's first element, when that first
/// element is a string (every [`quadraui::WidgetId`] serializes as its
/// plain string label). Neither shape is matched by variant name, so a
/// kind added to `UiEvent` later is routed the same way with no change
/// here.
fn widget_of(payload: &Value) -> Option<WidgetId> {
    match payload {
        Value::Object(map) => map.get("widget").and_then(Value::as_str).map(WidgetId::new),
        Value::Array(items) => items.first().and_then(Value::as_str).map(WidgetId::new),
        _ => None,
    }
}

/// Dispatches one `event` to whatever Lua callback `router` has
/// registered for its widget id and kind, if any. The `router` borrow is
/// held only long enough to look up and clone the registered callback out
/// of the Lua registry -- it is dropped before `callback.call` runs, so a
/// callback that itself calls `handle:on`/`handle:off` (which need their
/// own `router.borrow_mut()`) never hits an `already borrowed` panic. A
/// `UiEvent` the registry emits for no particular widget (a window-level
/// event, say) resolves no [`widget_of`] and is silently not delivered --
/// callbacks here are always per-widget. A callback that raises is caught
/// and reported through `host`, never propagated.
pub fn dispatch(
    lua: &Lua,
    router: &RefCell<EventRouter>,
    host: &dyn LuaUiHost,
    event: &quadraui::UiEvent,
) {
    let value = match serde_json::to_value(event) {
        Ok(value) => value,
        Err(err) => {
            host.report_error(&format!("could not serialize event for Lua: {err}"));
            return;
        }
    };
    let (kind, payload) = split_tagged(value);
    let Some(widget) = widget_of(&payload) else {
        return;
    };
    // Scoped so the borrow is released before `callback.call` runs below:
    // the callback may itself register/unregister handlers, which needs
    // its own `borrow_mut()` on this same `RefCell`.
    let callback: Function = {
        let borrowed = router.borrow();
        let Some(registry_key) = borrowed.lookup(widget, &kind) else {
            return;
        };
        match lua.registry_value(registry_key) {
            Ok(callback) => callback,
            Err(err) => {
                host.report_error(&format!(
                    "lost the callback registered for \"{}\".{kind}: {err}",
                    widget.as_str()
                ));
                return;
            }
        }
    };
    let lua_payload = match lua.to_value(&payload) {
        Ok(value) => value,
        Err(err) => {
            host.report_error(&format!(
                "could not convert \"{}\".{kind}'s payload for Lua: {err}",
                widget.as_str()
            ));
            return;
        }
    };
    let result: mlua::Result<()> = callback.call(lua_payload);
    if let Err(err) = result {
        host.report_error(&format!(
            "callback for \"{}\".{kind} failed: {err}",
            widget.as_str()
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct RecordingHost {
        errors: RefCell<Vec<String>>,
    }

    impl LuaUiHost for RecordingHost {
        fn request_repaint(&self) {}
        fn report_error(&self, message: &str) {
            self.errors.borrow_mut().push(message.to_string());
        }
        fn schedule_callback(&self, _callback: mlua::RegistryKey) {}
    }

    #[test]
    fn a_struct_variant_routes_on_its_named_widget_field() {
        let lua = Lua::new();
        let router = RefCell::new(EventRouter::new());
        let host = RecordingHost::default();
        let id = WidgetId::new("sw:1");

        let received: std::rc::Rc<RefCell<Option<bool>>> = Default::default();
        let received_clone = received.clone();
        let callback = lua
            .create_function(move |_, value: mlua::Value| {
                if let mlua::Value::Table(table) = value {
                    *received_clone.borrow_mut() = table.get::<_, bool>("value").ok();
                }
                Ok(())
            })
            .unwrap();
        router
            .borrow_mut()
            .on(&lua, id, "SwitchToggled".to_string(), callback)
            .unwrap();

        dispatch(
            &lua,
            &router,
            &host,
            &quadraui::UiEvent::SwitchToggled {
                widget: id,
                value: true,
            },
        );

        assert_eq!(*received.borrow(), Some(true));
        assert!(host.errors.borrow().is_empty());
    }

    #[test]
    fn a_callback_error_is_isolated_and_reported_through_the_host() {
        let lua = Lua::new();
        let router = RefCell::new(EventRouter::new());
        let host = RecordingHost::default();
        let id = WidgetId::new("sw:boom");

        let callback = lua
            .load("function(_) error(\"boom\") end")
            .eval::<Function>()
            .unwrap();
        router
            .borrow_mut()
            .on(&lua, id, "SwitchToggled".to_string(), callback)
            .unwrap();

        // Must not panic or propagate -- this call returning at all is
        // the isolation this test is checking.
        dispatch(
            &lua,
            &router,
            &host,
            &quadraui::UiEvent::SwitchToggled {
                widget: id,
                value: true,
            },
        );

        let errors = host.errors.borrow();
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("boom"), "{errors:?}");
    }

    /// A callback that re-registers or unregisters a handler during its own
    /// dispatch must not panic the host with `already borrowed`: the
    /// `router` borrow this function takes to look up the callback has to
    /// be dropped before the callback itself runs.
    #[test]
    fn a_callback_that_reregisters_itself_during_dispatch_does_not_panic() {
        let lua = Lua::new();
        let router = std::rc::Rc::new(RefCell::new(EventRouter::new()));
        let host = RecordingHost::default();
        let id = WidgetId::new("sw:reentrant");

        let router_for_closure = std::rc::Rc::clone(&router);
        let callback = lua
            .create_function(move |inner_lua, _: mlua::Value| {
                // This is exactly the shape `handle:off`/`handle:on` take:
                // a fresh `borrow_mut()` from inside a callback that
                // `dispatch` is still running.
                router_for_closure
                    .borrow_mut()
                    .off(inner_lua, id, "SwitchToggled")?;
                let rereg = inner_lua.create_function(|_, _: mlua::Value| Ok(()))?;
                router_for_closure.borrow_mut().on(
                    inner_lua,
                    id,
                    "SwitchToggled".to_string(),
                    rereg,
                )?;
                Ok(())
            })
            .unwrap();
        router
            .borrow_mut()
            .on(&lua, id, "SwitchToggled".to_string(), callback)
            .unwrap();

        // Must not panic -- this call returning at all is what this test
        // is checking.
        dispatch(
            &lua,
            &router,
            &host,
            &quadraui::UiEvent::SwitchToggled {
                widget: id,
                value: true,
            },
        );

        assert!(host.errors.borrow().is_empty());
        assert!(
            router.borrow().lookup(id, "SwitchToggled").is_some(),
            "the re-registration made inside the callback should have taken"
        );
    }

    #[test]
    fn an_event_with_no_registered_callback_is_a_silent_no_op() {
        let lua = Lua::new();
        let router = RefCell::new(EventRouter::new());
        let host = RecordingHost::default();
        dispatch(
            &lua,
            &router,
            &host,
            &quadraui::UiEvent::SwitchToggled {
                widget: WidgetId::new("sw:unwatched"),
                value: true,
            },
        );
        assert!(host.errors.borrow().is_empty());
    }
}
