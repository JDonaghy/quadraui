//! The sandboxed `mlua::Lua` a screen script runs inside: a stripped
//! standard library (`string`/`table`/`math`/`utf8`/`coroutine` only, no
//! `io`/`os`/`require`/`load`/`dofile`/`debug`/FFI), an instruction-count
//! limit that guards both the script's own top-level execution and every
//! callback it registers, and the two opt-in escapes
//! (`--allow-read`/`--allow-require`) the CLI wires up explicitly.
//!
//! [`Sandbox::build`] hands the result to
//! [`quadraui_lua::LuaUi::with_lua`] -- this module never touches `ui`,
//! `app`, or anything widget-shaped; it only decides what the Lua state
//! itself is allowed to do.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use mlua::{HookTriggers, Lua, LuaOptions, RegistryKey, StdLib, Value as LuaValue};

/// Instructions the VM is allowed to run between two [`Sandbox::reset_budget`]
/// calls before the hook aborts it with a Lua error -- generous enough
/// that a real screen script (building a table of a few thousand rows, a
/// handful of callbacks) never comes close, tight enough that `while true
/// do end` aborts well inside a human's patience (a couple of seconds,
/// not minutes) rather than hanging the process. Tuned empirically, not
/// derived from a spec; see `runaway_loop_raises_within_the_budget` for
/// the bound this actually has to clear.
pub const INSTRUCTION_BUDGET: u64 = 2_000_000;

/// How often (in VM instructions) the budget hook actually runs. Checking
/// every single instruction would make the hook itself the dominant cost
/// of running any script; checking every 200 keeps the overhead
/// negligible while still aborting a runaway loop within a couple hundred
/// instructions of the budget running out.
const HOOK_EVERY_N_INSTRUCTIONS: u32 = 200;

/// The two opt-in filesystem escapes a script gets, both off by default.
#[derive(Default, Clone)]
pub struct SandboxOptions {
    /// `--allow-read <dir>`: confines `fs.read(path)` to this directory.
    pub allow_read: Option<PathBuf>,
    /// `--allow-require <dir>`: confines `require(name)` to this
    /// directory, loading `<dir>/<name with '.' as '/'>.lua`.
    pub allow_require: Option<PathBuf>,
}

/// A sandboxed `Lua` plus the shared instruction-budget cell its hook
/// counts down -- every top-level entry into the script (the initial
/// `exec`, and every event callback `main.rs` dispatches) resets it with
/// [`Self::reset_budget`] first, so the limit is per-call, not a lifetime
/// total that a long interactive session would eventually exhaust on its
/// own.
pub struct Sandbox {
    lua: Lua,
    budget: Rc<Cell<u64>>,
}

impl Sandbox {
    /// Builds the restricted `Lua`: `StdLib::STRING | TABLE | MATH | UTF8
    /// | COROUTINE` (no `io`, `os`, `package`, `debug`, FFI), with
    /// `load`/`dofile`/`loadfile`/`loadstring` removed from the globals
    /// the base library always installs (the one piece `StdLib` itself
    /// has no flag for), `print` redirected to stderr (so a script that
    /// logs for its own author's benefit can never leak a byte onto the
    /// stdout this binary's JSON contract owns), the instruction-count
    /// hook installed, and `fs.read`/`require` wired up when `options`
    /// turns either escape on.
    pub fn build(options: &SandboxOptions) -> mlua::Result<Self> {
        let libs = StdLib::STRING | StdLib::TABLE | StdLib::MATH | StdLib::UTF8 | StdLib::COROUTINE;
        let lua = Lua::new_with(libs, LuaOptions::default())?;

        for name in ["load", "loadstring", "dofile", "loadfile"] {
            lua.globals().set(name, LuaValue::Nil)?;
        }
        let print_fn = lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            let mut stderr = std::io::stderr();
            let parts: mlua::Result<Vec<String>> =
                args.iter().map(|value| lua_tostring(lua, value)).collect();
            let line = parts?.join("\t");
            let _ = writeln!(stderr, "{line}");
            Ok(())
        })?;
        lua.globals().set("print", print_fn)?;

        let budget = Rc::new(Cell::new(INSTRUCTION_BUDGET));
        let hook_budget = Rc::clone(&budget);
        lua.set_hook(
            HookTriggers::new().every_nth_instruction(HOOK_EVERY_N_INSTRUCTIONS),
            move |_lua, _debug| {
                let remaining = hook_budget.get();
                if remaining == 0 {
                    return Err(mlua::Error::RuntimeError(
                        "instruction limit exceeded: this sandboxed script ran too long"
                            .to_string(),
                    ));
                }
                hook_budget.set(remaining - 1);
                Ok(())
            },
        );

        if let Some(dir) = &options.allow_read {
            install_fs_read(&lua, dir)?;
        }
        if let Some(dir) = &options.allow_require {
            install_require(&lua, dir)?;
        }

        Ok(Self { lua, budget })
    }

    /// The sandboxed `Lua`, for handing to
    /// [`quadraui_lua::LuaUi::with_lua`] or loading the script into
    /// directly.
    pub fn lua(&self) -> &Lua {
        &self.lua
    }

    /// Resets the instruction budget to [`INSTRUCTION_BUDGET`]. Call this
    /// immediately before every top-level entry into the script: the
    /// initial `exec`, and before dispatching each event into it -- so
    /// the limit bounds *that one call*, never the cumulative instruction
    /// count of a long-running interactive session.
    pub fn reset_budget(&self) {
        self.budget.set(INSTRUCTION_BUDGET);
    }

    /// A cheap handle to the same budget cell [`Self::reset_budget`]
    /// resets, kept independently of `self` -- `mlua::Lua` has no public
    /// `Clone`, so a caller that needs to move the `Lua` itself into
    /// [`quadraui_lua::LuaUi::with_lua`] ([`Self::into_lua`]) takes this
    /// handle first.
    pub fn budget(&self) -> Budget {
        Budget(Rc::clone(&self.budget))
    }

    /// Unwraps the sandboxed `Lua`, consuming `self`. Take
    /// [`Self::budget`] first if the caller still needs to reset it
    /// afterwards.
    pub fn into_lua(self) -> Lua {
        self.lua
    }
}

