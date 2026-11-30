//! `quadra-lua`: runs a sandboxed Lua script as a disposable, structured
//! UI. Data goes in on stdin, the user's decision comes out on stdout --
//! see the crate's own `README`/issue for the full contract.
//!
//! This is a library target only so `tests/run_script.rs` can drive
//! [`App`] directly through `quadraui::tui::testing::TuiDriver` (an
//! interactive run needs a real controlling terminal this binary opens
//! for itself -- see [`run_on_tty`] -- which a headless test host has
//! none of); `src/main.rs` is a two-line binary that calls [`main`].
//!
//! - [`sandbox`] builds the restricted `Lua` every script runs inside.
//! - [`contract`] installs the `app` global (`input`/`submit`/`cancel`/
//!   `screen`) onto it.
//! - This module owns the loop: [`load`] runs the script to its first
//!   decision point (an immediate `app.submit`/`app.cancel`, or the
//!   point where it needs the interactive loop), [`App`] is the
//!   [`quadraui::AppLogic`] for that loop, and [`main`] wires the CLI,
//!   stdin, and the stdout/`/dev/tty` swap around both.
//! - [`reference`] generates `--api-reference`/`--lua-stubs`.

pub mod contract;
pub mod reference;
pub mod sandbox;

use std::cell::{Cell, RefCell};
use std::io::{IsTerminal, Read, Write};
use std::path::PathBuf;
use std::rc::Rc;

use mlua::RegistryKey;
use quadraui::primitive::DynWidget;
use quadraui::{
    AppLogic, Backend, DrawsPrimitives, FrameTree, Key, Modifiers, NamedKey, Reaction, Rect,
    UiEvent, WidgetId,
};
use quadraui_lua::{LuaUi, LuaUiHost};
use serde_json::Value;

use contract::{Contract, Outcome};
use sandbox::{Budget, Sandbox, SandboxOptions};

/// `app.submit(value)` ran: `value` is on stdout.
pub const EXIT_SUBMITTED: i32 = 0;
/// `app.cancel()` ran, or Esc/Ctrl-C with nothing else handling it.
pub const EXIT_CANCELLED: i32 = 1;
/// A sandbox violation, a script error, or a usage error. The traceback
/// (or message) is on stderr.
pub const EXIT_ERROR: i32 = 2;

/// This binary's [`LuaUiHost`]: a redraw flag the script's own mutations
/// set, and an error cell an isolated callback failure
/// ([`LuaUiHost::report_error`]) or a Rust-side decode failure
/// ([`App::decode_screen`]) records into. `schedule_callback` has
/// nothing to defer to -- this host runs no timer or idle task of its
/// own -- so it is a no-op.
struct Host {
    repaint: Rc<Cell<bool>>,
    error: Rc<RefCell<Option<String>>>,
}

impl LuaUiHost for Host {
    fn request_repaint(&self) {
        self.repaint.set(true);
    }

    fn report_error(&self, message: &str) {
        self.error
            .borrow_mut()
            .get_or_insert_with(|| message.to_string());
    }

    fn schedule_callback(&self, _callback: RegistryKey) {}
}

/// The `quadraui::AppLogic` [`load`] hands back once a script needs the
/// interactive loop: one root widget ([`Contract::screen`]'s id,
/// re-decoded fresh from the live [`LuaUi`] store every frame) rendered
/// full-viewport, Esc/Ctrl-C cancelling when nothing has already decided
/// the run, and every other event dispatched into the script through
/// [`LuaUi::dispatch_event`] with the instruction budget reset first.
pub struct App {
    ui: LuaUi,
    contract: Contract,
    budget: Budget,
    repaint: Rc<Cell<bool>>,
    error: Rc<RefCell<Option<String>>>,
    viewport: Cell<(f32, f32)>,
}

impl App {
    /// The outcome the script has reached, if any -- `None` while the
    /// loop is still waiting on the user.
    pub fn outcome(&self) -> Option<Outcome> {
        self.contract.outcome()
    }

    /// The error [`Host::report_error`] or [`Self::decode_screen`] has
    /// recorded, if any. Once set, the run is over (exit 2).
    pub fn error_message(&self) -> Option<String> {
        self.error.borrow().clone()
    }

    /// A cheap handle to [`Self::outcome`]'s cell, independent of
    /// `self` -- for [`run_on_tty`], which moves `self` into
    /// `quadraui::tui::run` and gets nothing back but a `Result<(), _>`.
    pub fn outcome_cell(&self) -> Rc<RefCell<Option<Outcome>>> {
        self.contract.outcome_cell()
    }

