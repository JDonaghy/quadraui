// ─────────────────────────────────────────────────────────────────────
// list_handlers
// ─────────────────────────────────────────────────────────────────────

/// List the OS's registered handler apps for `path`'s file type, default
/// handler first — shared by every `PlatformServices::list_handlers`
/// override that has one (`tui::services` today; see that trait method's
/// own doc for why GTK/macOS/Win-GUI keep the placeholder `Unsupported`
/// default instead).
///
/// Real only on freedesktop.org-Unix (Linux/BSD): resolves `path`'s MIME
/// type via the `xdg-mime` CLI (the same `xdg-utils` package
/// [`super::open_with::unix_open_with_default_command`]'s `xdg-open`
/// ships alongside) and the type's registered apps via the `gio` CLI
/// (`libglib2.0-bin`), the only portable, already-installed-on-most-
/// desktops way to read the freedesktop.org `mimeapps.list`/
/// `mimeinfo.cache` association data without this crate re-implementing
/// that spec's merge order by hand. Neither tool need a live desktop
/// session — both just read static association files — so this is a
/// genuine filesystem-level answer, not a GUI-only one; it is simply not
/// installed everywhere (a minimal container image, say), in which case
/// this honestly reports [`crate::backend::BackendError::Unsupported`]
/// rather than claiming a default-only list.
///
/// `#[cfg(not(...))]`'s `Unsupported` arm covers macOS and Windows: macOS
/// has no CLI equivalent of `gio mime` to shell out to (only the
/// Objective-C `NSWorkspace` APIs, which need the `objc`-flavoured
/// bindings the `macos` feature pulls in, not `tui`'s plain `std`), and
/// Windows' handler registry lives in the Win32 registry/COM
/// (`IEnumAssocHandlers`), equally unreachable from a bare `tui` build.
#[cfg(feature = "tui")]
pub(crate) fn list_handlers(
    path: &std::path::Path,
) -> crate::backend::ServiceResult<Vec<crate::backend::HandlerApp>> {
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mime = linux_mime_type(path).ok_or(crate::backend::BackendError::Unsupported)?;
        let handlers = linux_list_handlers_for_mime(&mime);
        if handlers.is_empty() {
            Err(crate::backend::BackendError::Unsupported)
        } else {
            Ok(handlers)
        }
    }
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    {
        let _ = path;
        Err(crate::backend::BackendError::Unsupported)
    }
}

/// `path`'s MIME type via `xdg-mime query filetype`, `None` on anything
/// short of a clean success (the binary missing, a nonzero exit, or empty
/// stdout) — [`list_handlers`]'s first step.
#[cfg(all(feature = "tui", unix, not(target_os = "macos")))]
fn linux_mime_type(path: &std::path::Path) -> Option<String> {
    let output = std::process::Command::new("xdg-mime")
        .arg("query")
        .arg("filetype")
        .arg(path)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let mime = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if mime.is_empty() {
        None
    } else {
        Some(mime)
    }
}

/// Every registered handler for `mime`, default first, via `gio mime
/// <mime>` — empty (never an `Err`) when the binary is missing, the call
/// fails, or its output doesn't parse; [`list_handlers`] turns that into
/// the honest `Unsupported` its own doc describes.
#[cfg(all(feature = "tui", unix, not(target_os = "macos")))]
fn linux_list_handlers_for_mime(mime: &str) -> Vec<crate::backend::HandlerApp> {
    let output = std::process::Command::new("gio")
        .arg("mime")
        .arg(mime)
        .output();
    match output {
        Ok(output) if output.status.success() => {
            parse_gio_mime_output(&String::from_utf8_lossy(&output.stdout))
        }
        _ => Vec::new(),
    }
}