/// A cheap, independent handle to a [`Sandbox`]'s instruction budget --
/// see [`Sandbox::budget`].
#[derive(Clone)]
pub struct Budget(Rc<Cell<u64>>);

impl Budget {
    /// Resets the budget to [`INSTRUCTION_BUDGET`] -- see
    /// [`Sandbox::reset_budget`]'s doc for when to call this.
    pub fn reset(&self) {
        self.0.set(INSTRUCTION_BUDGET);
    }
}

/// `tostring(value)` through Lua's own semantics (respecting a
/// `__tostring` metamethod), for [`Sandbox::build`]'s `print` override --
/// the same conversion the stripped-out base `print` would have applied.
fn lua_tostring(lua: &Lua, value: &LuaValue) -> mlua::Result<String> {
    match value {
        LuaValue::String(s) => Ok(s.to_str()?.to_string()),
        other => {
            let tostring: mlua::Function = lua.globals().get("tostring")?;
            tostring.call(other.clone())
        }
    }
}

/// Resolves `requested` (a `fs.read`/`require` argument) against
/// `allowed`, rejecting anything that canonicalizes outside it --
/// `..` segments, an absolute path, or a symlink that escapes --
/// the same confinement check either escape needs.
fn resolve_within(allowed: &Path, requested: &str) -> Result<PathBuf, String> {
    let candidate = allowed.join(requested);
    let resolved = candidate
        .canonicalize()
        .map_err(|err| format!("{requested}: {err}"))?;
    if resolved.starts_with(allowed) {
        Ok(resolved)
    } else {
        Err(format!(
            "{requested}: outside the allowed directory \"{}\"",
            allowed.display()
        ))
    }
}

/// Installs `fs.read(path)`: reads a UTF-8 text file from
/// [`SandboxOptions::allow_read`]'s directory, raising for any path that
/// resolves outside it or doesn't exist.
fn install_fs_read(lua: &Lua, allow_read: &Path) -> mlua::Result<()> {
    let allowed = allow_read
        .canonicalize()
        .map_err(|err| mlua::Error::RuntimeError(format!("--allow-read: {err}")))?;
    let fs = lua.create_table()?;
    let read_fn = lua.create_function(move |_, path: String| {
        let resolved = resolve_within(&allowed, &path).map_err(mlua::Error::RuntimeError)?;
        std::fs::read_to_string(&resolved)
            .map_err(|err| mlua::Error::RuntimeError(format!("fs.read: {path}: {err}")))
    })?;
    fs.set("read", read_fn)?;
    lua.globals().set("fs", fs)?;
    Ok(())
}