    /// A cheap handle to [`Self::error_message`]'s cell -- see
    /// [`Self::outcome_cell`]'s doc for why a caller needs this
    /// independent of `self`.
    pub fn error_cell(&self) -> Rc<RefCell<Option<String>>> {
        Rc::clone(&self.error)
    }

    /// Decodes [`Contract::screen`]'s named widget fresh from the live
    /// store -- the same re-decode-every-frame shape
    /// `quadraui-lua/examples/host.rs`'s own `HelloApp::decode` uses for
    /// each of its own fixed-band widgets, just the one widget v1's
    /// single-root screen contract has room for. Records a decode
    /// failure (an unknown id, or a kind this binary's own `widget_kinds!`
    /// table rejects) into [`Self::error_message`] rather than silently
    /// painting nothing.
    fn decode_screen(&self) -> Option<Box<dyn DynWidget>> {
        let id = self.contract.screen()?;
        let Some((kind, value)) = self.ui.widget(WidgetId::new(&id)) else {
            self.error
                .borrow_mut()
                .get_or_insert_with(|| format!("app.screen(\"{id}\"): no such widget"));
            return None;
        };
        match quadraui::decode_widget(&kind, value) {
            Ok(widget) => Some(widget),
            Err(err) => {
                self.error
                    .borrow_mut()
                    .get_or_insert_with(|| format!("app.screen(\"{id}\"): {err}"));
                None
            }
        }
    }
}

/// Esc, or Ctrl-C -- the two keys [`App::handle`] treats as "cancel"
/// when nothing has already decided the run.
fn is_cancel_key(event: &UiEvent) -> bool {
    matches!(
        event,
        UiEvent::KeyPressed {
            key: Key::Named(NamedKey::Escape),
            ..
        } | UiEvent::KeyPressed {
            key: Key::Char('c'),
            modifiers: Modifiers { ctrl: true, .. },
            ..
        }
    )
}

impl AppLogic for App {
    type AreaId = ();

    fn render(&self, backend: &mut dyn Backend, _area: ()) {
        let viewport = backend.viewport();
        self.viewport.set((viewport.width, viewport.height));
        if let Some(widget) = self.decode_screen() {
            backend.draw_dyn(viewport.rect(), widget.as_ref(), &());
        }
    }

    fn handle(&mut self, event: UiEvent, _backend: &mut dyn Backend) -> Reaction {
        if self.contract.outcome().is_none() {
            if is_cancel_key(&event) {
                self.contract.cancel_from_host();
            } else {
                self.budget.reset(self.ui.lua());
                self.ui.dispatch_event(&event);
            }
        }
        if self.error.borrow().is_some() || self.contract.outcome().is_some() {
            Reaction::Exit
        } else if self.repaint.replace(false) || matches!(event, UiEvent::WindowResized { .. }) {
            Reaction::Redraw
        } else {
            Reaction::Continue
        }
    }

    fn frame_tree(&self, _area: ()) -> FrameTree {
        let (width, height) = self.viewport.get();
        let mut tree = FrameTree::new();
        if let Some(id) = self.contract.screen() {
            if let Some(widget) = self.decode_screen() {
                tree.push(
                    WidgetId::new(&id),
                    Rect::new(0.0, 0.0, width, height),
                    widget,
                );
            }
        }
        tree
    }
}

/// What a script reached by the time its own top-level execution (and
/// nothing past it -- no event has been dispatched yet) finished:
/// already decided ([`Outcome::Submitted`]/[`Outcome::Cancelled`], no
/// interactive loop needed at all -- and so no `/dev/tty` is ever
/// opened for a script like this), or still waiting on the user, in
/// which case [`App`] is ready for [`run_on_tty`] (the live binary) or a
/// [`quadraui::tui::testing::TuiDriver`] (a test).
pub enum LoadOutcome {
    Decided(Outcome),
    Interactive(App),
}