/// Parses `gio mime <mimetype>`'s stdout into [`crate::backend::HandlerApp`]s,
/// default first — split out from [`linux_list_handlers_for_mime`] so this
/// is unit-testable against fixed text, with no real `gio` binary needed.
///
/// `gio mime`'s own output (from `glib`'s `gio-tool-mime.c`) is three
/// parts: a `"Default application for ‘<mime>’: <id>.desktop"` line, a
/// `"Registered applications:"` header followed by one indented
/// `<id>.desktop` line per entry, and a `"Recommended applications:"`
/// section repeating a subset of the same ids. This reads the default
/// line by splitting on the last `:` (so it doesn't care which quote
/// characters wrap the mimetype) and takes every indented `.desktop` line
/// between `"Registered applications:"` and the next `"...
/// applications:"` header — so it never double-counts the "Recommended"
/// section, and degrades to an empty `Vec` (not a panic) against a locale
/// where `gio` has translated those two header strings, rather than this
/// crate re-implementing `gio`'s own i18n.
#[cfg(all(feature = "tui", unix, not(target_os = "macos")))]
fn parse_gio_mime_output(stdout: &str) -> Vec<crate::backend::HandlerApp> {
    let mut default_id: Option<String> = None;
    let mut ids: Vec<String> = Vec::new();
    let mut in_registered = false;
    for line in stdout.lines() {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("default application for") {
            if let Some(id) = trimmed.rsplit(':').next() {
                let id = id.trim();
                if id.ends_with(".desktop") {
                    default_id = Some(id.to_string());
                }
            }
            continue;
        }
        if lower == "registered applications:" {
            in_registered = true;
            continue;
        }
        if lower.ends_with("applications:") {
            in_registered = false;
            continue;
        }
        if in_registered && trimmed.ends_with(".desktop") {
            ids.push(trimmed.to_string());
        }
    }

    let mut ordered: Vec<String> = Vec::new();
    if let Some(id) = &default_id {
        ordered.push(id.clone());
    }
    for id in ids {
        if !ordered.contains(&id) {
            ordered.push(id);
        }
    }

    ordered
        .into_iter()
        .map(|id| {
            let is_default = default_id.as_deref() == Some(id.as_str());
            let name = linux_desktop_entry_name(&id);
            crate::backend::HandlerApp {
                id,
                name,
                is_default,
            }
        })
        .collect()
}

/// A desktop-id's display `Name=` (freedesktop.org Desktop Entry
/// Specification), searched across [`linux_application_dirs`] in order —
/// falls back to `id` itself (the `.desktop` suffix stripped) when no
/// matching file is found or it has no `Name=` key, so a handler this
/// crate can launch is never dropped from the list just because its
/// display name couldn't be resolved.
#[cfg(all(feature = "tui", unix, not(target_os = "macos")))]
fn linux_desktop_entry_name(id: &str) -> String {
    for dir in linux_application_dirs() {
        if let Ok(contents) = std::fs::read_to_string(dir.join(id)) {
            if let Some(name) = parse_desktop_entry_name(&contents) {
                return name;
            }
        }
    }
    id.strip_suffix(".desktop").unwrap_or(id).to_string()
}

/// `$XDG_DATA_HOME/applications` (falling back to
/// `~/.local/share/applications`) followed by `applications` under every
/// `$XDG_DATA_DIRS` entry (falling back to `/usr/local/share:/usr/share`)
/// — the freedesktop.org Base Directory Specification's search order for
/// `.desktop` files, user override first.
#[cfg(all(feature = "tui", unix, not(target_os = "macos")))]
fn linux_application_dirs() -> Vec<std::path::PathBuf> {
    let mut dirs = Vec::new();
    match std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        Some(data_home) => dirs.push(std::path::PathBuf::from(data_home).join("applications")),
        None => {
            if let Some(home) = std::env::var_os("HOME") {
                dirs.push(std::path::PathBuf::from(home).join(".local/share/applications"));
            }
        }
    }
    let data_dirs = std::env::var("XDG_DATA_DIRS")
        .unwrap_or_else(|_| "/usr/local/share:/usr/share".to_string());
    for dir in data_dirs.split(':').filter(|d| !d.is_empty()) {
        dirs.push(std::path::PathBuf::from(dir).join("applications"));
    }
    dirs
}

