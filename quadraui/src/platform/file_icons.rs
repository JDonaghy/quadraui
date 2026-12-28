// ─────────────────────────────────────────────────────────────────────
// icon_for_path / thumbnail_for_path
// ─────────────────────────────────────────────────────────────────────

/// The shared implementation behind `PlatformServices::icon_for_path` /
/// `thumbnail_for_path` on every backend that has one: the TUI degrade
/// (the desktop session underneath a terminal keeps its own icon theme
/// and thumbnail cache, the same reasoning
/// [`super::reveal::reveal_in_file_manager`]'s doc gives for shelling out
/// to that session instead of returning a blanket placeholder) and the
/// native macOS (`macos::services::MacPlatformServices`) and GTK
/// (`gtk::services::GtkPlatformServices`) backends, which call through to
/// the exact same functions rather than re-deriving the lookup.
///
/// - **macOS**: both resolve through [`qlmanage_thumbnail`] — Quick
///   Look's command-line front end (`qlmanage -t`), the CLI door onto
///   the same `QLThumbnailGenerator`/`NSWorkspace` icon machinery used
///   here instead of linking AppKit directly (same "reach for the CLI
///   door instead of linking a framework" trade
///   [`super::reveal::reveal_in_file_manager`]'s own macOS leg makes —
///   true for the TUI degrade, and kept for the native macOS backend
///   too rather than giving it a second, AppKit-linked implementation of
///   the same lookup).
/// - **Linux/BSD**: `icon_for_path` resolves a by-type themed icon name
///   via `gio info -a standard::icon` (the `gio` CLI tool, not the
///   linked `gio` crate — shelling out keeps one implementation for both
///   the TUI degrade, which has no `gio` to link, and the native GTK
///   backend, same reasoning [`super::reveal::reveal_in_file_manager`]'s
///   D-Bus leg gives) and searches the user's *active* GTK icon theme
///   (`gsettings get org.gnome.desktop.interface icon-theme`) for a
///   matching PNG, walking that theme's `index.theme` `Inherits=` chain
///   down to `hicolor` — the one theme every freedesktop-compliant
///   desktop ships, used as the final fallback when the active theme is
///   unknown or doesn't resolve. Each theme's own `index.theme`
///   `Directories=` list drives which subdirectories are searched (not a
///   hard-coded `NxN/<context>` layout), because a theme like Mint-X
///   nests by `<context>/<size>/` rather than hicolor's `<size>/<context>/`.
///   `thumbnail_for_path` reads the freedesktop.org
///   thumbnail cache (`~/.cache/thumbnails/{large,normal}/
///   <md5(file://URI)>.png`) directly, falling back to GIO's own
///   `thumbnail::path` attribute in case some other component already
///   generated one outside that path. Neither leg *generates* a fresh
///   content thumbnail (no thumbnailer daemon is spawned) — a cache
///   miss is reported honestly as `Unsupported` rather than faked.
/// - **Windows**: not handled by this shared module at all — Win-GUI
///   has no desktop session underneath it to shell a CLI tool out to,
///   so `win::services::win_icon_for_path`/`win_thumbnail_for_path`
///   call `SHGetFileInfoW`/`IShellItemImageFactory::GetImage` directly
///   instead, decoding the returned `HICON`/`HBITMAP` via GDI's
///   `GetDIBits` (see those functions' own docs).
///
/// Every platform's generator is wrapped by [`cached`] with a
/// `(path, size, kind, mtime)` cache: a repeat call for the same file at
/// the same size reuses the previous bytes as long as the file's mtime
/// hasn't moved, rather than re-shelling-out or re-reading the cache
/// directory each time.
#[cfg(any(feature = "tui", feature = "macos", feature = "gtk"))]
use std::collections::HashMap;
#[cfg(all(
    unix,
    not(target_os = "macos"),
    any(feature = "tui", feature = "gtk", feature = "macos")
))]
use std::collections::HashSet;
#[cfg(any(feature = "tui", feature = "macos", feature = "gtk"))]
use std::path::{Path, PathBuf};
#[cfg(any(feature = "tui", feature = "macos", feature = "gtk"))]
use std::sync::{Mutex, OnceLock};
#[cfg(any(feature = "tui", feature = "macos", feature = "gtk"))]
use std::time::SystemTime;

#[cfg(any(feature = "tui", feature = "macos", feature = "gtk"))]
use crate::backend::{BackendError, ServiceResult};
#[cfg(any(feature = "tui", feature = "macos", feature = "gtk"))]
use crate::primitives::image::ImageSource;

/// Which of the two seams a cache entry belongs to — a by-type icon and
/// a by-content thumbnail for the same path/size are never the same
/// bytes, so they key separately even though they share one cache map.
#[cfg(any(feature = "tui", feature = "macos", feature = "gtk"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Icon,
    Thumbnail,
}

#[cfg(any(feature = "tui", feature = "macos", feature = "gtk"))]
struct CacheEntry {
    mtime: Option<SystemTime>,
    bytes: Vec<u8>,
}

#[cfg(any(feature = "tui", feature = "macos", feature = "gtk"))]
type CacheKey = (PathBuf, u32, Kind);

#[cfg(any(feature = "tui", feature = "macos", feature = "gtk"))]
fn cache_store() -> &'static Mutex<HashMap<CacheKey, CacheEntry>> {
    static CACHE: OnceLock<Mutex<HashMap<CacheKey, CacheEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The OS's own by-type icon for `path` — backs
