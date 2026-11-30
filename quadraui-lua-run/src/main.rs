//! Binary entry point. Everything else lives in `src/lib.rs` -- see that
//! module's own doc for why.

fn main() {
    std::process::exit(quadraui_lua_run::main());
}
