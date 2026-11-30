//! Black-box coverage for `quadra-lua`: the compiled binary for every
//! scenario that resolves without ever needing a real terminal (submit,
//! cancel, a script error, every sandbox escape, a runaway top-level
//! loop, and the stdout/pipe guarantee), plus `TuiDriver` against
//! [`quadraui_lua_run::App`] directly for the scenarios that need one
//! (a keyboard-driven selection, Esc cancelling, a runaway *callback*) --
//! see `quadraui_lua_run::run_on_tty`'s own doc for why those can't go
//! through the compiled binary in a headless test host with no
//! controlling terminal to open.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use quadraui::tui::testing::TuiDriver;
use quadraui::NamedKey;

use quadraui_lua_run::contract::Outcome;
use quadraui_lua_run::sandbox::SandboxOptions;
use quadraui_lua_run::{load, App, LoadOutcome};

fn fixture_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn fixture_source(name: &str) -> String {
    std::fs::read_to_string(fixture_path(name))
        .unwrap_or_else(|err| panic!("reading fixture {name}: {err}"))
}

/// Runs the real compiled `quadra-lua` binary against `fixture`, piping
/// `stdin` (or nothing at all, matching "stdin is empty") in and
/// collecting stdout/stderr/the exit code -- the one piece of coverage
/// an in-process `TuiDriver` test can't give: real process boundaries,
/// a real exit code, and a real stdout file descriptor to assert
/// nothing but JSON ever reaches.
fn run_binary(fixture: &str, stdin: Option<&str>, extra_args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_quadra-lua"));
    command
        .arg(fixture_path(fixture))
        .args(extra_args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("spawning quadra-lua");
    {
        let mut child_stdin = child.stdin.take().expect("child stdin");
        if let Some(input) = stdin {
            child_stdin
                .write_all(input.as_bytes())
                .expect("writing stdin");
        }
        // Dropped here either way, closing the pipe so the child's
        // `read_to_string` sees EOF instead of blocking forever.
    }
    child.wait_with_output().expect("waiting for quadra-lua")
}

// ── submit ───────────────────────────────────────────────────────────

#[test]
fn submit_writes_the_exact_json_and_exits_0() {
    let output = run_binary("submit_immediate.lua", Some(r#"{"n": 21}"#), &[]);
    assert_eq!(output.status.code(), Some(quadraui_lua_run::EXIT_SUBMITTED));
    assert_eq!(output.stdout, b"{\"doubled\":42}\n");
}

// ── cancel ───────────────────────────────────────────────────────────

#[test]
fn cancel_exits_1_with_nothing_on_stdout() {
    let output = run_binary("cancel_immediate.lua", None, &[]);
    assert_eq!(output.status.code(), Some(quadraui_lua_run::EXIT_CANCELLED));
    assert!(output.stdout.is_empty());
}

// ── error ────────────────────────────────────────────────────────────

#[test]
fn a_script_error_exits_2_with_the_message_on_stderr() {
    let output = run_binary("error_script.lua", None, &[]);
    assert_eq!(output.status.code(), Some(quadraui_lua_run::EXIT_ERROR));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("boom"));
}

// ── sandbox ──────────────────────────────────────────────────────────

#[test]
fn every_sandbox_escape_raises_without_allow_flags() {
    for fixture in [
        "sandbox_io.lua",
        "sandbox_os.lua",
        "sandbox_require.lua",
        "sandbox_load.lua",
        "sandbox_debug.lua",
        "sandbox_coroutine.lua",
    ] {
        let output = run_binary(fixture, None, &[]);
        assert_eq!(
            output.status.code(),
            Some(quadraui_lua_run::EXIT_ERROR),
            "{fixture} should have raised with no --allow-* flag; stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            output.stdout.is_empty(),
            "{fixture} must not reach app.submit"
        );
    }
}

#[test]
fn fs_read_outside_allow_read_raises() {
    let dir = std::env::temp_dir().join(format!(
        "quadra-lua-run-script-test-{}-outside",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("creating the allowed dir");
    let output = run_binary(
        "fs_read_outside.lua",
        None,
        &["--allow-read", dir.to_str().unwrap()],
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(output.status.code(), Some(quadraui_lua_run::EXIT_ERROR));
}

#[test]
fn fs_read_inside_allow_read_succeeds() {
    let dir = std::env::temp_dir().join(format!(
        "quadra-lua-run-script-test-{}-inside",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("creating the allowed dir");
    std::fs::write(dir.join("note.txt"), "hello").expect("writing the fixture file");
    let script = dir.join("read_note.lua");
    std::fs::write(&script, "app.submit({ text = fs.read(\"note.txt\") })")
        .expect("writing the script");
    let mut command = Command::new(env!("CARGO_BIN_EXE_quadra-lua"));
    command
        .arg(&script)
        .args(["--allow-read", dir.to_str().unwrap()])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let output = command.output().expect("running quadra-lua");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(output.status.code(), Some(quadraui_lua_run::EXIT_SUBMITTED));
    assert_eq!(output.stdout, b"{\"text\":\"hello\"}\n");
}

// ── runaway ──────────────────────────────────────────────────────────

#[test]
fn a_runaway_top_level_loop_exits_2_within_a_bounded_time() {
    let start = Instant::now();
    let output = run_binary("runaway.lua", None, &[]);
    assert!(
        start.elapsed() < Duration::from_secs(20),
        "the instruction limit should abort this long before a real timeout would"
    );
    assert_eq!(output.status.code(), Some(quadraui_lua_run::EXIT_ERROR));
}

/// A `pcall` around the runaway loop catches the first limit error, but
/// must not be able to catch every one of them forever -- regression
/// coverage for the sticky, every-instruction hook `sandbox.rs` arms
/// once the budget runs out.
#[test]
fn a_pcall_guarded_runaway_loop_still_exits_2_within_a_bounded_time() {
    let start = Instant::now();
    let output = run_binary("runaway_pcall.lua", None, &[]);
    assert!(
        start.elapsed() < Duration::from_secs(20),
        "a pcall around the runaway loop must not let it outrun the instruction limit"
    );
    assert_eq!(output.status.code(), Some(quadraui_lua_run::EXIT_ERROR));
}

// ── pipe ─────────────────────────────────────────────────────────────

#[test]
fn stdout_carries_only_the_submitted_json_when_piped() {
    let output = run_binary("submit_immediate.lua", Some(r#"{"n": 2}"#), &[]);
    // Not just "contains" -- the whole stdout byte stream is exactly
    // this one line, nothing else (no TUI escape codes, no banner).
    assert_eq!(output.stdout, b"{\"doubled\":4}\n");
}

// ── interactive (TuiDriver against `App` directly) ──────────────────

fn load_interactive(fixture: &str) -> App {
    let script = fixture_source(fixture);
    match load(&script, fixture, None, SandboxOptions::default())
        .unwrap_or_else(|err| panic!("loading {fixture}: {err}"))
    {
        LoadOutcome::Interactive(app) => app,
        LoadOutcome::Decided(outcome) => {
            panic!("expected {fixture} to need the interactive loop, got {outcome:?}")
        }
    }
}

#[test]
fn selecting_a_row_and_activating_it_submits_the_decision() {
    let app = load_interactive("select_submit.lua");
    let mut driver = TuiDriver::new(app, 40, 10);
    driver.render();
    // A click both focuses the list and selects the row it landed on
    // (`UiEvent::List(SelectionChanged)`); Enter while focused then
    // activates it (`ItemActivated`), the keyboard equivalent of a
    // double-click -- the two steps `select_submit.lua`'s own callback
    // tells apart.
    let (x, y) = driver
        .find("drop.txt")
        .expect("drop.txt should be on screen");
    driver.click(x, y);
    driver.press_named(NamedKey::Enter);

    match driver.app().outcome() {
        Some(Outcome::Submitted(value)) => {
            assert_eq!(
                value,
                serde_json::json!({"decision": "keep", "file": "drop.txt"})
            );
        }
        other => panic!("expected a Submitted outcome, got {other:?}"),
    }
}

#[test]
fn escape_cancels_with_nothing_else_resolved() {
    let app = load_interactive("select_submit.lua");
    let mut driver = TuiDriver::new(app, 40, 10);
    driver.render();
    driver.press_named(NamedKey::Escape);

    assert!(matches!(driver.app().outcome(), Some(Outcome::Cancelled)));
}

#[test]
fn ctrl_c_cancels_with_nothing_else_resolved() {
    let app = load_interactive("select_submit.lua");
    let mut driver = TuiDriver::new(app, 40, 10);
    driver.render();
    driver.ctrl_char('c');

    assert!(matches!(driver.app().outcome(), Some(Outcome::Cancelled)));
}

#[test]
fn a_runaway_callback_errors_within_the_budget() {
    let app = load_interactive("runaway_callback.lua");
    let mut driver = TuiDriver::new(app, 40, 10);
    driver.render();
    // A click toggles the switch (it's the only widget, full-viewport,
    // so any in-bounds coordinate lands on it), which runs its own
    // `while true do end`.
    driver.click(0.0, 0.0);

    assert!(
        driver.app().error_message().is_some(),
        "a runaway callback must record an error rather than hang the driver"
    );
}