/// Builds the sandbox, installs the JSON contract, runs `script`'s
/// top-level chunk once (`chunk_name` is its `set_name`, for a clearer
/// error location), and reports where that left things. Every failure
/// path -- a sandbox-build error, a script error, a callback error the
/// host isolated, or a script that reached neither an outcome nor
/// `app.screen` -- is `Err` with the message to print to stderr before
/// exiting 2.
pub fn load(
    script: &str,
    chunk_name: &str,
    input: Option<Value>,
    options: SandboxOptions,
) -> Result<LoadOutcome, String> {
    let sandbox = Sandbox::build(&options).map_err(|err| format!("building the sandbox: {err}"))?;
    let budget = sandbox.budget();
    let contract =
        Contract::install(sandbox.lua(), input).map_err(|err| format!("installing app: {err}"))?;

    let repaint = Rc::new(Cell::new(true));
    let error: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let host: Rc<dyn LuaUiHost> = Rc::new(Host {
        repaint: Rc::clone(&repaint),
        error: Rc::clone(&error),
    });

    let lua = sandbox.into_lua();
    let ui = LuaUi::with_lua(lua, host).map_err(|err| format!("installing ui: {err}"))?;

    budget.reset(ui.lua());
    if let Err(err) = ui.lua().load(script).set_name(chunk_name).exec() {
        return Err(err.to_string());
    }
    if let Some(message) = error.borrow_mut().take() {
        return Err(message);
    }

    if let Some(outcome) = contract.outcome() {
        return Ok(LoadOutcome::Decided(outcome));
    }
    if contract.screen().is_none() {
        return Err(format!(
            "{chunk_name}: never called app.screen, app.submit, or app.cancel -- nothing to show, nothing to wait for"
        ));
    }

    Ok(LoadOutcome::Interactive(App {
        ui,
        contract,
        budget,
        repaint,
        error,
        viewport: Cell::new((0.0, 0.0)),
    }))
}

/// Writes [`Outcome::Submitted`]'s value to stdout as one line of JSON
/// (nothing else touches stdout, ever -- see [`run_on_tty`] for why
/// that's still true for the interactive path) and returns the matching
/// exit code.
fn finish(outcome: Outcome) -> i32 {
    match outcome {
        Outcome::Submitted(value) => {
            match serde_json::to_string(&value) {
                Ok(text) => {
                    let mut stdout = std::io::stdout();
                    let _ = writeln!(stdout, "{text}");
                    let _ = stdout.flush();
                }
                Err(err) => {
                    eprintln!("quadra-lua: could not serialize the submitted value: {err}");
                    return EXIT_ERROR;
                }
            }
            EXIT_SUBMITTED
        }
        Outcome::Cancelled => EXIT_CANCELLED,
    }
}

/// Runs `app`'s interactive loop with its render target on `/dev/tty`,
/// not stdout. `quadraui::tui::run` always paints through whatever file
/// descriptor 1 (`std::io::Stdout`) currently points at, with no writer
/// parameter of its own to override that -- so this swaps fd 1 to an
/// explicitly opened `/dev/tty` for exactly the duration of the call
/// (`libc::dup`/`dup2`, the standard way a CLI tool keeps an interactive
/// UI on the real terminal while leaving stdin/stdout free for a pipe;
/// `fzf`'s own `--height`-less full-screen mode uses the same trick),
/// then restores the real stdout fd before returning -- [`main`] writes
/// the final JSON only after this returns, onto the restored fd.
///
/// Keyboard input needs no matching swap: crossterm's own `tty_fd()`
/// already opens `/dev/tty` directly for event reading whenever stdin
/// isn't a tty (`quadraui::tui::backend`'s own `stdin_hung_up` doc
/// documents this), which is exactly this binary's situation whenever
/// stdin carries the JSON input pipe.
///
/// On a non-Unix target (no `/dev/tty`), falls back to `quadraui::tui::run`
/// unchanged -- the interactive loop still works, but an app run with
/// stdout piped would see TUI escape codes mixed into that pipe. Not
/// reached by [`load`]'s own non-interactive path (an immediate
/// `app.submit`/`app.cancel`), which never calls this at all.
#[cfg(unix)]
pub fn run_on_tty(app: App) -> Result<(), String> {
    use std::os::unix::io::AsRawFd;

    let tty = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .map_err(|err| format!("opening /dev/tty: {err}"))?;
    let saved_stdout = unsafe { libc::dup(1) };
    if saved_stdout < 0 {
        return Err("could not save the real stdout file descriptor".to_string());
    }
    if unsafe { libc::dup2(tty.as_raw_fd(), 1) } < 0 {
        unsafe { libc::close(saved_stdout) };
        return Err("could not redirect the terminal UI to /dev/tty".to_string());
    }

    let result = quadraui::tui::run(app);

    unsafe {
        libc::dup2(saved_stdout, 1);
        libc::close(saved_stdout);
    }

    result.map_err(|err| err.to_string())
}

/// See [`run_on_tty`]'s own doc, "On a non-Unix target" paragraph.
#[cfg(not(unix))]
pub fn run_on_tty(app: App) -> Result<(), String> {
    quadraui::tui::run(app).map_err(|err| err.to_string())
}