/// `PlatformServices::icon_for_path` on the TUI, macOS and GTK backends.
#[cfg(any(feature = "tui", feature = "macos", feature = "gtk"))]
pub(crate) fn icon_for_path(path: &Path, size: u32) -> ServiceResult<ImageSource> {
    cached(path, size, Kind::Icon, generate_icon)
}

/// A content preview of `path` — backs
/// `PlatformServices::thumbnail_for_path` on the TUI, macOS and GTK
/// backends.
#[cfg(any(feature = "tui", feature = "macos", feature = "gtk"))]
pub(crate) fn thumbnail_for_path(path: &Path, size: u32) -> ServiceResult<ImageSource> {
    cached(path, size, Kind::Thumbnail, generate_thumbnail)
}

/// Shared cache/dispatch behind [`icon_for_path`]/[`thumbnail_for_path`]:
/// looks up `(path, size, kind)` against the current mtime first, and
/// only calls `generate` (the per-platform leg) on a miss or a stale
/// entry. `generate` returning `None` (platform has no leg, or every
/// leg came up empty) is reported as [`BackendError::Unsupported`] —
/// never a fabricated success.
#[cfg(any(feature = "tui", feature = "macos", feature = "gtk"))]
fn cached(
    path: &Path,
    size: u32,
    kind: Kind,
    generate: fn(&Path, u32) -> Option<Vec<u8>>,
) -> ServiceResult<ImageSource> {
    // A path that doesn't exist at all is reported `Unsupported`
    // immediately, without ever calling `generate`: on macOS, handing a
    // nonexistent path to `qlmanage` doesn't fail fast, it hangs waiting
    // on a Quick Look server round trip that never resolves, which would
    // otherwise turn a routine "no such file" into an indefinite block.
    let metadata = std::fs::metadata(path).ok();
    if metadata.is_none() {
        return Err(BackendError::Unsupported);
    }
    let mtime = metadata.and_then(|m| m.modified().ok());
    let key: CacheKey = (path.to_path_buf(), size, kind);

    if let Some(bytes) = {
        let guard = cache_store().lock().unwrap_or_else(|p| p.into_inner());
        guard
            .get(&key)
            .filter(|entry| entry.mtime == mtime)
            .map(|entry| entry.bytes.clone())
    } {
        return Ok(ImageSource::Bytes(bytes));
    }

    match generate(path, size).filter(|bytes| !bytes.is_empty()) {
        Some(bytes) => {
            let mut guard = cache_store().lock().unwrap_or_else(|p| p.into_inner());
            guard.insert(
                key,
                CacheEntry {
                    mtime,
                    bytes: bytes.clone(),
                },
            );
            Ok(ImageSource::Bytes(bytes))
        }
        None => Err(BackendError::Unsupported),
    }
}

/// A scratch directory under the OS temp dir, unique per call —
/// [`qlmanage_thumbnail`]'s own output directory, built the same
/// `pid`-plus-nanoseconds way `crash.rs`'s test fixtures build theirs so
/// two concurrent calls (or two calls in quick succession) never collide.
#[cfg(all(
    target_os = "macos",
    any(feature = "tui", feature = "macos", feature = "gtk")
))]
fn scratch_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!("quadraui-{tag}-{}-{nanos}", std::process::id()))
}

#[cfg(all(
    target_os = "macos",
    any(feature = "tui", feature = "macos", feature = "gtk")
))]
fn generate_icon(path: &Path, size: u32) -> Option<Vec<u8>> {
    qlmanage_thumbnail(path, size, true)
}

#[cfg(all(
    target_os = "macos",
    any(feature = "tui", feature = "macos", feature = "gtk")
))]
fn generate_thumbnail(path: &Path, size: u32) -> Option<Vec<u8>> {
    qlmanage_thumbnail(path, size, false)
}

/// `qlmanage -t [-i] -s <size> -o <scratch dir> -- <path>` — Quick
/// Look's CLI thumbnail generator. `icon_only` adds `-i`, which asks for
/// the file type's icon rather than a content preview — what
/// [`generate_icon`] wants, as distinct from [`generate_thumbnail`]'s
/// real content preview; without it `qlmanage` renders the file's actual
/// contents when it can, which is the wrong picture for a by-type icon
/// lookup. Writes `<scratch dir>/<file name>.png` (`qlmanage`'s own
/// naming convention: original file name, `.png` appended); read back
/// and the scratch directory removed either way.
///
/// A plain folder is turned away before `qlmanage` ever runs: Quick Look
/// has no content generator for one, and asking `qlmanage -t` for one
/// doesn't fail fast — it stalls for the full [`QLMANAGE_DEADLINE`] every
/// single time, the most common way a file browser's repeated
/// `icon_for_path` calls end up paying that wait on every folder row. A
/// package directory ([`is_package_directory`]: `.app`, `.bundle`,
/// `.rtfd`, `.xcodeproj`, an iWork/Photos library, …) is not turned away —
/// Quick Look does generate icons and thumbnails for those, so skipping it
/// here would make every bundle `Unsupported` for a file browser host.
#[cfg(all(
    target_os = "macos",
    any(feature = "tui", feature = "macos", feature = "gtk")
))]
fn qlmanage_thumbnail(path: &Path, size: u32, icon_only: bool) -> Option<Vec<u8>> {
    if path.is_dir() && !is_package_directory(path) {
        return None;
    }

    let dir = scratch_dir("qlthumb");
    std::fs::create_dir_all(&dir).ok()?;

    let mut command = std::process::Command::new("qlmanage");
    command.arg("-t");
    if icon_only {
        command.arg("-i");
    }
    command
        .arg("-s")
        .arg(size.max(1).to_string())
        .arg("-o")
        .arg(&dir)
        .arg("--")
        .arg(path);
    let status = command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()
        .and_then(wait_with_deadline);

    let bytes = status.filter(|s| s.success()).and_then(|_| {
        let mut out_name = path.file_name()?.to_os_string();
        out_name.push(".png");
        std::fs::read(dir.join(out_name)).ok()
    });

    let _ = std::fs::remove_dir_all(&dir);
    bytes
}

