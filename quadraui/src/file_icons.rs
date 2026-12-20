//! Backend-independent file icon/thumbnail lookup.
//!
//! [`icon_for_path`]/[`thumbnail_for_path`] here are the exact same OS-level
//! lookup [`crate::backend::PlatformServices::icon_for_path`]/
//! [`crate::backend::PlatformServices::thumbnail_for_path`] resolve to on
//! every backend that implements them today: the TUI degrade
//! (`tui::services::TuiPlatformServices`) and the native `macos`
//! (`macos::services::MacPlatformServices`) and `gtk`
//! (`gtk::services::GtkPlatformServices`) backends each forward straight
//! through to [`crate::platform::file_icons`]'s own functions, with no
//! backend-specific state involved — see each impl's own doc. The Win-GUI
//! backend (`win::services::WinPlatformServices`) is the same shape but
//! forwards to its own `win_icon_for_path`/`win_thumbnail_for_path`
//! instead, since its shell-icon/thumbnail lookup is Win32/COM-backed
//! rather than the shell-out tooling `crate::platform::file_icons` wraps;
//! those two hold no backend state either, so they're just as safe to call
//! from here. That makes these two free functions safe to call with no
//! live app/backend instance at all, in particular from a thread that
//! holds none: a binding's `QuiApp`/equivalent is thread-confined (PyO3's
//! `unsendable`, napi's per-environment class instance), so a binding that
//! wants to run this blocking lookup off its UI thread needs an entry
//! point that isn't a method on that instance. `quadraui_binding_core::
//! services::icon_for_path`/`thumbnail_for_path` call straight through to
//! these.
//!
//! Compiled whenever any of the `tui`/`macos`/`gtk` features is enabled, or
//! `win` on an actual Windows target; `Unsupported` otherwise, since a
//! build with none of those has no OS-level lookup to reach for in the
//! first place (a `--features win` type-check on a non-Windows host is the
//! one case that falls into that `Unsupported` arm despite `win` being
//! enabled — there's no `SHGetFileInfoW` to call on Linux/macOS).

use std::path::Path;

use crate::backend::ServiceResult;
use crate::primitives::image::ImageSource;

/// The OS's own by-type icon for `path`, as PNG bytes, square edge length
/// `size_px` device-independent pixels. See this module's own doc for which
/// backends resolve to this lookup and why it needs no live app/backend.
pub fn icon_for_path(path: &Path, size_px: u32) -> ServiceResult<ImageSource> {
    #[cfg(all(feature = "win", target_os = "windows"))]
    {
        crate::win::services::win_icon_for_path(path, size_px)
    }
    #[cfg(all(
        any(feature = "tui", feature = "macos", feature = "gtk"),
        not(all(feature = "win", target_os = "windows"))
    ))]
    {
        crate::platform::file_icons::icon_for_path(path, size_px)
    }
    #[cfg(not(any(
        all(feature = "win", target_os = "windows"),
        feature = "tui",
        feature = "macos",
        feature = "gtk"
    )))]
    {
        let _ = (path, size_px);
        Err(crate::backend::BackendError::Unsupported)
    }
}

/// A content preview of `path`, as PNG bytes. Same shape and the same
/// no-live-app caveats as [`icon_for_path`].
pub fn thumbnail_for_path(path: &Path, size_px: u32) -> ServiceResult<ImageSource> {
    #[cfg(all(feature = "win", target_os = "windows"))]
    {
        crate::win::services::win_thumbnail_for_path(path, size_px)
    }
    #[cfg(all(
        any(feature = "tui", feature = "macos", feature = "gtk"),
        not(all(feature = "win", target_os = "windows"))
    ))]
    {
        crate::platform::file_icons::thumbnail_for_path(path, size_px)
    }
    #[cfg(not(any(
        all(feature = "win", target_os = "windows"),
        feature = "tui",
        feature = "macos",
        feature = "gtk"
    )))]
    {
        let _ = (path, size_px);
        Err(crate::backend::BackendError::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With none of `tui`/`macos`/`gtk` enabled this crate still exposes
    /// both functions, answering `Unsupported` rather than failing to
    /// compile — the fallback arm above. Under this workspace's own
    /// feature matrix at least one of those three is always on, so this
    /// mostly documents the contract rather than exercising the fallback
    /// arm itself.
    #[test]
    fn icon_for_path_and_thumbnail_for_path_are_callable_with_no_backend() {
        let _ = icon_for_path(Path::new("/nonexistent/path/for/test"), 32);
        let _ = thumbnail_for_path(Path::new("/nonexistent/path/for/test"), 32);
    }
}
