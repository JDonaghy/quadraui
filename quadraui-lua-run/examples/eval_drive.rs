//! Headless driver for `eval/run_eval.py`: loads one `quadra-lua` script
//! through [`quadraui_lua_run::load`] (the same sandbox and `app`
//! contract the binary uses), replays a scripted interaction against it
//! through `quadraui::tui::testing::TuiDriver`, and prints one JSON
//! object describing how the run ended.
//!
//! ```text
//! cargo run -p quadraui-lua-run --example eval_drive -- <script.lua> <drive.json>
//! ```
//!
//! `drive.json` is `{"input": <any>, "width": 100, "height": 30,
//! "steps": [...]}`. Each step is a one-key object:
//!
//! - `{"click_text": "label"}` / `{"double_click_text": "label"}` -- find the
//!   first on-screen occurrence of `label` and click its first cell;
//!   `{"click_text": {"text": "drop", "row": "F2"}}` picks the occurrence
//!   on the first line that also contains `F2`;
//! - `{"key": "Enter"}` -- a named key (`Enter`, `Escape`, `Tab`,
//!   `BackTab`, `Up`, `Down`, `Left`, `Right`, `Home`, `End`, `PageUp`,
//!   `PageDown`, `Backspace`, `Delete`) or `"Space"`;
//! - `{"type": "text"}` -- one `CharTyped`/key press per character;
//! - `{"ctrl": "s"}` -- Ctrl plus a character;
//! - `{"expect_screen": "text"}` -- the screen must contain `text`.
//!
//! Output (stdout, one line): `{"phase": "load"|"interact"|"done",
//! "status": "submitted"|"cancelled"|"error"|"no_outcome"|"step_failed",
//! "value": <submitted value or null>, "error": <message or null>,
//! "failed_step": <index or null>, "screen": <final screen text>}`.
//! The process always exits 0 when it could read its own arguments, so
//! the caller classifies the run from the JSON alone.

use quadraui::tui::testing::TuiDriver;
use quadraui::{Key, NamedKey};
use quadraui_lua_run::contract::Outcome;
use quadraui_lua_run::sandbox::SandboxOptions;
use quadraui_lua_run::{load, App, LoadOutcome};
use serde_json::{json, Value};

fn named_key(name: &str) -> Option<Key> {
    let key = match name {
        "Enter" => NamedKey::Enter,
        "Escape" => NamedKey::Escape,
        "Tab" => NamedKey::Tab,
        "BackTab" => NamedKey::BackTab,
        "Up" => NamedKey::Up,
        "Down" => NamedKey::Down,
        "Left" => NamedKey::Left,
        "Right" => NamedKey::Right,
        "Home" => NamedKey::Home,
        "End" => NamedKey::End,
        "PageUp" => NamedKey::PageUp,
        "PageDown" => NamedKey::PageDown,
        "Backspace" => NamedKey::Backspace,
        "Delete" => NamedKey::Delete,
        "Space" => return Some(Key::Char(' ')),
        _ => return None,
    };
    Some(Key::Named(key))
}

/// Resolves a click target: a bare string is the first on-screen
/// occurrence of that text; `{"text": t, "row": r}` is the first
/// occurrence of `t` on the first screen line that also contains `r`
/// (for picking "drop" on finding F2's line rather than F1's). Column
/// positions count characters, so a row target assumes single-width text.
fn locate(driver: &TuiDriver<App>, arg: &Value) -> Result<(f32, f32), String> {
    if let Some(text) = arg.as_str() {
        return driver
            .find(text)
            .ok_or_else(|| format!("\"{text}\" is not on screen"));
    }
    let text = arg.get("text").and_then(Value::as_str);
    let row = arg.get("row").and_then(Value::as_str);
    let (Some(text), Some(row)) = (text, row) else {
        return Err(format!(
            "expected a string or {{\"text\", \"row\"}}, got {arg}"
        ));
    };
    let screen = driver.screen();
    for (y, line) in screen.lines().enumerate() {
        if !line.contains(row) {
            continue;
        }
        if let Some(byte) = line.find(text) {
            let x = line[..byte].chars().count();
            return Ok((x as f32 + 0.5, y as f32 + 0.5));
        }
    }
    Err(format!("\"{text}\" is not on a line containing \"{row}\""))
}