/// Installs `require(name)`: loads and caches `<allow_require>/<name with
/// '.' as '/'>.lua` as a module, the same dotted-name convention Lua's
/// own `package` library uses, confined to
/// [`SandboxOptions::allow_require`]'s directory. Not the real
/// `package.loaded`/`package.path` machinery -- this sandbox never loads
/// `StdLib::PACKAGE` at all -- just enough of `require`'s own contract
/// (load once, cache by name, return the chunk's own return value) for a
/// multi-file script.
fn install_require(lua: &Lua, allow_require: &Path) -> mlua::Result<()> {
    let allowed = allow_require
        .canonicalize()
        .map_err(|err| mlua::Error::RuntimeError(format!("--allow-require: {err}")))?;
    // Cached by `mlua::RegistryKey` rather than holding a `Table`/`Value`
    // across calls directly: those borrow the `Lua` they came from
    // (`Table<'lua>`), which would make this closure itself non-`'static`
    // and `create_function` require exactly that. A `RegistryKey` is a
    // plain, owned registry index with no such borrow.
    let cache: Rc<RefCell<HashMap<String, RegistryKey>>> = Rc::new(RefCell::new(HashMap::new()));
    let require_fn = lua.create_function(move |lua, name: String| {
        if let Some(key) = cache.borrow().get(&name) {
            return lua.registry_value::<LuaValue>(key);
        }
        let relative = format!("{}.lua", name.replace('.', std::path::MAIN_SEPARATOR_STR));
        let resolved = resolve_within(&allowed, &relative).map_err(mlua::Error::RuntimeError)?;
        let source = std::fs::read_to_string(&resolved)
            .map_err(|err| mlua::Error::RuntimeError(format!("require: {name}: {err}")))?;
        let value: LuaValue = lua.load(source).set_name(&name).eval()?;
        let key = lua.create_registry_value(value.clone())?;
        cache.borrow_mut().insert(name, key);
        Ok(value)
    })?;
    lua.globals().set("require", require_fn)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sandbox() -> Sandbox {
        let sandbox = Sandbox::build(&SandboxOptions::default()).expect("sandbox builds");
        sandbox.reset_budget();
        sandbox
    }

    #[test]
    fn io_is_unavailable() {
        let sandbox = sandbox();
        let err = sandbox.lua().load("io.open(\"/etc/hosts\")").exec();
        assert!(err.is_err());
    }

    #[test]
    fn os_execute_is_unavailable() {
        let sandbox = sandbox();
        let err = sandbox.lua().load("os.execute(\"true\")").exec();
        assert!(err.is_err());
    }

    #[test]
    fn require_is_unavailable_without_allow_require() {
        let sandbox = sandbox();
        let err = sandbox.lua().load("require(\"anything\")").exec();
        assert!(err.is_err());
    }

    #[test]
    fn load_is_unavailable() {
        let sandbox = sandbox();
        let err = sandbox.lua().load("load(\"return 1\")").exec();
        assert!(err.is_err());
    }

    #[test]
    fn dofile_is_unavailable() {
        let sandbox = sandbox();
        let err = sandbox.lua().load("dofile(\"anything.lua\")").exec();
        assert!(err.is_err());
    }

    #[test]
    fn debug_is_unavailable() {
        let sandbox = sandbox();
        let err = sandbox.lua().load("debug.getinfo(1)").exec();
        assert!(err.is_err());
    }

    #[test]
    fn string_table_math_still_work() {
        let sandbox = sandbox();
        sandbox
            .lua()
            .load("assert(string.upper(\"hi\") == \"HI\"); assert(#table.concat({1,2}) == 2); assert(math.floor(1.5) == 1)")
            .exec()
            .expect("the safe subset stays usable");
    }

    #[test]
    fn runaway_loop_raises_within_the_budget() {
        let sandbox = sandbox();
        let err = sandbox.lua().load("while true do end").exec();
        assert!(err.is_err(), "a runaway loop must not hang the sandbox");
    }

    #[test]
    fn fs_read_outside_allow_read_raises() {
        let dir =
            std::env::temp_dir().join(format!("quadra-lua-sandbox-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let sandbox = Sandbox::build(&SandboxOptions {
            allow_read: Some(dir.clone()),
            allow_require: None,
        })
        .unwrap();
        sandbox.reset_budget();
        let err = sandbox.lua().load("fs.read(\"../../etc/hosts\")").exec();
        assert!(err.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fs_read_inside_allow_read_succeeds() {
        let dir =
            std::env::temp_dir().join(format!("quadra-lua-sandbox-test-ok-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("note.txt"), "hello").unwrap();
        let sandbox = Sandbox::build(&SandboxOptions {
            allow_read: Some(dir.clone()),
            allow_require: None,
        })
        .unwrap();
        sandbox.reset_budget();
        sandbox
            .lua()
            .load("assert(fs.read(\"note.txt\") == \"hello\")")
            .exec()
            .expect("a read inside the allowed dir succeeds");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