/// Whether `path` (already known to be a directory) is a macOS package or
/// bundle rather than a plain folder — `.app`, `.bundle`, `.rtfd`,
/// `.pages`/`.key`/`.numbers`, `.xcodeproj`, `.photoslibrary` and the
/// like. Quick Look generates real icons and thumbnails for these, so
/// [`qlmanage_thumbnail`]'s plain-folder short-circuit must not catch
/// them. Two cheap, file-system-only checks stand in for asking
/// LaunchServices whether the UTI is a package: a filename extension (every
/// package type above has one, and a plain folder named without one is the
/// common case this guards), or an `.app`/`.framework`/`.bundle`-shaped
/// directory's own `Contents/Info.plist` or `Contents/PkgInfo` marker for
/// a package that for some reason carries no extension.
#[cfg(all(
    target_os = "macos",
    any(feature = "tui", feature = "macos", feature = "gtk")
))]
fn is_package_directory(path: &Path) -> bool {
    path.extension().is_some()
        || path.join("Contents/Info.plist").is_file()
        || path.join("Contents/PkgInfo").is_file()
}

/// How long [`qlmanage_thumbnail`] waits for `qlmanage` before giving up.
/// Without a login session (a launchd daemon, an ssh shell with no
/// WindowServer access) Quick Look can stall instead of exiting, and a
/// stalled icon lookup must degrade to `Unsupported`, not block the UI.
/// The same stall shows up with a live session too, for any content type
/// with no installed Quick Look generator (an unrecognized or generic
/// binary, for instance): `qlmanage` hands the request to `quicklookd`'s
/// generic-icon fallback, and that XPC round trip can simply never
/// return. A real generation — every case this module's own tests expect
/// to succeed — completes in well under a second, so this deadline stays
/// short rather than matching how long a legitimate generation is ever
/// expected to take: it exists only to bound the stalled case, which
/// [`qlmanage_thumbnail`]'s directory short-circuit already removes for
/// the single most common instance of it.
#[cfg(all(
    target_os = "macos",
    any(feature = "tui", feature = "macos", feature = "gtk")
))]
const QLMANAGE_DEADLINE: std::time::Duration = std::time::Duration::from_secs(2);

/// Waits for `child` up to [`QLMANAGE_DEADLINE`], killing it past that.
/// `None` when it timed out or its status could not be read.
#[cfg(all(
    target_os = "macos",
    any(feature = "tui", feature = "macos", feature = "gtk")
))]
fn wait_with_deadline(mut child: std::process::Child) -> Option<std::process::ExitStatus> {
    let deadline = std::time::Instant::now() + QLMANAGE_DEADLINE;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

#[cfg(all(
    unix,
    not(target_os = "macos"),
    any(feature = "tui", feature = "gtk", feature = "macos")
))]
fn generate_icon(path: &Path, size: u32) -> Option<Vec<u8>> {
    let raw = gio_info_attribute(path, "standard::icon")?;
    let names = themed_icon_candidate_names(&raw);
    themed_icon_png(&names, size)
}

#[cfg(all(
    unix,
    not(target_os = "macos"),
    any(feature = "tui", feature = "gtk", feature = "macos")
))]
fn generate_thumbnail(path: &Path, size: u32) -> Option<Vec<u8>> {
    if let Some(cached) = freedesktop_cached_thumbnail(path, size) {
        return Some(cached);
    }
    // Secondary leg: GIO's own metadata store, in case some other
    // component (a file manager, a GVfs daemon) already attached a
    // thumbnail path there outside the standard cache root.
    let reported = gio_info_attribute(path, "thumbnail::path")?;
    std::fs::read(reported).ok()
}

/// Runs `gio info -a <attribute> <path>` (the `gio` CLI tool from
/// `glib2.0-bin`, not the linked `gio` crate — see this module's own
/// doc) and parses the `<attribute>: <value>` line out of its output.
/// `None` on a missing attribute, a missing `gio` binary, or a non-zero
/// exit (e.g. the path doesn't exist).
#[cfg(all(
    unix,
    not(target_os = "macos"),
    any(feature = "tui", feature = "gtk", feature = "macos")
))]
fn gio_info_attribute(path: &Path, attribute: &str) -> Option<String> {
    let output = std::process::Command::new("gio")
        .arg("info")
        .arg("-a")
        .arg(attribute)
        .arg("--")
        .arg(path)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let prefix = format!("{attribute}:");
    text.lines().find_map(|line| {
        let value = line.trim().strip_prefix(&prefix)?.trim();
        (!value.is_empty()).then(|| value.to_string())
    })
}