/// Resolves a freedesktop.org desktop id (e.g. `"gedit.desktop"`, or
/// `"org.gnome.gedit.desktop"` for one nested under a nested
/// `applications/org.gnome/` subdirectory, where the spec says a desktop id's
/// `-` stands for the path separator between that subdirectory and the file)
/// to the absolute `.desktop` file [`open_with`] must hand `gio launch` —
/// `gio launch` loads its argument as a path
/// (`g_desktop_app_info_new_from_filename`), not an id, so passing the bare
/// id back to it fails every time. Searches [`linux_application_dirs`] in
/// order, each walked recursively, and returns the first file whose path
/// relative to its search root (joined with `-`, the same rule in reverse)
/// matches `id` exactly. `None` when nothing matches, which callers turn into
/// an honest `Err` rather than silently launching nothing.
#[cfg(all(feature = "tui", unix, not(target_os = "macos")))]
fn linux_resolve_desktop_file(id: &str) -> Option<std::path::PathBuf> {
    for dir in linux_application_dirs() {
        if let Some(path) = find_desktop_file(&dir, "", id) {
            return Some(path);
        }
    }
    None
}

/// Recursive helper for [`linux_resolve_desktop_file`]: walks `dir`,
/// building up each entry's desktop id as `prefix` (the path from the search
/// root so far, with `/` already folded into `-`) plus its own file/directory
/// name, and returns the first `.desktop` file whose computed id equals
/// `id`. Ignores unreadable subdirectories rather than failing the whole
/// search over one bad entry.
#[cfg(all(feature = "tui", unix, not(target_os = "macos")))]
fn find_desktop_file(dir: &std::path::Path, prefix: &str, id: &str) -> Option<std::path::PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if path.is_dir() {
            let child_prefix = format!("{prefix}{name}-");
            if let Some(found) = find_desktop_file(&path, &child_prefix, id) {
                return Some(found);
            }
        } else if name.ends_with(".desktop") {
            let candidate_id = format!("{prefix}{name}");
            if candidate_id == id {
                return Some(path);
            }
        }
    }
    None
}

/// The `Name=` value under a `.desktop` file's `[Desktop Entry]` section —
/// ignores every other section (`[Desktop Action ...]`, say) and every
/// localized `Name[xx]=` variant, since this crate has no locale
/// negotiation story for a handler's display name yet.
#[cfg(all(feature = "tui", unix, not(target_os = "macos")))]
fn parse_desktop_entry_name(contents: &str) -> Option<String> {
    let mut in_desktop_entry = false;
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_desktop_entry = trimmed == "[Desktop Entry]";
            continue;
        }
        if in_desktop_entry {
            if let Some(value) = trimmed.strip_prefix("Name=") {
                return Some(value.to_string());
            }
        }
    }
    None
}

// ─────────────────────────────────────────────────────────────────────
// open_with
// ─────────────────────────────────────────────────────────────────────

