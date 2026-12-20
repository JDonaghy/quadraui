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
///   D-Bus leg gives) and searches the on-disk `hicolor` icon theme for
///   a matching PNG. `thumbnail_for_path` reads the freedesktop.org
///   thumbnail cache (`~/.cache/thumbnails/{large,normal}/
///   <md5(file://URI)>.png`) directly, falling back to GIO's own
///   `thumbnail::path` attribute in case some other component already
///   generated one outside that path. Neither leg *generates* a fresh
///   content thumbnail (no thumbnailer daemon is spawned) — a cache
///   miss is reported honestly as `Unsupported` rather than faked.
/// - **Windows**: not yet implemented on any backend —
///   `SHGetFileInfoW`/`IShellItemImageFactory` need a correctness check
///   against a real Windows host this crate's non-Windows CI can't give
///   (see `AGENT_REFERENCE.md`'s win-GUI testing note); both fall
///   through to the trait's own `Unsupported` default until that
///   follow-on lands.
///
/// Every platform's generator is wrapped by [`cached`] with a
/// `(path, size, kind, mtime)` cache: a repeat call for the same file at
/// the same size reuses the previous bytes as long as the file's mtime
/// hasn't moved, rather than re-shelling-out or re-reading the cache
/// directory each time.
#[cfg(any(feature = "tui", feature = "macos", feature = "gtk"))]
use std::collections::HashMap;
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
    qlmanage_thumbnail(path, size)
}

#[cfg(all(
    target_os = "macos",
    any(feature = "tui", feature = "macos", feature = "gtk")
))]
fn generate_thumbnail(path: &Path, size: u32) -> Option<Vec<u8>> {
    qlmanage_thumbnail(path, size)
}

/// `qlmanage -t -s <size> -o <scratch dir> <path>` — Quick Look's CLI
/// thumbnail generator, which doubles as macOS's by-type icon view for a
/// file with no richer preview. Writes `<scratch dir>/<file name>.png`
/// (`qlmanage`'s own naming convention: original file name, `.png`
/// appended); read back and the scratch directory removed either way.
#[cfg(all(
    target_os = "macos",
    any(feature = "tui", feature = "macos", feature = "gtk")
))]
fn qlmanage_thumbnail(path: &Path, size: u32) -> Option<Vec<u8>> {
    let dir = scratch_dir("qlthumb");
    std::fs::create_dir_all(&dir).ok()?;

    let status = std::process::Command::new("qlmanage")
        .arg("-t")
        .arg("-s")
        .arg(size.max(1).to_string())
        .arg("-o")
        .arg(&dir)
        .arg(path)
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

/// How long [`qlmanage_thumbnail`] waits for `qlmanage` before giving up.
/// Without a login session (a launchd daemon, an ssh shell with no
/// WindowServer access) Quick Look can stall instead of exiting, and a
/// stalled icon lookup must degrade to `Unsupported`, not block the UI.
#[cfg(all(
    target_os = "macos",
    any(feature = "tui", feature = "macos", feature = "gtk")
))]
const QLMANAGE_DEADLINE: std::time::Duration = std::time::Duration::from_secs(10);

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

#[cfg(all(unix, not(target_os = "macos"), any(feature = "tui", feature = "gtk")))]
fn generate_icon(path: &Path, size: u32) -> Option<Vec<u8>> {
    let raw = gio_info_attribute(path, "standard::icon")?;
    let names = themed_icon_candidate_names(&raw);
    hicolor_icon_png(&names, size)
}

#[cfg(all(unix, not(target_os = "macos"), any(feature = "tui", feature = "gtk")))]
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
#[cfg(all(unix, not(target_os = "macos"), any(feature = "tui", feature = "gtk")))]
fn gio_info_attribute(path: &Path, attribute: &str) -> Option<String> {
    let output = std::process::Command::new("gio")
        .arg("info")
        .arg("-a")
        .arg(attribute)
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
#[cfg(all(unix, not(target_os = "macos"), any(feature = "tui", feature = "gtk")))]
fn themed_icon_candidate_names(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty() && !name.contains('*'))
        .map(str::to_string)
        .collect()
}

/// Searches the on-disk `hicolor` icon theme (the one theme every
/// freedesktop-compliant desktop ships, per the icon theme
/// specification's own fallback rule) for a PNG matching one of `names`,
/// preferring the bucket size closest to `size`. Only PNG is considered:
/// an SVG-only hit would need a rasterizer this crate doesn't carry, so
/// it is skipped in favor of the caller's own `Unsupported` degrade
/// rather than silently returning nothing better explained.
#[cfg(all(unix, not(target_os = "macos"), any(feature = "tui", feature = "gtk")))]
fn hicolor_icon_png(names: &[String], size: u32) -> Option<Vec<u8>> {
    if names.is_empty() {
        return None;
    }

    let mut base_dirs = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        base_dirs.push(PathBuf::from(home).join(".local/share/icons"));
    }
    base_dirs.push(PathBuf::from("/usr/local/share/icons"));
    base_dirs.push(PathBuf::from("/usr/share/icons"));

    let mut sizes = [16u32, 22, 24, 32, 48, 64, 96, 128, 256];
    sizes.sort_by_key(|&candidate| (i64::from(candidate) - i64::from(size)).abs());

    for base in &base_dirs {
        let theme_dir = base.join("hicolor");
        for candidate_size in sizes {
            for context in ["mimetypes", "places", "devices", "apps"] {
                let dir = theme_dir
                    .join(format!("{candidate_size}x{candidate_size}"))
                    .join(context);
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
#[cfg(all(unix, not(target_os = "macos"), any(feature = "tui", feature = "gtk")))]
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
#[cfg(all(unix, not(target_os = "macos"), any(feature = "tui", feature = "gtk")))]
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
    fn hicolor_icon_png_returns_none_for_no_candidate_names() {
        assert_eq!(hicolor_icon_png(&[], 32), None);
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

    /// Real end-to-end exercise of the `gio info` + on-disk `hicolor`
    /// theme leg, the Linux/BSD counterpart to
    /// [`icon_for_path_of_a_txt_file_returns_real_nonempty_png_bytes`]
    /// above. Whether a bare `.txt` file resolves to a themed icon
    /// depends on the `gio` CLI tool and a populated `hicolor` theme
    /// both being present on the host — true on a desktop-flavored CI
    /// image, not guaranteed on a minimal container — so a miss skips
    /// rather than fails, the same posture
    /// `gtk::services::clipboard_image_html_file_list_and_clear_round_trip`
    /// takes for a headless display session.
    #[cfg(all(unix, not(target_os = "macos")))]
    #[allow(clippy::print_stderr)]
    #[test]
    fn icon_for_path_of_a_txt_file_returns_real_nonempty_png_bytes_when_available() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("quadraui-3103-c.txt");
        std::fs::write(&file, b"hello, file icons").expect("write fixture");

        match icon_for_path(&file, 64) {
            Ok(ImageSource::Bytes(bytes)) => {
                assert!(!bytes.is_empty(), "expected non-empty themed PNG bytes")
            }
            Err(BackendError::Unsupported) => eprintln!(
                "skipping: no `gio` CLI tool or no matching hicolor icon in this environment"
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