/// Reads and parses stdin as [`contract::Contract::install`]'s `input`:
/// `Ok(None)` for a TTY or empty stdin (per the issue's own contract),
/// `Err` for anything present that isn't valid JSON (silently treating
/// malformed input as "no input" would hide a script author's mistake
/// at the one point it's cheapest to report).
fn read_stdin_input() -> Result<Option<Value>, String> {
    let mut stdin = std::io::stdin();
    if stdin.is_terminal() {
        return Ok(None);
    }
    let mut buf = String::new();
    stdin
        .read_to_string(&mut buf)
        .map_err(|err| format!("reading stdin: {err}"))?;
    let trimmed = buf.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    serde_json::from_str(trimmed)
        .map(Some)
        .map_err(|err| format!("stdin is not valid JSON: {err}"))
}

/// Parsed command line: either a one-shot flag (`--api-reference`/
/// `--lua-stubs`, handled and exited before anything else runs) or a
/// script to run plus its two opt-in sandbox escapes.
enum Cli {
    ApiReference,
    LuaStubs,
    Run {
        script: PathBuf,
        options: SandboxOptions,
    },
}

const USAGE: &str = "usage: quadra-lua <script.lua> [--allow-read <dir>] [--allow-require <dir>]\n       quadra-lua --api-reference | --lua-stubs";

fn parse_args(args: impl Iterator<Item = String>) -> Result<Cli, String> {
    let mut script: Option<PathBuf> = None;
    let mut allow_read = None;
    let mut allow_require = None;
    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--api-reference" => return Ok(Cli::ApiReference),
            "--lua-stubs" => return Ok(Cli::LuaStubs),
            "--allow-read" => {
                let dir = args.next().ok_or("--allow-read needs a directory")?;
                allow_read = Some(PathBuf::from(dir));
            }
            "--allow-require" => {
                let dir = args.next().ok_or("--allow-require needs a directory")?;
                allow_require = Some(PathBuf::from(dir));
            }
            other if script.is_none() && !other.starts_with('-') => {
                script = Some(PathBuf::from(other));
            }
            other => return Err(format!("unrecognized argument \"{other}\"\n{USAGE}")),
        }
    }
    let script = script.ok_or_else(|| USAGE.to_string())?;
    Ok(Cli::Run {
        script,
        options: SandboxOptions {
            allow_read,
            allow_require,
        },
    })
}

/// The whole CLI, returning the process exit code rather than calling
/// `std::process::exit` itself -- `src/main.rs` does that, so a test can
/// still call this and get a plain `i32` back.
pub fn main() -> i32 {
    let cli = match parse_args(std::env::args().skip(1)) {
        Ok(cli) => cli,
        Err(message) => {
            eprintln!("quadra-lua: {message}");
            return EXIT_ERROR;
        }
    };
    match cli {
        Cli::ApiReference => {
            print!("{}", reference::api_reference());
            0
        }
        Cli::LuaStubs => {
            print!("{}", reference::lua_stubs());
            0
        }
        Cli::Run { script, options } => run_script(&script, options),
    }
}

fn run_script(script_path: &std::path::Path, options: SandboxOptions) -> i32 {
    let input = match read_stdin_input() {
        Ok(input) => input,
        Err(message) => {
            eprintln!("quadra-lua: {message}");
            return EXIT_ERROR;
        }
    };
    let script = match std::fs::read_to_string(script_path) {
        Ok(script) => script,
        Err(err) => {
            eprintln!("quadra-lua: reading {}: {err}", script_path.display());
            return EXIT_ERROR;
        }
    };
    let chunk_name = script_path.display().to_string();

    match load(&script, &chunk_name, input, options) {
        Err(message) => {
            eprintln!("{message}");
            EXIT_ERROR
        }
        Ok(LoadOutcome::Decided(outcome)) => finish(outcome),
        Ok(LoadOutcome::Interactive(app)) => {
            let outcome_cell = app.outcome_cell();
            let error_cell = app.error_cell();
            if let Err(message) = run_on_tty(app) {
                eprintln!("quadra-lua: {message}");
                return EXIT_ERROR;
            }
            if let Some(message) = error_cell.borrow_mut().take() {
                eprintln!("{message}");
                return EXIT_ERROR;
            }
            let taken = outcome_cell.borrow_mut().take();
            match taken {
                Some(outcome) => finish(outcome),
                None => {
                    eprintln!(
                        "quadra-lua: exited with no decision (no app.submit/app.cancel, no Esc/Ctrl-C)"
                    );
                    EXIT_ERROR
                }
            }
        }
    }
}
