//! Build script — napi setup, plus the Windows Common-Controls v6 manifest
//! for the `win` feature.
//!
//! The `win` backend calls `TaskDialogIndirect`, which the `windows` crate
//! imports statically from `comctl32.dll`. Only the side-by-side v6
//! assembly exports it; without a manifest naming that assembly the loader
//! binds the legacy 5.82 `comctl32.dll` and refuses to load the addon at
//! all ("The specified procedure could not be found."). `node.exe` carries
//! no such manifest, so the `.node` DLL embeds its own: for a DLL,
//! `/MANIFEST:EMBED` writes resource ID 2, which the loader activates while
//! resolving that DLL's own imports. `quadraui/build.rs`'s link args do not
//! reach this crate (build-script link args never propagate to dependents),
//! which is why every binary or library linking `win` repeats them, as
//! `quadraui-gallery/build.rs` and `examples/hero/rust/build.rs` do.

extern crate napi_build;

fn main() {
    napi_build::setup();

    // Read the *target* cfg, never `cfg!(…)`, so cross-compiles gate
    // correctly; `msvc` because these are MSVC/lld-link linker flags.
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let win_feature = std::env::var_os("CARGO_FEATURE_WIN").is_some();

    if target_os == "windows" && target_env == "msvc" && win_feature {
        println!("cargo:rustc-cdylib-link-arg=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-cdylib-link-arg=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"
        );
    }
}