/// Splits `gio info`'s comma-separated themed-icon-name list (e.g.
/// `"text-x-generic, text-x-generic-symbolic"`) into concrete candidate
/// names, dropping any glob-shaped fallback entry GLib renders with a
/// `*` (there is no file on disk literally named `text-*.png`).
#[cfg(all(
    unix,
    not(target_os = "macos"),
    any(feature = "tui", feature = "gtk", feature = "macos")
))]
fn themed_icon_candidate_names(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty() && !name.contains('*'))
        .map(str::to_string)
        .collect()
}

/// The base directories a freedesktop icon theme is looked up under, in
/// the icon theme specification's own search order: the user's own
/// `$HOME/.icons` and `.local/share/icons` ahead of the system-wide
/// `/usr/local/share/icons` and `/usr/share/icons`.
#[cfg(all(
    unix,
    not(target_os = "macos"),
    any(feature = "tui", feature = "gtk", feature = "macos")
))]
fn icon_theme_base_dirs() -> Vec<PathBuf> {
    let mut base_dirs = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        base_dirs.push(home.join(".icons"));
        base_dirs.push(home.join(".local/share/icons"));
    }
    base_dirs.push(PathBuf::from("/usr/local/share/icons"));
    base_dirs.push(PathBuf::from("/usr/share/icons"));
    base_dirs
}

/// The user's active GTK icon theme name (`gsettings get
/// org.gnome.desktop.interface icon-theme`), unquoted. `None` when
/// `gsettings` is missing, fails, or the desktop simply doesn't use it
/// (not every freedesktop session is GNOME-derived) — the caller falls
/// back to `hicolor` either way.
#[cfg(all(
    unix,
    not(target_os = "macos"),
    any(feature = "tui", feature = "gtk", feature = "macos")
))]
fn active_icon_theme_name() -> Option<String> {
    let output = std::process::Command::new("gsettings")
        .arg("get")
        .arg("org.gnome.desktop.interface")
        .arg("icon-theme")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let name = text.trim().trim_matches('\'').trim_matches('"').trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// `index.theme`'s content for `theme`, read from the first `base_dirs`
/// entry that has it — a theme's own files are expected to live under
/// one base dir, so the first hit is authoritative.
#[cfg(all(
    unix,
    not(target_os = "macos"),
    any(feature = "tui", feature = "gtk", feature = "macos")
))]
fn read_theme_index(base_dirs: &[PathBuf], theme: &str) -> Option<String> {
    base_dirs
        .iter()
        .find_map(|base| std::fs::read_to_string(base.join(theme).join("index.theme")).ok())
}

/// The value of `key=` inside `index.theme` text's `[section]` block, the
/// minimal bit of the desktop entry / INI format this module's lookups
/// need (`Inherits=` from `[Icon Theme]`, `Size=`/`Context=` from each
/// directory's own section).
#[cfg(all(
    unix,
    not(target_os = "macos"),
    any(feature = "tui", feature = "gtk", feature = "macos")
))]
fn index_theme_value(index_text: &str, section: &str, key: &str) -> Option<String> {
    let prefix = format!("{key}=");
    let mut in_section = false;
    for line in index_text.lines() {
        let line = line.trim();
        if let Some(name) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            in_section = name == section;
            continue;
        }
        if in_section {
            if let Some(value) = line.strip_prefix(&prefix) {
                return Some(value.trim().to_string());
            }
        }
    }
    None
}

/// The theme's own search chain, per the icon theme specification's
/// inheritance rule: `theme` first, then each theme named in its
/// `Inherits=` line (recursively), skipping a theme already visited so a
/// cyclic `Inherits=` can't loop forever. `hicolor` — the one theme every
/// freedesktop-compliant desktop ships — is appended at the end when the
/// chain doesn't already reach it, so a theme with no (or an unresolved)
/// `Inherits=` still falls back to it.
#[cfg(all(
    unix,
    not(target_os = "macos"),
    any(feature = "tui", feature = "gtk", feature = "macos")
))]
fn icon_theme_search_chain(base_dirs: &[PathBuf], start: &str) -> Vec<String> {
    let mut chain = Vec::new();
    let mut seen = HashSet::new();
    let mut stack = vec![start.to_string()];
    while let Some(theme) = stack.pop() {
        if !seen.insert(theme.clone()) {
            continue;
        }
        chain.push(theme.clone());
        if let Some(index_text) = read_theme_index(base_dirs, &theme) {
            if let Some(inherits) = index_theme_value(&index_text, "Icon Theme", "Inherits") {
                let parents: Vec<String> = inherits
                    .split(',')
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .map(str::to_string)
                    .collect();
                // Pushed in reverse so the first-listed parent is popped
                // (and therefore searched) first.
                for parent in parents.into_iter().rev() {
                    stack.push(parent);
                }
            }
        }
    }
    if !chain.iter().any(|theme| theme == "hicolor") {
        chain.push("hicolor".to_string());
    }
    chain
}

/// `theme`'s own `Directories=` list from its `index.theme`, each paired
/// with that subdirectory's own `Size=` — the layout a theme actually
/// declares (hicolor nests `<size>/<context>/`, Mint-X nests
/// `<context>/<size>/`; both are just entries in this list) rather than a
/// layout this module assumes. Sorted by distance from `size` so the
/// closest bucket is tried first.
#[cfg(all(
    unix,
    not(target_os = "macos"),
    any(feature = "tui", feature = "gtk", feature = "macos")
))]
fn theme_directories_by_distance(index_text: &str, size: u32) -> Vec<String> {
    let Some(directories) = index_theme_value(index_text, "Icon Theme", "Directories") else {
        return Vec::new();
    };
    let mut entries: Vec<(String, u32)> = directories
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .filter_map(|name| {
            let dir_size = index_theme_value(index_text, name, "Size")?
                .parse::<u32>()
                .ok()?;
            Some((name.to_string(), dir_size))
        })
        .collect();
    entries.sort_by_key(|(_, dir_size)| (i64::from(*dir_size) - i64::from(size)).abs());
    entries.into_iter().map(|(name, _)| name).collect()
}