/// Applies one step. `Err` carries the reason the step could not run
/// (its target was not on screen, an unknown key, a failed
/// `expect_screen`).
fn apply_step(driver: &mut TuiDriver<App>, step: &Value) -> Result<(), String> {
    let obj = step
        .as_object()
        .filter(|obj| obj.len() == 1)
        .ok_or_else(|| format!("malformed step {step}"))?;
    let (verb, arg) = obj.iter().next().expect("one entry");
    if matches!(verb.as_str(), "click_text" | "double_click_text") {
        let (x, y) = locate(driver, arg).map_err(|err| format!("{verb}: {err}"))?;
        if verb == "click_text" {
            driver.click(x, y);
        } else {
            driver.double_click(x, y);
        }
        return Ok(());
    }
    let text = arg
        .as_str()
        .ok_or_else(|| format!("step {verb}: expected a string argument"))?;
    match verb.as_str() {
        "key" => {
            let key = named_key(text).ok_or_else(|| format!("key: unknown key \"{text}\""))?;
            driver.press(key);
        }
        "type" => {
            for c in text.chars() {
                driver.type_char(c);
            }
        }
        "ctrl" => {
            let c = text
                .chars()
                .next()
                .ok_or_else(|| "ctrl: empty".to_string())?;
            driver.ctrl_char(c);
        }
        "expect_screen" => {
            if !driver.screen_contains(text) {
                return Err(format!("expect_screen: \"{text}\" is not on screen"));
            }
        }
        other => return Err(format!("unknown step verb \"{other}\"")),
    }
    Ok(())
}

fn report(
    phase: &str,
    status: &str,
    value: Value,
    error: Option<String>,
    step: Option<usize>,
    screen: String,
) {
    let out = json!({
        "phase": phase,
        "status": status,
        "value": value,
        "error": error,
        "failed_step": step,
        "screen": screen,
    });
    println!("{out}");
}

fn outcome_json(outcome: Outcome) -> (&'static str, Value) {
    match outcome {
        Outcome::Submitted(value) => ("submitted", value),
        Outcome::Cancelled => ("cancelled", Value::Null),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [script_path, drive_path] = args.as_slice() else {
        eprintln!("usage: eval_drive <script.lua> <drive.json>");
        std::process::exit(2);
    };
    let script = std::fs::read_to_string(script_path).unwrap_or_else(|err| {
        eprintln!("reading {script_path}: {err}");
        std::process::exit(2);
    });
    let drive: Value = std::fs::read_to_string(drive_path)
        .map_err(|err| err.to_string())
        .and_then(|text| serde_json::from_str(&text).map_err(|err| err.to_string()))
        .unwrap_or_else(|err| {
            eprintln!("reading {drive_path}: {err}");
            std::process::exit(2);
        });

    let input = drive.get("input").cloned().filter(|v| !v.is_null());
    let width = drive.get("width").and_then(Value::as_u64).unwrap_or(100) as u16;
    let height = drive.get("height").and_then(Value::as_u64).unwrap_or(30) as u16;
    let steps = drive
        .get("steps")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let app = match load(&script, "screen.lua", input, SandboxOptions::default()) {
        Err(message) => {
            report(
                "load",
                "error",
                Value::Null,
                Some(message),
                None,
                String::new(),
            );
            return;
        }
        Ok(LoadOutcome::Decided(outcome)) => {
            let (status, value) = outcome_json(outcome);
            report("load", status, value, None, None, String::new());
            return;
        }
        Ok(LoadOutcome::Interactive(app)) => app,
    };

    let mut driver = TuiDriver::new(app, width, height);
    driver.render();
    for (idx, step) in steps.iter().enumerate() {
        if let Some(message) = driver.app().error_message() {
            report(
                "interact",
                "error",
                Value::Null,
                Some(message),
                Some(idx),
                driver.screen(),
            );
            return;
        }
        if let Some(outcome) = driver.app().outcome() {
            let (status, value) = outcome_json(outcome);
            report("interact", status, value, None, Some(idx), driver.screen());
            return;
        }
        if let Err(message) = apply_step(&mut driver, step) {
            report(
                "interact",
                "step_failed",
                Value::Null,
                Some(message),
                Some(idx),
                driver.screen(),
            );
            return;
        }
    }
    if let Some(message) = driver.app().error_message() {
        report(
            "done",
            "error",
            Value::Null,
            Some(message),
            None,
            driver.screen(),
        );
        return;
    }
    match driver.app().outcome() {
        Some(outcome) => {
            let (status, value) = outcome_json(outcome);
            report("done", status, value, None, None, driver.screen());
        }
        None => report(
            "done",
            "no_outcome",
            Value::Null,
            None,
            None,
            driver.screen(),
        ),
    }
}