/// Open `path` with the handler app named by `handler_id` (a
/// [`crate::backend::HandlerApp::id`] — a freedesktop.org desktop id on
/// the one target this is real on) — shared by every
/// `PlatformServices::open_with` override that has one, the write side of
/// [`list_handlers`].
///
/// Real only on freedesktop.org-Unix (Linux/BSD), via `gio launch
/// <desktop-file> <path>` — the same `gio` CLI [`linux_list_handlers_for_mime`]
/// already shells out to. `gio launch`'s own usage line is `gio launch
/// DESKTOP-FILE [FILE-ARG …]`: it loads its first argument with
/// `g_desktop_app_info_new_from_filename`, a *path* to a `.desktop` file,
/// not a bare desktop id, so `handler_id` is first resolved to one via
/// [`linux_resolve_desktop_file`]. Once given that path, `gio` itself reads
/// the file's `Exec=` line (including the `%f`/`%u`/`%F`/`%U` field-code
/// substitution the Desktop Entry Specification defines) and launches it, so
/// this crate does not need its own copy of that substitution logic.
/// Fire-and-forget, exactly like
/// [`super::open_with::try_open_with_default`]: reports `Err` only when no
/// installed `.desktop` file matches `handler_id`, or the spawn itself fails
/// (the `gio` binary missing) — never when the launched app later exits
/// nonzero.
#[cfg(feature = "tui")]
pub(crate) fn open_with(
    path: &std::path::Path,
    handler_id: &str,
) -> crate::backend::ServiceResult<()> {
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let desktop_file = linux_resolve_desktop_file(handler_id).ok_or_else(|| {
            crate::backend::BackendError::PlatformFailure {
                context: format!("open_with: no installed handler matches {handler_id:?}"),
            }
        })?;
        let spawned = std::process::Command::new("gio")
            .arg("launch")
            .arg(&desktop_file)
            .arg(path)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .is_ok();
        if spawned {
            Ok(())
        } else {
            Err(crate::backend::BackendError::PlatformFailure {
                context: format!(
                    "open_with: no launcher reached {} for {}",
                    desktop_file.display(),
                    path.display()
                ),
            })
        }
    }
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    {
        let _ = (path, handler_id);
        Err(crate::backend::BackendError::Unsupported)
    }
}

// ─────────────────────────────────────────────────────────────────────
// choose_handler
// ─────────────────────────────────────────────────────────────────────

/// `PlatformServices::choose_handler`'s default: an "Open With…"
/// message dialog over `services.list_handlers(path)`'s answer, one
/// button per handler app (the default handler's button is the dialog's
/// default) plus a trailing "Cancel".
///
/// Composes the two services every backend already has —
/// `list_handlers` for the data and `show_message_dialog` for the picker
/// — so a backend whose `list_handlers` answers gets a working chooser
/// with no override of its own. Propagates `list_handlers`'s own `Err`
/// unchanged (there is nothing to choose among without it); resolves to
/// `None` when the dialog is dismissed or its Cancel button is pressed.
pub(crate) fn choose_handler_via_message_dialog<S>(
    services: &S,
    path: &std::path::Path,
) -> crate::backend::ServiceResult<Option<crate::backend::HandlerApp>>
where
    S: crate::backend::PlatformServices + ?Sized,
{
    use crate::backend::{MessageDialogButton, MessageDialogOptions};
    use crate::types::WidgetId;

    let handlers = services.list_handlers(path)?;
    let ids: Vec<WidgetId> = (0..handlers.len())
        .map(|i| WidgetId::new(format!("choose-handler:{i}")))
        .collect();
    let mut buttons: Vec<MessageDialogButton> = handlers
        .iter()
        .zip(&ids)
        .map(|(handler, id)| MessageDialogButton {
            id: *id,
            label: handler.name.clone(),
            is_default: handler.is_default,
            is_cancel: false,
            spec: None,
        })
        .collect();
    buttons.push(MessageDialogButton {
        id: WidgetId::new("choose-handler:cancel"),
        label: "Cancel".to_string(),
        is_default: false,
        is_cancel: true,
        spec: None,
    });
    let chosen = services.show_message_dialog(MessageDialogOptions {
        title: "Open With…".to_string(),
        body: path.display().to_string(),
        buttons,
        severity: None,
    });
    Ok(chosen.and_then(|chosen| {
        ids.iter()
            .position(|id| *id == chosen)
            .map(|i| handlers[i].clone())
    }))
}

#[cfg(all(test, feature = "tui", unix, not(target_os = "macos")))]
mod tests {
    use super::*;
    use crate::backend::BackendError;

    #[test]
    fn parse_gio_mime_output_extracts_default_first_then_registered() {
        let stdout = "Default application for \u{2018}text/plain\u{2019}: gedit.desktop\n\
Registered applications:\n\
\tgedit.desktop\n\
\tnano.desktop\n\
Recommended applications:\n\
\tgedit.desktop\n";
        let apps = parse_gio_mime_output(stdout);
        assert_eq!(
            apps.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
            ["gedit.desktop", "nano.desktop"]
        );
        assert!(apps[0].is_default, "the default id must sort first");
        assert!(!apps[1].is_default);
    }