/// Searches the user's active icon theme — and, failing that, every
/// theme it inherits from down to `hicolor` — for a PNG matching one of
/// `names`, per the icon theme specification's lookup algorithm. Only
/// PNG is considered: an SVG-only hit would need a rasterizer this crate
/// doesn't carry, so it is skipped in favor of the caller's own
/// `Unsupported` degrade rather than silently returning nothing better
/// explained.
#[cfg(all(
    unix,
    not(target_os = "macos"),
    any(feature = "tui", feature = "gtk", feature = "macos")
))]
fn themed_icon_png(names: &[String], size: u32) -> Option<Vec<u8>> {
    if names.is_empty() {
        return None;
    }

    let base_dirs = icon_theme_base_dirs();
    let start = active_icon_theme_name().unwrap_or_else(|| "hicolor".to_string());
    for theme in icon_theme_search_chain(&base_dirs, &start) {
        let Some(index_text) = read_theme_index(&base_dirs, &theme) else {
            continue;
        };
        let directories = theme_directories_by_distance(&index_text, size);
        for base in &base_dirs {
            for directory in &directories {
                let dir = base.join(&theme).join(directory);
                for name in names {
                    if let Ok(bytes) = std::fs::read(dir.join(format!("{name}.png"))) {
                        if !bytes.is_empty() {
                            return Some(bytes);
                        }
                    }
                }
            }
        }
    }

    // Legacy flat layout (no theme, no size buckets) some distributions
    // still populate for a handful of well-known names.
    for name in names {
        if let Ok(bytes) =
            std::fs::read(PathBuf::from("/usr/share/pixmaps").join(format!("{name}.png")))
        {
            if !bytes.is_empty() {
                return Some(bytes);
            }
        }
    }
    None
}

/// Reads an existing entry from the freedesktop.org thumbnail cache
/// (`~/.cache/thumbnails/{large,normal}/<md5(file://URI)>.png`) without
/// generating one: this leg never spawns a thumbnailer daemon, so a
/// cache miss here means "nothing has thumbnailed this file yet", not
/// "this file has no thumbnail" — the caller's secondary `gio info` leg
/// and, failing that, an honest `Unsupported` cover that case.
#[cfg(all(
    unix,
    not(target_os = "macos"),
    any(feature = "tui", feature = "gtk", feature = "macos")
))]
fn freedesktop_cached_thumbnail(path: &Path, size: u32) -> Option<Vec<u8>> {
    let uri = super::reveal::path_to_file_uri(path)?;
    let digest = md5_hex(uri.as_bytes());
    let home = std::env::var_os("HOME")?;
    // The spec's two standard buckets: 128px "normal", 256px "large".
    let bucket = if size > 128 { "large" } else { "normal" };
    let candidate = PathBuf::from(home)
        .join(".cache/thumbnails")
        .join(bucket)
        .join(format!("{digest}.png"));
    std::fs::read(candidate).ok()
}

/// Minimal RFC 1321 MD5 — [`freedesktop_cached_thumbnail`]'s only use,
/// to compute the spec-mandated cache-file-name digest without pulling
/// in a dedicated crate for one non-cryptographic hash (the thumbnail
/// spec uses MD5 purely as a stable file-name scheme, not for anything
/// security-sensitive). Hand-rolled the same way
/// [`super::reveal::path_to_file_uri`]'s percent-encoding is: a small,
/// fully-specified, easily test-vector-checked algorithm, same posture
/// as that function's own doc.
#[cfg(all(
    unix,
    not(target_os = "macos"),
    any(feature = "tui", feature = "gtk", feature = "macos")
))]
fn md5_hex(input: &[u8]) -> String {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5,
        9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10,
        15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];

    let mut a0: u32 = 0x67452301;
    let mut b0: u32 = 0xefcdab89;
    let mut c0: u32 = 0x98badcfe;
    let mut d0: u32 = 0x10325476;

    let bit_len = (input.len() as u64).wrapping_mul(8);
    let mut msg = input.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_le_bytes());

    for chunk in msg.chunks(64) {
        let mut m = [0u32; 16];
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            m[i] = u32::from_le_bytes([word[0], word[1], word[2], word[3]]);
        }

        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = if i < 16 {
                ((b & c) | (!b & d), i)
            } else if i < 32 {
                ((d & b) | (!d & c), (5 * i + 1) % 16)
            } else if i < 48 {
                (b ^ c ^ d, (3 * i + 5) % 16)
            } else {
                (c ^ (b | !d), (7 * i) % 16)
            };
            let f = f.wrapping_add(a).wrapping_add(K[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }

        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }

    let mut out = String::with_capacity(32);
    for word in [a0, b0, c0, d0] {
        for byte in word.to_le_bytes() {
            out.push_str(&format!("{byte:02x}"));
        }
    }
    out
}

