//! The JSON contract every screen script sees as the `app` global:
//! `app.input` (stdin, parsed once before the script loads), `app.submit`/
//! `app.cancel` (the two ways a run ends), and `app.screen` (names which
//! retained [`quadraui_lua`] widget this binary renders full-viewport --
//! v1's whole layout story, since every example screen the issue names
//! -- a findings table, a parameter form, a list of diffs -- is one
//! dominant widget).
//!
//! This module never touches the sandbox (`sandbox.rs`) or the run loop
//! (`main.rs`): it only installs `app` and hands `main.rs` a readable
//! [`Outcome`] cell.

use std::cell::RefCell;
use std::rc::Rc;

use mlua::{Lua, LuaSerdeExt, Value as LuaValue};
use serde_json::Value;

/// How a run ended, from the script's own point of view -- `app.submit`
/// or `app.cancel`, read back by `main.rs` after every point the script
/// could have called either (the initial load, and every event
/// dispatch).
#[derive(Debug, Clone)]
pub enum Outcome {
    /// `app.submit(value)`: the script's decision, to be the exact JSON
    /// this binary writes to stdout. Exit code 0.
    Submitted(Value),
    /// `app.cancel()`, or Esc/Ctrl-C with nothing else handling it. Exit
    /// code 1, nothing on stdout.
    Cancelled,
}

/// Installs the `app` global and returns the handle `main.rs` reads an
/// [`Outcome`] back from once the script (or an event callback inside
/// it) has set one.
pub struct Contract {
    outcome: Rc<RefCell<Option<Outcome>>>,
    screen: Rc<RefCell<Option<String>>>,
}

impl Contract {
    /// `input` is `app.input`'s value: `None` becomes Lua `nil` (stdin
    /// was a TTY or empty), `Some` is handed through
    /// [`mlua::LuaSerdeExt::to_value`] as-is.
    pub fn install(lua: &Lua, input: Option<Value>) -> mlua::Result<Self> {
        let outcome: Rc<RefCell<Option<Outcome>>> = Rc::new(RefCell::new(None));
        let screen: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));

        let app = lua.create_table()?;
        let input_value = match &input {
            Some(value) => lua.to_value(value)?,
            None => LuaValue::Nil,
        };
        app.set("input", input_value)?;

        let submit_outcome = Rc::clone(&outcome);
        let submit_fn = lua.create_function(move |lua, value: LuaValue| {
            let json: Value = lua.from_value(value)?;
            *submit_outcome.borrow_mut() = Some(Outcome::Submitted(json));
            Ok(())
        })?;
        app.set("submit", submit_fn)?;

        let cancel_outcome = Rc::clone(&outcome);
        let cancel_fn = lua.create_function(move |_, ()| {
            *cancel_outcome.borrow_mut() = Some(Outcome::Cancelled);
            Ok(())
        })?;
        app.set("cancel", cancel_fn)?;

        let screen_for_closure = Rc::clone(&screen);
        let screen_fn = lua.create_function(move |_, id: String| {
            *screen_for_closure.borrow_mut() = Some(id);
            Ok(())
        })?;
        app.set("screen", screen_fn)?;

        lua.globals().set("app", app)?;
        Ok(Self { outcome, screen })
    }

    /// The outcome the script (or its most recently dispatched callback)
    /// has set, if any. `main.rs` checks this after every entry into
    /// Lua; once it's `Some`, the run is over.
    pub fn outcome(&self) -> Option<Outcome> {
        self.outcome.borrow().clone()
    }

    /// Records [`Outcome::Cancelled`] from the host side rather than
    /// `app.cancel()` -- Esc/Ctrl-C with nothing else handling it, per
    /// the issue's own contract. A no-op once an outcome is already set,
    /// so a stray Esc after `app.submit`/`app.cancel` already ran can't
    /// overwrite it.
    pub fn cancel_from_host(&self) {
        let mut outcome = self.outcome.borrow_mut();
        if outcome.is_none() {
            *outcome = Some(Outcome::Cancelled);
        }
    }

    /// A cheap, independent handle to the same outcome cell
    /// [`Self::outcome`] reads -- for a caller that needs to move this
    /// `Contract` (or the [`crate::App`] holding it) into
    /// `quadraui::tui::run`, which takes the app by value and hands
    /// nothing back, while still reading the final decision once that
    /// call returns.
    pub fn outcome_cell(&self) -> Rc<RefCell<Option<Outcome>>> {
        Rc::clone(&self.outcome)
    }

    /// The widget id `app.screen(id)` named, if the script has called
    /// it. `main.rs` renders this one widget full-viewport; a script
    /// that never calls `app.screen` and never reaches an outcome either
    /// has nothing to show and nothing to wait for, which `main.rs`
    /// reports as its own error rather than rendering a blank screen
    /// forever.
    pub fn screen(&self) -> Option<String> {
        self.screen.borrow().clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn input_is_nil_when_none() {
        let lua = Lua::new();
        Contract::install(&lua, None).unwrap();
        let is_nil: bool = lua.load("return app.input == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn input_round_trips_through_app_input() {
        let lua = Lua::new();
        Contract::install(&lua, Some(json!({"count": 3}))).unwrap();
        let count: i64 = lua.load("return app.input.count").eval().unwrap();
        assert_eq!(count, 3);
    }

    #[test]
    fn submit_records_the_exact_value() {
        let lua = Lua::new();
        let contract = Contract::install(&lua, None).unwrap();
        lua.load(r#"app.submit({decision = "keep", idx = 2})"#)
            .exec()
            .unwrap();
        match contract.outcome() {
            Some(Outcome::Submitted(value)) => {
                assert_eq!(value, json!({"decision": "keep", "idx": 2}));
            }
            other => panic!("expected Submitted, got {other:?}"),
        }
    }

    #[test]
    fn cancel_records_cancelled() {
        let lua = Lua::new();
        let contract = Contract::install(&lua, None).unwrap();
        lua.load("app.cancel()").exec().unwrap();
        assert!(matches!(contract.outcome(), Some(Outcome::Cancelled)));
    }

    #[test]
    fn screen_records_the_named_widget_id() {
        let lua = Lua::new();
        let contract = Contract::install(&lua, None).unwrap();
        assert_eq!(contract.screen(), None);
        lua.load(r#"app.screen("findings")"#).exec().unwrap();
        assert_eq!(contract.screen(), Some("findings".to_string()));
    }
}