    #[test]
    fn parse_gio_mime_output_on_unparseable_text_is_empty_not_a_panic() {
        assert!(parse_gio_mime_output("nothing recognizable here\n").is_empty());
    }

    #[test]
    fn parse_desktop_entry_name_reads_the_desktop_entry_sections_name() {
        let contents = "[Desktop Entry]\nType=Application\nName=GNU Nano\nExec=nano %F\n\
\n[Desktop Action NewWindow]\nName=Not this one\n";
        assert_eq!(
            parse_desktop_entry_name(contents),
            Some("GNU Nano".to_string())
        );
    }

    #[test]
    fn parse_desktop_entry_name_is_none_without_a_name_key() {
        assert_eq!(
            parse_desktop_entry_name("[Desktop Entry]\nType=Application\n"),
            None
        );
    }

    /// Real end-to-end delegation through [`list_handlers`]/[`open_with`],
    /// with `$PATH` redirected (same guarded, always-restored technique
    /// [`super::super::open_with::open_with_default_tests`] uses) to a
    /// directory holding stub `xdg-mime`/`gio` scripts this test controls
    /// — deterministic regardless of whether a real desktop environment
    /// is installed on the host running this test.
    #[test]
    fn list_handlers_and_open_with_delegate_through_a_real_path_stub() {
        let _guard = crate::platform::open_with::PATH_OVERRIDE_TEST_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());

        let tmp = tempfile::tempdir().expect("tempdir");
        let apps_dir = tmp.path().join("applications");
        std::fs::create_dir_all(&apps_dir).expect("create applications dir");
        std::fs::write(
            apps_dir.join("stub-editor.desktop"),
            "[Desktop Entry]\nType=Application\nName=Stub Editor\nExec=stub-editor %F\n",
        )
        .expect("write stub desktop entry");

        let bin_dir = tmp.path().join("bin");
        std::fs::create_dir_all(&bin_dir).expect("create bin dir");
        std::fs::write(bin_dir.join("xdg-mime"), "#!/bin/sh\necho text/plain\n")
            .expect("write xdg-mime stub");
        std::fs::write(
            bin_dir.join("gio"),
            "#!/bin/sh\n\
if [ \"$1\" = \"mime\" ]; then\n\
  printf 'Default application for \u{2018}%s\u{2019}: stub-editor.desktop\\n' \"$2\"\n\
  printf 'Registered applications:\\n'\n\
  printf '\\tstub-editor.desktop\\n'\n\
  exit 0\n\
fi\n\
if [ \"$1\" = \"launch\" ]; then\n\
  case \"$2\" in\n\
    /*) : ;;\n\
    *) exit 1 ;;\n\
  esac\n\
  [ -f \"$2\" ] || exit 1\n\
  exit 0\n\
fi\n\
exit 1\n",
        )
        .expect("write gio stub");
        for name in ["xdg-mime", "gio"] {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(bin_dir.join(name), std::fs::Permissions::from_mode(0o755))
                .expect("chmod +x stub");
        }

        let _restore_path = RestoreEnv::capture("PATH");
        std::env::set_var("PATH", &bin_dir);
        let _restore_data_dirs = RestoreEnv::capture("XDG_DATA_DIRS");
        std::env::set_var("XDG_DATA_DIRS", tmp.path());

        let scratch = tmp.path().join("scratch.txt");
        std::fs::write(&scratch, b"hi").expect("write scratch file");