#[cfg(all(not(unix), any(feature = "tui", feature = "macos", feature = "gtk")))]
fn generate_icon(_path: &Path, _size: u32) -> Option<Vec<u8>> {
    None
}

#[cfg(all(not(unix), any(feature = "tui", feature = "macos", feature = "gtk")))]
fn generate_thumbnail(_path: &Path, _size: u32) -> Option<Vec<u8>> {
    None
}

#[cfg(all(test, any(feature = "tui", feature = "macos", feature = "gtk")))]
mod tests {
    use super::*;

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn md5_hex_matches_known_test_vectors() {
        assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            md5_hex(b"The quick brown fox jumps over the lazy dog"),
            "9e107d9d372bb6826bd81d3542a419d6"
        );
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn themed_icon_candidate_names_drops_glob_fallback_entries() {
        assert_eq!(
            themed_icon_candidate_names("text-*, text-x-generic, text-*-symbolic"),
            vec!["text-x-generic".to_string()]
        );
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn themed_icon_png_returns_none_for_no_candidate_names() {
        assert_eq!(themed_icon_png(&[], 32), None);
    }

    /// `icon_theme_search_chain` always reaches `hicolor`, even for a
    /// theme name that resolves to no `index.theme` at all (an
    /// unconfigured desktop, or a theme name this host doesn't have
    /// installed) — the specification's required final fallback.
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn icon_theme_search_chain_always_reaches_hicolor() {
        let base_dirs = icon_theme_base_dirs();
        let chain = icon_theme_search_chain(&base_dirs, "quadraui-3103-no-such-theme");
        assert_eq!(chain.last().map(String::as_str), Some("hicolor"));
    }

    /// `index_theme_value` reads a specific `[section]`'s `key=value`
    /// line and ignores same-named keys in other sections — the exact
    /// shape `icon_theme_search_chain`/`theme_directories_by_distance`
    /// depend on to not confuse `[Icon Theme]`'s `Inherits=` with some
    /// directory section's own unrelated keys.
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn index_theme_value_reads_only_the_named_section() {
        let text = "[Icon Theme]\nInherits=Adwaita,hicolor\n\n[16x16/mimetypes]\nSize=16\nContext=MimeTypes\n";
        assert_eq!(
            index_theme_value(text, "Icon Theme", "Inherits").as_deref(),
            Some("Adwaita,hicolor")
        );
        assert_eq!(
            index_theme_value(text, "16x16/mimetypes", "Size").as_deref(),
            Some("16")
        );
        assert_eq!(index_theme_value(text, "16x16/mimetypes", "Inherits"), None);
    }

    /// Real end-to-end exercise of the `qlmanage` leg. Quick Look needs a
    /// login session; a headless runner (launchd daemon, ssh shell with
    /// no WindowServer access) gets no output, so a miss skips rather
    /// than fails, the same posture the Linux/BSD `gio` test below takes.
    #[cfg(target_os = "macos")]
    #[allow(clippy::print_stderr)]
    #[test]
    fn icon_for_path_of_a_txt_file_returns_real_nonempty_png_bytes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("quadraui-3103-a.txt");
        std::fs::write(&file, b"hello, file icons").expect("write fixture");

        match icon_for_path(&file, 64) {
            Ok(ImageSource::Bytes(bytes)) => assert!(
                !bytes.is_empty(),
                "expected non-empty PNG bytes from qlmanage"
            ),
            Err(BackendError::Unsupported) => {
                eprintln!("skipping: qlmanage produced no icon in this session")
            }
            other => panic!("unexpected result: {other:?}"),
        }
    }

    /// See [`icon_for_path_of_a_txt_file_returns_real_nonempty_png_bytes`]
    /// for why a `qlmanage` miss skips rather than fails.
    #[cfg(target_os = "macos")]
    #[allow(clippy::print_stderr)]
    #[test]
    fn thumbnail_for_path_of_a_txt_file_returns_real_nonempty_png_bytes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("quadraui-3103-b.txt");
        std::fs::write(&file, b"hello, file thumbnails").expect("write fixture");

