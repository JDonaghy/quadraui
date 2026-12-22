//! Build script — emits the `quadraui_backend` cfg.
//!
//! `quadraui` gates its row-addressing `*SubPart` enums, the selection
//! `*State` types and `compose::tree_table_controller` behind
//! `any(gtk, tui, win, all(macos, target_os = "macos"))`. This crate names
//! those types in `hit.rs`/`drag.rs`/`host.rs`, so it needs the identical
//! predicate. Computing it once here lets those call sites write
//! `#[cfg(quadraui_backend)]` instead of repeating the four-way `any(...)`.
//!
//! The target OS is read from `CARGO_CFG_TARGET_OS`, never `cfg!(…)`,
//! which describes the build host and would be wrong for a cross-compile.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-check-cfg=cfg(quadraui_backend)");

    let feature = |name: &str| std::env::var_os(format!("CARGO_FEATURE_{name}")).is_some();
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let backend = feature("GTK")
        || feature("TUI")
        || feature("WIN")
        || (feature("MACOS") && target_os == "macos");
    if backend {
        println!("cargo:rustc-cfg=quadraui_backend");
    }
}