        let apps = list_handlers(&scratch).expect("the stubbed tools must answer");
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].id, "stub-editor.desktop");
        assert_eq!(apps[0].name, "Stub Editor");
        assert!(apps[0].is_default);

        assert_eq!(open_with(&scratch, "stub-editor.desktop"), Ok(()));
    }

    #[test]
    fn list_handlers_reports_unsupported_when_no_opener_tool_is_installed() {
        let _guard = crate::platform::open_with::PATH_OVERRIDE_TEST_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let empty_dir = tempfile::tempdir().expect("tempdir");
        let _restore_path = RestoreEnv::capture("PATH");
        std::env::set_var("PATH", empty_dir.path());

        let scratch = empty_dir.path().join("scratch.txt");
        std::fs::write(&scratch, b"hi").expect("write scratch file");
        assert_eq!(list_handlers(&scratch), Err(BackendError::Unsupported));
    }

    /// Pins the bug the real `gio launch` check caught: without resolving
    /// `handler_id` to an absolute `.desktop` path first, `open_with` would
    /// hand `gio` a bare id it can't load and still report `Ok(())` because
    /// only the spawn result (not the launched process's exit) was checked.
    /// No matching `.desktop` file installed must now surface as an honest
    /// `Err`, not a silent no-op.
    #[test]
    fn open_with_reports_platform_failure_when_no_handler_matches() {
        let _guard = crate::platform::open_with::PATH_OVERRIDE_TEST_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let tmp = tempfile::tempdir().expect("tempdir");
        let _restore_data_dirs = RestoreEnv::capture("XDG_DATA_DIRS");
        std::env::set_var("XDG_DATA_DIRS", tmp.path());

        let scratch = tmp.path().join("scratch.txt");
        std::fs::write(&scratch, b"hi").expect("write scratch file");

        let err = open_with(&scratch, "no-such-handler.desktop")
            .expect_err("a handler id with no installed .desktop file must not resolve to Ok");
        assert!(
            matches!(err, BackendError::PlatformFailure { .. }),
            "unresolved handler ids report PlatformFailure, not a silent Ok: {err:?}"
        );
    }

    /// The freedesktop.org desktop-id rule: a `-` in the id stands for the
    /// path separator between an `applications/` subdirectory and the file
    /// — [`linux_resolve_desktop_file`] must walk into `org.gnome/` to find
    /// `org.gnome-gedit.desktop`, not just look for that literal filename at
    /// the top level.
    #[test]
    fn linux_resolve_desktop_file_finds_a_nested_subdirectory_id() {
        let _guard = crate::platform::open_with::PATH_OVERRIDE_TEST_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let tmp = tempfile::tempdir().expect("tempdir");
        let nested_dir = tmp.path().join("applications").join("org.gnome");
        std::fs::create_dir_all(&nested_dir).expect("create nested applications dir");
        std::fs::write(
            nested_dir.join("gedit.desktop"),
            "[Desktop Entry]\nType=Application\nName=gedit\nExec=gedit %F\n",
        )
        .expect("write nested desktop entry");

        let _restore_data_dirs = RestoreEnv::capture("XDG_DATA_DIRS");
        std::env::set_var("XDG_DATA_DIRS", tmp.path());

        assert_eq!(
            linux_resolve_desktop_file("org.gnome-gedit.desktop"),
            Some(nested_dir.join("gedit.desktop"))
        );
        assert_eq!(linux_resolve_desktop_file("no-such-id.desktop"), None);
    }

    /// RAII guard restoring one process-wide environment variable this
    /// test temporarily overrides, even on panic-unwind — same
    /// always-restore, drop-guard posture this module's sibling
    /// `open_with_default_tests::RestorePath` already uses for `$PATH`.
    struct RestoreEnv {
        name: &'static str,
        previous: Option<std::ffi::OsString>,
    }

    impl RestoreEnv {
        fn capture(name: &'static str) -> Self {
            Self {
                name,
                previous: std::env::var_os(name),
            }
        }
    }

    impl Drop for RestoreEnv {
        fn drop(&mut self) {
            match self.previous.take() {
                Some(value) => std::env::set_var(self.name, value),
                None => std::env::remove_var(self.name),
            }
        }
    }
}