        match thumbnail_for_path(&file, 64) {
            Ok(ImageSource::Bytes(bytes)) => assert!(
                !bytes.is_empty(),
                "expected non-empty PNG bytes from qlmanage"
            ),
            Err(BackendError::Unsupported) => {
                eprintln!("skipping: qlmanage produced no thumbnail in this session")
            }
            other => panic!("unexpected result: {other:?}"),
        }
    }

    /// Calling [`icon_for_path`] for several distinct paths in a row —
    /// a plain file, a plain directory, and a generic/unrecognized file
    /// with no installed Quick Look generator — must never pay the
    /// pre-fix ~10s `qlmanage` stall on any of them: the plain-directory
    /// short-circuits before `qlmanage` ever runs, and every other case is
    /// bounded by [`QLMANAGE_DEADLINE`], now a couple of seconds rather
    /// than ten. Regression coverage for every lookup after the first
    /// silently turning into a multi-second block.
    #[cfg(target_os = "macos")]
    #[test]
    fn icon_for_path_for_several_distinct_paths_in_a_row_each_returns_promptly() {
        let dir = tempfile::tempdir().expect("tempdir");
        let text_file = dir.path().join("quadraui-3799-a.txt");
        std::fs::write(&text_file, b"hello, repeated icon lookups").expect("write fixture");
        let sub_dir = dir.path().join("quadraui-3799-subdir");
        std::fs::create_dir(&sub_dir).expect("create fixture dir");
        let generic_file = dir.path().join("quadraui-3799-b.quadraui-test-ext");
        std::fs::write(&generic_file, [0u8, 1, 2, 3]).expect("write fixture");

        // Generous relative to `QLMANAGE_DEADLINE` (a legitimate
        // generation completes in well under a second) but far below the
        // old 10s-per-call stall this guards against.
        let bound = QLMANAGE_DEADLINE + std::time::Duration::from_secs(1);

        for path in [&text_file, &sub_dir, &generic_file, &text_file] {
            let start = std::time::Instant::now();
            let result = icon_for_path(path, 32);
            let elapsed = start.elapsed();
            assert!(
                elapsed < bound,
                "icon_for_path({path:?}) took {elapsed:?}, expected under {bound:?}"
            );
            // Any outcome is acceptable here (a real icon, or `Unsupported`
            // when this session's `qlmanage` truly has nothing for the
            // path) -- only the timing is under test.
            let _ = result;
        }
    }

    /// [`is_package_directory`] must separate a plain folder from a
    /// bundle-shaped one by filename extension and by the
    /// `Contents/Info.plist`/`Contents/PkgInfo` markers alone, with no
    /// dependency on `qlmanage` or a login session.
    #[cfg(target_os = "macos")]
    #[test]
    fn is_package_directory_identifies_known_bundle_shapes() {
        let dir = tempfile::tempdir().expect("tempdir");

        let plain_folder = dir.path().join("quadraui-3799-plain");
        std::fs::create_dir(&plain_folder).expect("create fixture dir");
        assert!(!is_package_directory(&plain_folder));

        let app_bundle = dir.path().join("quadraui-3799-fixture.app");
        std::fs::create_dir(&app_bundle).expect("create fixture dir");
        assert!(is_package_directory(&app_bundle));

        let rtfd = dir.path().join("quadraui-3799-fixture.rtfd");
        std::fs::create_dir(&rtfd).expect("create fixture dir");
        assert!(is_package_directory(&rtfd));

        let no_extension_bundle = dir.path().join("quadraui-3799-no-extension-bundle");
        std::fs::create_dir_all(no_extension_bundle.join("Contents")).expect("create fixture");
        std::fs::write(
            no_extension_bundle.join("Contents").join("Info.plist"),
            b"<plist/>",
        )
        .expect("write fixture");
        assert!(is_package_directory(&no_extension_bundle));
    }

    /// A bundle-shaped directory must not be caught by
    /// [`qlmanage_thumbnail`]'s plain-folder short-circuit: Quick Look
    /// does generate icons for an app bundle, and a file browser asking
    /// for one must get real bytes back, not `Unsupported`. Skips rather
    /// than fails when the fixture app isn't present or this session's
    /// `qlmanage` has nothing for it, the same posture as
    /// [`icon_for_path_of_a_txt_file_returns_real_nonempty_png_bytes`].
    #[cfg(target_os = "macos")]
    #[allow(clippy::print_stderr)]
    #[test]
    fn icon_for_path_of_an_app_bundle_returns_real_nonempty_png_bytes() {
        let candidates = [
            "/System/Applications/Calculator.app",
            "/Applications/Safari.app",
        ];
        let Some(app) = candidates.iter().map(Path::new).find(|p| p.is_dir()) else {
            eprintln!("skipping: no fixture app bundle present on this host");
            return;
        };

        match icon_for_path(app, 64) {
            Ok(ImageSource::Bytes(bytes)) => assert!(
                !bytes.is_empty(),
                "expected non-empty PNG bytes from qlmanage for {app:?}"
            ),
            Err(BackendError::Unsupported) => {
                eprintln!("skipping: qlmanage produced no icon for {app:?} in this session")
            }
            other => panic!("unexpected result: {other:?}"),
        }
    }

    /// Whether a theme [`themed_icon_png`] would search (the active
    /// theme, its `Inherits=` chain and hicolor) has a PNG named after
    /// one of `names` anywhere in its tree, used only to
    /// tell a genuinely icon-less host (no `gio`, or a minimal container
    /// with no icon theme data installed at all) apart from a host that
    /// *does* have the data but [`themed_icon_png`]'s theme/inheritance
    /// walk failed to find it, which is the bug this test guards against.
    #[cfg(all(unix, not(target_os = "macos")))]
    fn any_installed_theme_has_icon(names: &[String]) -> bool {
        fn walk(dir: &Path, names: &[String], depth: u32) -> bool {
            if depth > 4 {
                return false;
            }
            let Ok(entries) = std::fs::read_dir(dir) else {
                return false;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if walk(&path, names, depth + 1) {
                        return true;
                    }
                } else if path.extension().is_some_and(|ext| ext == "png") {
                    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                        if names.iter().any(|name| name == stem) {
                            return true;
                        }
                    }
                }
            }
            false
        }

        let base_dirs = icon_theme_base_dirs();
        let start = active_icon_theme_name().unwrap_or_else(|| "hicolor".to_string());
        let chain = icon_theme_search_chain(&base_dirs, &start);
        base_dirs
            .iter()
            .any(|base| chain.iter().any(|theme| walk(&base.join(theme), names, 0)))
            || walk(Path::new("/usr/share/pixmaps"), names, 0)
    }

    /// Real end-to-end exercise of the `gio info` + active-icon-theme
    /// leg, the Linux/BSD counterpart to
    /// [`icon_for_path_of_a_txt_file_returns_real_nonempty_png_bytes`]
    /// above. A host with no `gio` CLI tool and no icon theme data at
    /// all (a minimal container) has nothing to test against, so that
    /// case skips. But once `gio` reports themed-icon candidate names
    /// *and* one of them exists as a PNG somewhere under an installed
    /// theme, [`icon_for_path`] must find it — an `Unsupported` result
    /// in that case is a real miss in the theme/inheritance walk, not an
    /// environment gap, so it fails rather than skips.
    #[cfg(all(unix, not(target_os = "macos")))]
    #[allow(clippy::print_stderr)]
    #[test]
    fn icon_for_path_of_a_txt_file_returns_real_nonempty_png_bytes_when_available() {
        // `handlers`' tests repoint `PATH`/`XDG_DATA_DIRS` process-wide
        // under this lock; holding it keeps `gio` and the theme walk on
        // the real environment.
        #[cfg(feature = "tui")]
        let _env_guard = crate::platform::open_with::PATH_OVERRIDE_TEST_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("quadraui-3103-c.txt");
        std::fs::write(&file, b"hello, file icons").expect("write fixture");

        let Some(raw) = gio_info_attribute(&file, "standard::icon") else {
            eprintln!("skipping: no `gio` CLI tool in this environment");
            return;
        };
        let names = themed_icon_candidate_names(&raw);
        let icon_installed = any_installed_theme_has_icon(&names);

        match icon_for_path(&file, 64) {
            Ok(ImageSource::Bytes(bytes)) => {
                assert!(!bytes.is_empty(), "expected non-empty themed PNG bytes")
            }
            Err(BackendError::Unsupported) if !icon_installed => {
                eprintln!("skipping: no installed icon theme has any of {names:?} on this host")
            }
            Err(BackendError::Unsupported) => panic!(
                "gio reported candidate names {names:?} and an installed theme has one of \
                 them, but icon_for_path still returned Unsupported — the active theme's \
                 index.theme Directories=/Inherits= walk missed it"
            ),
            other => panic!("unexpected result: {other:?}"),
        }
    }

    /// Real end-to-end exercise of [`freedesktop_cached_thumbnail`]:
    /// writes a PNG at the exact path the freedesktop.org thumbnail
    /// spec names for this test's own fixture file (`md5(file://URI)`,
    /// under the real `$HOME` the test process already runs with — no
    /// env var mutated, so this is safe alongside other tests running in
    /// parallel), then checks [`thumbnail_for_path`] reads it back
    /// rather than falling through to the `gio info` secondary leg or
    /// `Unsupported`.
    #[cfg(all(unix, not(target_os = "macos")))]
    #[allow(clippy::print_stderr)]
    #[test]
    fn thumbnail_for_path_reads_an_existing_freedesktop_cache_entry() {
        // `handlers`' tests repoint `PATH`/`XDG_DATA_DIRS` process-wide
        // under this lock; holding it keeps `gio` and the theme walk on
        // the real environment.
        #[cfg(feature = "tui")]
        let _env_guard = crate::platform::open_with::PATH_OVERRIDE_TEST_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let Some(home) = std::env::var_os("HOME") else {
            eprintln!("skipping: no $HOME in this environment");
            return;
        };

        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("quadraui-3103-d.txt");
        std::fs::write(&file, b"hello, file thumbnails").expect("write fixture");

        let uri = super::super::reveal::path_to_file_uri(&file).expect("file uri");
        let digest = md5_hex(uri.as_bytes());
        let cache_dir = PathBuf::from(home).join(".cache/thumbnails/normal");
        std::fs::create_dir_all(&cache_dir).expect("thumbnail cache dir");
        let cache_entry = cache_dir.join(format!("{digest}.png"));
        let fake_png = b"\x89PNG\r\n\x1a\nquadraui-3103-fixture".to_vec();
        std::fs::write(&cache_entry, &fake_png).expect("write cache entry");

        let result = thumbnail_for_path(&file, 64);
        let _ = std::fs::remove_file(&cache_entry);

        assert_eq!(result, Ok(ImageSource::Bytes(fake_png)));
    }

    #[test]
    fn a_missing_path_reports_unsupported_rather_than_panicking() {
        let missing = std::env::temp_dir().join("quadraui-3103-does-not-exist.txt");
        assert_eq!(icon_for_path(&missing, 32), Err(BackendError::Unsupported));
        assert_eq!(
            thumbnail_for_path(&missing, 32),
            Err(BackendError::Unsupported)
        );
    }

    #[test]
    fn repeat_calls_reuse_the_cached_bytes_until_the_file_changes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("quadraui-3103-cache.bin");
        std::fs::write(&file, b"v1").expect("write fixture");

        fn generate_once(_path: &Path, _size: u32) -> Option<Vec<u8>> {
            CALLS.with(|c| *c.borrow_mut() += 1);
            Some(vec![1, 2, 3])
        }
        thread_local! {
            static CALLS: std::cell::RefCell<u32> = const { std::cell::RefCell::new(0) };
        }

        let key_kind = Kind::Icon;
        let first = cached(&file, 16, key_kind, generate_once);
        let second = cached(&file, 16, key_kind, generate_once);
        assert_eq!(first, Ok(ImageSource::Bytes(vec![1, 2, 3])));
        assert_eq!(second, Ok(ImageSource::Bytes(vec![1, 2, 3])));
        assert_eq!(CALLS.with(|c| *c.borrow()), 1, "second call hit the cache");
    }
}
