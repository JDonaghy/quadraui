//! Default `PlatformServices` impl for the TUI backend.
//!
//! Clipboard writes go out on **three** legs: `arboard` (local desktop
//! clipboard), OSC 52 (terminal clipboard via escape sequence), and a
//! native command-line tool (`wl-copy` / `xclip` / `xsel`). OSC 52
//! covers SSH and tmux, where arboard cannot reach the host clipboard.
//! The native-tool leg covers the opposite gap: a local X11
//! session running *inside* an outer tmux, where arboard can fail to
//! own the X `CLIPBOARD` selection and OSC 52 is dropped unless both
//! tmux and the outer terminal are configured to pass it through.
//! Shelling out to the same tool `xclip -o` would use to read the
//! selection sidesteps both failure modes. All three legs are
//! best-effort and run independently — a leg that fails (tool absent,
//! no display, no tty) is silently skipped.
//!
//! ### tmux
//!
//! Inside tmux a bare OSC 52 sequence only reaches the outer terminal
//! when `set -g set-clipboard on` is configured (with `external`/`off`
//! tmux drops or swallows the application's sequence). To cover the
//! other common config, when `$TMUX` is set we *also* emit a copy
//! wrapped in tmux's DCS passthrough (`ESC P tmux ; … ESC \`), which
//! tmux forwards verbatim to the outer terminal when `allow-passthrough
//! on` is set. Emitting both is harmless: each config consumes the form
//! it understands and ignores the other.
//!
//! **User-facing companion: [`docs/CLIPBOARD.md`].** It carries the tmux
//! `~/.tmux.conf` snippets, the `set-clipboard external` trap, the
//! Shift-drag mouse-selection caveat, the OSC 52 payload cap, and a
//! troubleshooting order for "the status bar said `Copied:` but nothing
//! was copied". Point bug reports there rather than at this
//! module comment — none of it is diagnosable from inside the process.
//!
//! [`docs/CLIPBOARD.md`]: https://github.com/JDonaghy/quadraui/blob/develop/quadraui/docs/CLIPBOARD.md
//!
//! `send_notification` is a genuine best-effort degrade, not a no-op
//! stub — see "Notifications" below. `open_url` is
//! genuinely implemented too; see "URL opening" below.
//!
//! ## Dialogs
//!
//! A terminal has no native file picker, directory chooser, or alert
//! facility, so `show_file_open_dialog`, `show_file_save_dialog`,
//! `show_folder_open_dialog`, and `show_message_dialog` all drive a real
//! in-canvas widget ([`crate::compose::FilePicker`] /
//! [`crate::compose::FolderPicker`] /
//! [`crate::compose::MessageDialog`]) through a **nested
//! draw-and-read loop**: draw one frame, block for the next input event,
//! feed it to the widget, repeat until it resolves. This is the TUI
//! counterpart of `GtkPlatformServices::pump_until_ready`
//! (`crate::gtk::services`) — GTK nests `glib::MainContext::iteration`,
//! TUI nests its own crossterm poll/read/redraw cycle, since a terminal
//! has no separate native event loop to pump; blocking synchronously on
//! `crossterm::event::read()` inside `&self` is the direct equivalent.
//!
//! [`Self::run_nested_dialog_loop`] needs somewhere to paint — a shared
//! handle onto the live [`ratatui::Terminal`], wired once by
//! [`super::run::run_with`] via [`Self::set_dialog_surface`] (mirroring
//! `GtkPlatformServices::set_window`'s "`None` until wired" shape) —
//! and something to poll for events. The latter is **not** wired through
//! the same mechanism: production always reads real crossterm input
//! directly (no plumbing needed — `crossterm::event::poll`/`read` are
//! free functions reachable from anywhere in this crate), while a test
//! seeds [`Self::scripted_dialog_events`] via
//! [`Self::queue_dialog_events`] (also reachable through
//! [`crate::tui::testing::TuiDriver::queue_dialog_events`] for tests
//! outside this crate) so the whole round trip — real
//! `FilePicker`/`FolderPicker`/`MessageDialog`
//! input handling, real `TuiBackend` paint — is exercised with **no** live
//! terminal, purely against `ratatui::backend::TestBackend` (see this
//! module's own `dialog_tests` for the PlatformServices-level round trips
//! this makes possible: file-open confirms a path, file-open cancels,
//! file-save confirms a typed name, file-save seeds an initial filename,
//! folder-open confirms a path, folder-open cancels, message-dialog
//! resolves a button, message-dialog Escape resolves the cancel button,
//! and an exhausted scripted queue still resolves rather than hanging).
//!
//! The one thing this nested loop cannot do without help is share the
//! *live* runner's `Terminal` instance — using a second, independently
//! constructed `Terminal` for the dialog would desync ratatui's internal
//! diff cache from the physical screen the moment control returns to the
//! live runner (cells whose post-dialog content happens to match
//! pre-dialog content would never be repainted, leaving stale dialog
//! pixels on screen indefinitely). `set_dialog_surface` exists
//! specifically to avoid that: the live runner and the nested dialog
//! loop draw through the *same* `Rc<RefCell<Terminal<..>>>`, so the
//! diff cache always reflects exactly what was last written, dialog
//! frames included.
//!
//! None of this flips `BackendCaps::file_dialogs` / `::folder_dialogs` /
//! `::native_dialogs` to `true` on `TuiBackend`: those flags mean a real
//! **native** OS dialog, which a terminal physically cannot show, no
//! matter how faithful the in-canvas replacement is. Callers that care
//! only about getting a real path or button choice back, rather than
//! about the dialog being OS-native, can ignore the flag and just call
//! the method.
//!
//! ## `shell.*` parity (issues #956, #1092) — every method now genuinely real
//!
//! All four of #956's methods are genuinely implemented here, not no-op
//! stubs: `beep` (BEL, a terminal's only notification channel — full
//! support, arguably more honest than any other backend's), and
//! `move_to_trash` (delegates to [`crate::desktop::move_to_trash`] — the
//! cross-platform `trash` crate needs only a filesystem, not a live
//! desktop session, so TUI gets it too). `open_path` delegates to
//! [`crate::desktop::open_with_default`] — `xdg-open`/`open`
//! on Unix, `ShellExecuteW` on Windows, best-effort either way (see
//! [`TuiPlatformServices::open_path`]'s own doc). `reveal_in_file_manager`
//! used to be the one exception, an unconditional
//! `Err(BackendError::Unsupported)` — a terminal genuinely has no
//! file-manager *window* of its own, but per this crate's *Cross-backend
//! portability commitment* that conflated "TUI has no window chrome" with
//! "TUI can't ask the desktop session it's running inside to open one",
//! which is exactly the same reasoning `open_url_result` (issue #969,
//! below) already applied to launching a browser. Issue #1092 closes that
//! gap: [`TuiPlatformServices::reveal_in_file_manager`] now delegates to
//! [`crate::desktop::reveal_in_file_manager`] — `open -R` on macOS,
//! `ShellExecuteW`-driven Explorer `/select,` on Windows, and
//! `org.freedesktop.FileManager1.ShowItems` over D-Bus (falling back to
//! opening the parent directory) on Linux/BSD — and only reports
//! `Unsupported` when that degrade itself can't reach anything (see that
//! function's own doc for the full per-platform story).
//!
//! ## Notifications
//!
//! Exactly one delivery leg reaches the user per [`Self::send_notification`]
//! call — which one is decided by [`terminal_renders_notification_osc`], a
//! `$TERM`/`$TERM_PROGRAM` allow-list of terminals actually known to render
//! the OSC 9/777 escapes below, not by whether a write merely *succeeded*.
//! A write to `/dev/tty` or stdout succeeds on almost any terminal with a
//! controlling tty regardless of whether that terminal renders the escape
//! it was handed, so gating on write success alone would silently stop
//! delivering to the (large) set of terminals — stock macOS Terminal.app,
//! xterm, most VTE forks — that have a writable tty but no OSC 9/777
//! support, with [`Self::send_notification`] still reporting `Ok(())`.
//!
//! 1. **OSC 9 / OSC 777** ([`emit_notification_osc`]), only when
//!    [`terminal_renders_notification_osc`] recognizes the current
//!    terminal — two escape sequences a capable terminal renders as a
//!    native notification with no desktop session involved at all: OSC 9
//!    (iTerm2's "Growl-style" extension, also understood by kitty and
//!    WezTerm) and OSC 777 (rxvt-unicode's `notify` extension, also
//!    understood by several VTE-based terminals). Written to exactly one
//!    target — `/dev/tty` on Unix when it opens (reaches the real
//!    terminal even when stdout is redirected to a file or pipe),
//!    otherwise stdout. `n`'s title/body are stripped of raw control
//!    characters first ([`strip_control_chars`]) — an attacker- or
//!    content-derived title containing another `ESC` could otherwise
//!    break out of the intended sequence and inject arbitrary further
//!    escapes into a capable-but-not-bulletproof terminal, the same class
//!    of bug issue #969's review caught in `open_url_via`'s OSC 8
//!    fallback.
//! 2. **Native command-line notifier** — tried whenever step 1 wasn't:
//!    the terminal isn't on the allow-list, or it is but the escape
//!    write itself still failed (no `/dev/tty`, stdout not writable):
//!    [`crate::desktop::tui_macos_notify_command`] (`osascript -e
//!    'display notification …'` on macOS, built from
//!    [`crate::desktop::display_notification_script`] — shared text with
//!    `macos::services::MacPlatformServices::send_notification`'s own
//!    real implementation, see that function's doc for the AppleScript
//!    shape and why only `n.is_silent()` of #955's four `Notification`
//!    fields has anywhere to go) or
//!    [`crate::desktop::tui_notify_send_command`] (`notify-send` on
//!    Linux/BSD, threading [`Notification::tag`] through
//!    [`crate::desktop::notification_request_id`] as the
//!    `x-canonical-private-synchronous` replace hint — see that
//!    function's doc). Both are split into pure, unspawned command
//!    builders — same shape as [`crate::desktop::reveal_in_file_manager`]'s
//!    per-platform commands below — specifically so a test can assert on
//!    the constructed argv without spawning anything. Neither exists as
//!    a stock Windows Terminal fallback: Windows Terminal sets
//!    `$WT_SESSION`, which [`terminal_renders_notification_osc`] also
//!    recognizes, so the escape leg alone already covers it.
//!
//! The native leg is itself silent on failure (tool absent, no display) —
//! a caller with no way to distinguish "delivered" from "silently
//! dropped" once both legs have been tried is
//! [`Self::send_notification`]'s honest ceiling on a terminal with
//! neither facility, not a regression this degrade introduces. `Err` is
//! reserved for a write that didn't even reach a writable target; a
//! terminal that silently ignores a well-formed escape it doesn't
//! understand still gets `Ok(())` — the same "no further fallback to
//! earn an honest `Unsupported` from" reasoning `BackendCaps::notifications`'s
//! own doc gives for why this capability bit stays `false` regardless.
//!
//! **`TuiBackend::backend_caps().notifications` stays `false`** despite
//! this real implementation — see that method's doc
//! (`crate::tui::backend`) for the full reasoning. Short version:
//! [`crate::compose::notification::notify_or_toast`] treats `true` as a
//! license to skip its guaranteed in-canvas `Toast` degrade, and both
//! legs above are silent-fail on a very ordinary TUI host (vanilla
//! terminal, headless/CI container — no OSC support, no
//! `notify-send`/`osascript` on `$PATH`). Reporting `true` would let a
//! caller trade a guaranteed, visible toast for a coin flip that can
//! deliver nothing at all with no way to tell. This method is still
//! reachable directly for a caller that wants the best-effort native/OSC
//! attempt on purpose — the capability flag only gates
//! `notify_or_toast`'s automatic choice, not this method's availability.
//!
//! ## URL opening
//!
//! Before this issue, `open_url` was `fn open_url(&self, _url: &str) {}`
//! and its #949 `open_url_result` twin unconditionally answered
//! `Err(BackendError::Unsupported)` — detectable, per #949, but still not
//! *functional*. Per this crate's *Cross-backend portability commitment*,
//! `Unsupported` is reserved for what a terminal is physically missing (a
//! tray icon, a dock badge); a terminal session on a desktop can launch a
//! browser perfectly well, so that answer was never earned.
//!
//! [`TuiPlatformServices::open_url_result`] first validates `url` through
//! [`crate::desktop::validate_open_url`] — the backend-neutral seam every
//! `PlatformServices::open_url` implementation is meant to run its input
//! through before handing it to a platform opener, so a bare executable
//! path or app-bundle `file:` URL is rejected with
//! `Err(BackendError::Unsupported)` instead of being launched. Once a
//! `url` passes that check, this method tries, in order:
//!
//! 1. **The platform opener** ([`crate::desktop::try_open_with_default`],
//!    issue #1087 — originally this module's own `try_platform_opener`,
//!    `build_url_opener_command`, and hand-written `ShellExecuteW` FFI
//!    declaration, now the one implementation shared with
//!    `macos::services`/`win::services`), reached without ever going
//!    through a shell: `open`/`xdg-open` on macOS/Linux/BSD (`execve`,
//!    never a shell, so the URL is never re-parsed for metacharacters —
//!    lifted from vimcode's `open_url_in_browser`,
//!    `src/core/engine/mod.rs`, per this issue rather than reinvented,
//!    since vimcode#945 deletes that hand-rolled copy once this fix
//!    lands), or `ShellExecuteW` directly via a minimal hand-written FFI
//!    declaration on Windows — **not** vimcode's `cmd /c start "" <url>`,
//!    and not a `std::process::Command` at all. A first pass of this fix
//!    lifted vimcode's `cmd /c start` leg verbatim; review caught that
//!    `cmd.exe`, once spawned, re-parses its own command-line text and
//!    treats `&`/`|`/`^`/`%` as metacharacters regardless of how the
//!    argument was quoted for `CreateProcess` — an ordinary URL with a
//!    query string (`?q=foo&run=bar`) or a crafted one can split into
//!    multiple commands (CWE-78). `ShellExecuteW` hands the string
//!    straight to the registered "open" handler with no shell in
//!    between. See [`crate::desktop::open_with_default`]'s own doc for
//!    the full rationale.
//! 2. **An OSC 8 hyperlink** ([`emit_osc8_hyperlink`]), when the opener
//!    itself fails to spawn/execute (headless box, no desktop session,
//!    opener binary missing) — written to both stdout and (Unix)
//!    `/dev/tty`, the same dual-write reliability reasoning
//!    [`TuiClipboard::write_text`]'s OSC 52 leg already uses. A capable
//!    terminal renders the URL as a clickable link even though nothing
//!    was launched on the user's behalf. Skipped entirely — falling
//!    straight through to step 3 — when `url` contains a raw control
//!    character: the OSC 8 sequence embeds `url` verbatim between two
//!    `ESC` introducers, so an unescaped `ESC` (or other control byte) in
//!    an attacker- or content-derived URL could break out of the intended
//!    sequence and inject arbitrary further terminal escapes into a
//!    capable-but-not-bulletproof emulator. Real URLs never contain an
//!    unencoded control character (RFC 3986 requires percent-encoding),
//!    so this costs nothing for a legitimate URL.
//! 3. Only when *both* legs fail (or are skipped) — the opener won't
//!    launch **and** either `url` has a control character or neither
//!    stdout nor `/dev/tty` accepts a write — does this report
//!    `Err(BackendError::Unsupported)`: a genuinely earned answer for a
//!    genuinely headless environment, not an assumed one. `open_url`
//!    itself stays the infallible wrapper `open_url_result`'s doc already
//!    describes (D-009 seam 2): same behavior, discarded result.
//!
//! ## Displays
//!
//! `displays` is also genuinely implemented, not a stub: one
//! [`crate::backend::Display`] whose bounds are `crossterm::terminal::size()`
//! — the honest "one display = the terminal cell grid" degrade, not
//! `Unsupported`. `cursor_screen_point` stays `Unsupported`: a terminal
//! has no synchronous cursor-position query at all. See
//! [`TuiPlatformServices::displays`]/
//! [`TuiPlatformServices::cursor_screen_point`]'s own docs.
//!
//! ## Auto-update
//!
//! `check_for_update` keeps the [`crate::update::UpdateService`] trait's
//! own `Unsupported` default: a terminal has no HTTP client or feed-polling
//! loop of its own, so this backend cannot discover an update itself.
//! [`TuiUpdateService::download_and_stage`] is the actual degrade: a host
//! that discovers an [`crate::update::UpdateInfo`] through its own feed
//! check (an update channel this seam deliberately leaves to the host —
//! see `update`'s module doc) and reports it through this backend's
//! `update_service().download_and_stage(&info)` gets an "update available:
//! …" line on [`crate::diagnostics`] before the same `Unsupported` every
//! other backend's default returns. `apply_on_quit` stays `Unsupported`
//! too: a terminal has no package format of its own to install into.
//!
//! ## Login items
//!
//! `login_item_enabled` and `set_login_item` both keep the trait's
//! `Unsupported` default on TUI, matching every other in-tree backend
//! that doesn't override either: a terminal has no OS login-item
//! registration of its own to query or mutate, so there is no honest
//! non-error answer for either — a faked-up `Ok(false)` would read as
//! "this app is not registered to start at login", which this backend
//! has no way to actually know (e.g. a cron/systemd-user entry could
//! still launch it out of band). See `login_item`'s module doc.
//!
//! ## Power-save blocking
//!
//! `begin_power_save_block`/`end_power_save_block` both keep the
//! trait's `Unsupported` default on TUI, matching every other in-tree
//! backend: a terminal has no sleep-inhibitor API to call into, and a
//! blocker id minted without ever asking the OS to stay awake is not a
//! truthful `Ok` — a caller needs to be able to tell "this backend
//! can't hold the machine awake" from "it did". See `power`'s module
//! doc.
//!
//! ## Recent documents / Dock menu
//!
//! `add_recent_document`, `clear_recent_documents`, `set_dock_menu`, and
//! `set_jump_list` all keep the trait's `Unsupported` default on TUI: a
//! terminal has no OS-level recent-documents list, Dock icon, or jump
//! list of its own, and a caller building one of these expects it to
//! eventually surface on a real Dock or taskbar — silently discarding
//! the call and reporting success would tell that caller a feature
//! exists here when it does not. `Unsupported` is the honest answer for
//! all four.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::backend::DrawsPrimitives;
use crate::backend::{
    Backend, BackendError, Clipboard, Display, FileDialogOptions, HandlerApp, MessageDialogChoice,
    MessageDialogOptions, Notification, PlatformServices, ServiceResult, SystemTheme, TrashItem,
};
use crate::compose::{
    FilePicker, FilePickerMode, FolderPicker, Handled, MessageDialog, MessageDialogState,
    PathPicker, PathPickerAction, PickerKind, PALETTE_CHROME_ROWS,
};
use crate::diagnostics;
use crate::event::{Point, Rect, UiEvent};
use crate::primitives::image::ImageSource;
use crate::tui::backend::TuiBackend;
use crate::tui::kitty_graphics::{base64_encode, tmux_passthrough_wrap};
use crate::update::{StagedUpdate, UpdateInfo, UpdateService};
use crate::{Key, Modifiers, NamedKey};

// ── Nested dialog loop ──────────────────────────────────────────────────────────

/// A paintable, sizeable surface a nested dialog loop can draw into —
/// implemented for any `ratatui::Terminal<B>`. Exists so
/// [`TuiPlatformServices`]'s dialog methods work identically against the
/// live runner's real `Terminal<CrosstermBackend<Stdout>>`-wrapping
/// backend and a test's in-memory `Terminal<TestBackend>`, without this
/// module naming either concrete ratatui backend type. See the module
/// doc's "Dialogs" section.
pub(crate) trait DialogSurface {
    /// Paint one frame, handing the raw `ratatui::Frame` to `paint`.
    /// Swallows a paint error (matching `TuiClipboard`'s established
    /// "best-effort, no propagation path" posture for `&self` methods)
    /// — [`TuiPlatformServices::run_nested_dialog_loop`] instead treats a
    /// `None` from [`Self::dialog_size`] as the signal to bail, since
    /// that failure mode (no controlling terminal) is the one this crate
    /// already has an honest-degrade story for (see
    /// `TuiPlatformServices::displays`'s doc).
    fn draw_dialog_frame(&mut self, paint: &mut dyn FnMut(&mut ratatui::Frame<'_>));
    /// The surface's current cell size, or `None` if it can't be
    /// determined.
    fn dialog_size(&self) -> Option<ratatui::layout::Size>;
}

impl<B: ratatui::backend::Backend> DialogSurface for ratatui::Terminal<B> {
    fn draw_dialog_frame(&mut self, paint: &mut dyn FnMut(&mut ratatui::Frame<'_>)) {
        let _ = self.draw(|frame| paint(frame));
    }

    fn dialog_size(&self) -> Option<ratatui::layout::Size> {
        ratatui::Terminal::size(self).ok()
    }
}

// ── Terminal suspend/resume ─────────────────────────────────────────────────

/// Leaves/restores the modes the live runner negotiated, so
/// [`TuiPlatformServices::run_in_terminal`] can hand the terminal to a child
/// process. Implemented in `tui::run` over the same live `Terminal`
/// [`DialogSurface`] shares (see this module's "Dialogs" doc).
pub(crate) trait TerminalSuspend {
    /// Leave raw mode, the alternate screen, mouse capture, bracketed
    /// paste, and any keyboard/mouse protocol enhancement this session
    /// pushed — so stdio looks like a normal, un-negotiated terminal to
    /// whatever reads/writes it next.
    fn suspend(&mut self) -> std::io::Result<()>;
    /// The reverse of [`Self::suspend`]: re-negotiate every mode this
    /// session had active before suspending, and force a full repaint on
    /// the next frame — the child was free to scribble over the whole
    /// screen.
    fn resume(&mut self) -> std::io::Result<()>;
}

/// Outcome of one step through [`TuiPlatformServices::run_nested_dialog_loop`].
enum NestedDialogStep<T> {
    /// The dialog resolved to a real value — stop looping and return it.
    Resolved(T),
    /// The dialog was dismissed with nothing to return — stop looping,
    /// report `None`.
    Cancelled,
    /// Internal state changed (or the event was irrelevant); keep going.
    Continue,
}

// ── OSC 52 support ────────────────────────────────────────────────────────────
//
// `base64_encode`/`tmux_passthrough_wrap` live in `tui::kitty_graphics`
// (imported above) — generic terminal escape-sequence plumbing shared
// with that module's Kitty graphics protocol encoding, not duplicated
// here.

/// Build the raw OSC 52 clipboard-write sequence for `text`:
/// `ESC ] 52 ; c ; <base64(text)> BEL` (ESC ] = OSC introducer; BEL
/// terminates).
fn osc52_sequence(text: &str) -> String {
    format!("\x1b]52;c;{}\x07", base64_encode(text.as_bytes()))
}

/// Emit an OSC 52 clipboard-write sequence for `text` to `writer`,
/// additionally emitting a tmux DCS-passthrough copy when `in_tmux`.
///
/// Terminal requirements:
/// - Most modern terminals (kitty, WezTerm, iTerm2, alacritty, xterm)
///   support OSC 52 by default.
/// - **tmux**: the bare sequence needs `set -g set-clipboard on`; the
///   passthrough copy (emitted when `in_tmux`) needs `allow-passthrough
///   on`. Emitting both covers either config.
/// - **screen**: not widely supported; falls back silently.
/// - **SSH**: works when the remote terminal supports OSC 52 passthrough
///   (most do).
///
/// **Payload size limits**: Many terminals cap the OSC 52 base64 payload
/// at roughly 74–100 KB of encoded data (≈ 55–75 KB of raw text) and
/// silently drop or truncate sequences that exceed it. Very large
/// selections may not reach the clipboard; no feedback is given when
/// this occurs.
pub(crate) fn emit_osc52_with(text: &str, in_tmux: bool, writer: &mut dyn std::io::Write) {
    let seq = osc52_sequence(text);
    let _ = writer.write_all(seq.as_bytes());
    if in_tmux {
        let _ = writer.write_all(tmux_passthrough_wrap(&seq).as_bytes());
    }
    let _ = writer.flush();
}

/// Emit OSC 52 for `text`, auto-detecting tmux from `$TMUX`. Thin
/// wrapper over [`emit_osc52_with`] used by production code; tests call
/// `emit_osc52_with` with an explicit `in_tmux` to stay independent of
/// the ambient environment.
pub(crate) fn emit_osc52_to(text: &str, writer: &mut dyn std::io::Write) {
    emit_osc52_with(text, std::env::var_os("TMUX").is_some(), writer);
}

// ── OSC 8 support ────────────────────────────────────────────────────────────

/// Build the OSC 8 hyperlink escape sequence for `url`, using `url` itself
/// as the visible link text: `ESC ]8;;<url> ESC \ <url> ESC ]8;; ESC \` —
/// the trailing empty-URL form closes the hyperlink span so terminal
/// output written afterwards isn't swept into the link.
fn osc8_hyperlink_sequence(url: &str) -> String {
    format!("\x1b]8;;{url}\x1b\\{url}\x1b]8;;\x1b\\")
}

/// Write an OSC 8 hyperlink for `url` to `writer`, reporting whether the
/// write (and flush) succeeded.
fn emit_osc8_hyperlink_to(url: &str, writer: &mut dyn std::io::Write) -> bool {
    let seq = osc8_hyperlink_sequence(url);
    writer
        .write_all(seq.as_bytes())
        .and_then(|()| writer.flush())
        .is_ok()
}

/// Emit an OSC 8 hyperlink for `url` to stdout and (Unix) `/dev/tty`,
/// mirroring [`emit_osc52_to`]'s "reach the controlling terminal even when
/// stdout is redirected" reasoning — the fallback leg of
/// [`TuiPlatformServices::open_url_result`] for when no
/// platform URL opener could be spawned. Returns `true` if *either* write
/// succeeded, `false` only when neither stream accepted anything — the
/// genuinely headless case that earns `Err(BackendError::Unsupported)`.
fn emit_osc8_hyperlink(url: &str) -> bool {
    // `|`, not `||`: both writes always run. A successful stdout write must
    // not short-circuit the `/dev/tty` one, because stdout may have been
    // redirected away from the terminal the user is actually looking at —
    // the whole reason this writes to both.
    let stdout_wrote = emit_osc8_hyperlink_to(url, &mut std::io::stdout());
    let tty_wrote = emit_osc8_hyperlink_to_tty(url);
    stdout_wrote | tty_wrote
}

/// The `/dev/tty` half of [`emit_osc8_hyperlink`], as a `cfg`-overloaded
/// pair (the same shape [`crate::desktop::unix_open_with_default_command`]
/// uses) rather than a `#[cfg(unix)]` statement inside the caller: an
/// inline `#[cfg(unix)]`
/// block forces the accumulator above to be `let mut`, which is then an
/// `unused_mut` **error** on Windows under CI's workspace-wide
/// `RUSTFLAGS: -D warnings` — a `cfg`-only failure invisible to a Unix
/// build of the identical source.
///
/// Reports whether the write reached the controlling terminal; a missing
/// or unopenable `/dev/tty` is simply `false`, never an error.
#[cfg(unix)]
fn emit_osc8_hyperlink_to_tty(url: &str) -> bool {
    match std::fs::OpenOptions::new().write(true).open("/dev/tty") {
        Ok(mut tty) => emit_osc8_hyperlink_to(url, &mut tty),
        Err(_) => false,
    }
}

/// Non-Unix: there is no `/dev/tty` to write a second copy to, so the
/// stdout leg in [`emit_osc8_hyperlink`] stands alone. See the `unix`
/// overload of this same function (above) for the shared doc.
#[cfg(not(unix))]
fn emit_osc8_hyperlink_to_tty(_url: &str) -> bool {
    false
}

// ── URL opener (shared with other backends in crate::desktop) ─────────────
//
// This module's macOS/Linux `Command` builder, hand-written `ShellExecuteW`
// FFI declaration, and `wide_nul_terminated` now live once in
// `crate::desktop` ([`crate::desktop::try_open_with_default`]) and are
// shared by every backend's opener.

/// The three-step "opener, then OSC 8, then honestly `Unsupported`" logic
/// [`TuiPlatformServices::open_url_result`] runs, factored
/// out with `try_opener` injected so tests can swap in a harmless
/// stand-in instead of the real platform opener — see this module's
/// `open_url_tests` for why `open_url_result` itself can't safely be
/// exercised end-to-end without either launching a real browser or racing
/// global process state (`$PATH`) against other tests.
fn open_url_via(url: &str, try_opener: impl FnOnce(&str) -> bool) -> ServiceResult<()> {
    if try_opener(url) {
        return Ok(());
    }
    // The OSC 8 sequence embeds `url` verbatim between two `ESC`
    // introducers (see `osc8_hyperlink_sequence`) — a raw control
    // character (in particular another `ESC`) in an attacker- or
    // content-derived URL could break out of the intended sequence and
    // inject further terminal escapes into a capable-but-not-bulletproof
    // emulator. Real URLs never contain an unencoded
    // control character (RFC 3986 requires percent-encoding), so
    // rejecting the OSC 8 leg for one costs nothing legitimate.
    let osc8_safe = !url.contains(|c: char| c.is_control());
    if osc8_safe && emit_osc8_hyperlink(url) {
        return Ok(());
    }
    Err(BackendError::Unsupported)
}

// ── Notification OSC support ────────────────────────────────────────────────────

/// Strip raw control characters (`ESC`, `BEL`, other C0/C1 controls) out
/// of `s` before embedding it in a terminal escape sequence — see the
/// module doc's "Notifications" section for why: an
/// attacker- or content-derived notification title/body containing
/// another `ESC` could otherwise break out of the OSC 9/777 sequence
/// [`emit_notification_osc`] builds and inject arbitrary further escapes
/// into a capable-but-not-bulletproof terminal, the same class of bug
/// issue #969's review caught in `open_url_via`'s OSC 8 fallback.
fn strip_control_chars(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}

/// Build the OSC 9 ("Growl-style") notification escape sequence: `ESC ]
/// 9 ; <message> BEL`. iTerm2's own extension (also understood by kitty
/// and WezTerm) has no separate title field — whatever follows the
/// semicolon is shown as-is — so `title` and `body` are joined into one
/// message, `title` dropped entirely when empty rather than emitting a
/// dangling `": "` prefix.
fn osc9_notification_sequence(title: &str, body: &str) -> String {
    let message = if title.is_empty() {
        body.to_string()
    } else {
        format!("{title}: {body}")
    };
    format!("\x1b]9;{message}\x07")
}

/// Build the OSC 777 `notify` escape sequence: `ESC ] 777 ; notify ;
/// <title> ; <body> BEL` — rxvt-unicode's extension, also understood by
/// several VTE-based terminals. Unlike OSC 9 above, this carries `title`
/// and `body` as distinct fields.
fn osc777_notification_sequence(title: &str, body: &str) -> String {
    format!("\x1b]777;notify;{title};{body}\x07")
}

/// Write both [`osc9_notification_sequence`] and
/// [`osc777_notification_sequence`] for `title`/`body` to `writer` in one
/// call — emitting both is harmless (mirrors the tmux-passthrough
/// reasoning in this module's "tmux" doc section: each terminal consumes
/// whichever escape it understands and ignores the other). Returns
/// whether the write (and flush) succeeded.
fn emit_notification_osc_to(title: &str, body: &str, writer: &mut dyn std::io::Write) -> bool {
    let seq = format!(
        "{}{}",
        osc9_notification_sequence(title, body),
        osc777_notification_sequence(title, body)
    );
    writer
        .write_all(seq.as_bytes())
        .and_then(|()| writer.flush())
        .is_ok()
}

/// Terminals known to actually render the OSC 9/777 notification escapes
/// [`emit_notification_osc`] writes, recognized by `$TERM_PROGRAM` (set by
/// the terminal application itself), `$WT_SESSION` (Windows Terminal), or
/// a `$TERM` substring — the capability signal
/// [`TuiPlatformServices::send_notification`] gates its escape leg on,
/// replacing the unsound "did the write succeed" check the module doc's
/// "Notifications" section used to rely on: a write to `/dev/tty` or
/// stdout succeeds on essentially any terminal with a controlling tty,
/// whether or not that terminal renders the escape it was handed, so write
/// success alone could never distinguish "delivered" from "silently
/// ignored by a terminal that doesn't understand OSC 9/777".
///
/// Conservative by design — false negatives (an unrecognized but
/// genuinely capable terminal falls back to the native notifier instead
/// of the escape) just mean one working leg instead of a slightly
/// cheaper one, never zero delivery; false positives (an unrecognized
/// terminal wrongly on this list) would mean a silently dropped
/// notification, so new entries need an actual terminal's own
/// documentation confirming OSC 9/777 support, not a guess.
fn terminal_renders_notification_osc() -> bool {
    terminal_renders_notification_osc_for(
        std::env::var("TERM_PROGRAM").ok().as_deref(),
        std::env::var("TERM").ok().as_deref(),
        std::env::var_os("WT_SESSION").is_some(),
    )
}

/// Pure decision [`terminal_renders_notification_osc`] delegates to —
/// split out so a test can drive every combination without touching
/// process-wide environment variables.
fn terminal_renders_notification_osc_for(
    term_program: Option<&str>,
    term: Option<&str>,
    windows_terminal_session: bool,
) -> bool {
    if windows_terminal_session {
        // Windows Terminal natively renders OSC 9; this is the module
        // doc's "no stock Windows Terminal fallback needed" case.
        return true;
    }
    if matches!(term_program, Some("iTerm.app") | Some("WezTerm")) {
        return true;
    }
    if let Some(term) = term {
        if term.contains("kitty") || term.contains("rxvt") {
            return true;
        }
    }
    false
}

/// Whether [`TuiPlatformServices::send_notification`] should spawn its
/// native command-line notifier leg, given
/// [`terminal_renders_notification_osc`]'s verdict and whether the escape
/// leg's write actually reached a target. The native leg is the sole
/// delivery attempt when the terminal isn't on the OSC allow-list at all,
/// and the fallback when it is but the write itself still failed (no
/// `/dev/tty`, stdout not writable) — never both legs when the escape
/// write both reached a target *and* the terminal is known to render it.
fn should_spawn_native_notifier(terminal_renders_osc: bool, escape_write_succeeded: bool) -> bool {
    !terminal_renders_osc || !escape_write_succeeded
}

/// Pure glue from a [`Notification`] to the `(request_id, title, body)`
/// triple [`TuiPlatformServices::send_notification`]'s non-macOS Unix
/// native leg hands [`crate::desktop::tui_notify_send_command`] — split
/// out so a test can assert `n.tag()` actually reaches the replace hint
/// without spawning `notify-send`. `request_id` is always computed (never
/// `None`), both for a tagged notification (the `"tag:"`-namespaced id)
/// and an untagged one (the `"auto:"`-namespaced counter) — giving
/// [`crate::desktop::notification_request_id`]'s auto-id branch a real
/// call site instead of only its own unit test.
#[cfg(all(unix, not(target_os = "macos")))]
fn notify_send_args(n: &Notification) -> (String, String, String) {
    let request_id = crate::desktop::notification_request_id(n.tag());
    (request_id, n.title.clone(), n.body.clone())
}

/// Emit both notification OSC sequences for `n` through exactly one
/// writer — the first leg of [`TuiPlatformServices::send_notification`],
/// only attempted at all when [`terminal_renders_notification_osc`]
/// recognizes the current terminal; see the module doc's "Notifications"
/// section. On Unix, `/dev/tty` is tried first (reaches the real terminal
/// even when stdout is redirected to a file or pipe); stdout otherwise.
/// `title`/`body` are run through [`strip_control_chars`] first (unlike
/// [`open_url_via`]'s OSC 8 fallback, which rejects the whole write when a
/// control character is present, this degrade has no fallback of its own
/// to reject *into* — stripping keeps the notification visible instead of
/// silently dropping it entirely). Returns whether the write reached a
/// target at all, so the caller can fall back to the native command-line
/// leg only when it didn't.
fn emit_notification_osc(n: &Notification) -> bool {
    let title = strip_control_chars(&n.title);
    let body = strip_control_chars(&n.body);
    #[cfg(unix)]
    {
        if let Ok(mut tty) = std::fs::OpenOptions::new().write(true).open("/dev/tty") {
            return emit_notification_osc_to(&title, &body, &mut tty);
        }
    }
    emit_notification_osc_to(&title, &body, &mut std::io::stdout())
}

// ── Native clipboard tool fallback ──────────────────────────────────────────────

/// Ordered list of native clipboard-tool invocations to try, as
/// `(program, args)` pairs.
///
/// Wayland-first when `wayland` is true (typically driven by
/// `$WAYLAND_DISPLAY`), else X11-first — but **all three** candidates
/// are always present regardless of order, so a mislabelled session
/// (e.g. a Wayland compositor that doesn't set `$WAYLAND_DISPLAY`)
/// still finds a working tool.
#[cfg_attr(not(unix), allow(dead_code))]
fn native_clipboard_candidates(wayland: bool) -> [(&'static str, &'static [&'static str]); 3] {
    let wl_copy: (&'static str, &'static [&'static str]) = ("wl-copy", &[]);
    let xclip: (&'static str, &'static [&'static str]) = ("xclip", &["-selection", "clipboard"]);
    let xsel: (&'static str, &'static [&'static str]) = ("xsel", &["--clipboard", "--input"]);
    if wayland {
        [wl_copy, xclip, xsel]
    } else {
        [xclip, xsel, wl_copy]
    }
}

/// Best-effort clipboard write via a native command-line tool
/// (`wl-copy` / `xclip` / `xsel`) — the third leg of [`TuiClipboard::write_text`].
///
/// This covers the setup where neither arboard nor OSC 52 reliably
/// reach the real system clipboard: a local X11 (or Wayland) session
/// running inside an outer tmux. The native tool owns the
/// selection exactly the way `xclip -o` (or a paste elsewhere on the
/// desktop) reads it back.
///
/// Tries each candidate in [`native_clipboard_candidates`] order,
/// stopping at the first one that spawns successfully. These tools
/// daemonize after reading stdin to EOF and keep serving the
/// selection in the background; closing our end of the pipe (by
/// dropping `stdin`) and then `wait()`-ing only reaps the short-lived
/// foreground process, it does not wait for the daemonized copy to
/// exit.
///
/// Silent on failure: over SSH these tools are typically absent (or
/// target the wrong display) and every candidate's `spawn()` simply
/// errors — OSC 52 already carries the copy in that case, so this
/// leg is a no-op regression-free fallback, not the primary path.
#[cfg_attr(not(unix), allow(dead_code))]
fn write_clipboard_via_native_tool(text: &str) {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    for (program, args) in native_clipboard_candidates(wayland) {
        let mut child = match std::process::Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        {
            Ok(child) => child,
            Err(_) => continue, // tool not installed — try the next candidate
        };
        if let Some(mut stdin) = child.stdin.take() {
            use std::io::Write;
            let _ = stdin.write_all(text.as_bytes());
            // `stdin` drops here, closing our end (EOF) — the signal
            // these tools wait for before forking to serve the
            // selection in the background.
        }
        match child.wait() {
            Ok(status) if status.success() => return,
            // Installed but failed at runtime (e.g. `$DISPLAY`/
            // `$WAYLAND_DISPLAY` unset or stale) — try the next
            // candidate instead of silently giving up.
            _ => continue,
        }
    }
}

// ── TuiClipboard ──────────────────────────────────────────────────────────────

/// System clipboard that writes via **three** independent legs: arboard,
/// OSC 52, and (Unix only) a native command-line tool fallback. See the
/// module doc comment for why all three exist.
///
/// The arboard handle is kept alive for the process lifetime so Linux
/// clipboard serving threads persist (dropping the handle immediately
/// would clear clipboard contents on X11/Wayland).
pub struct TuiClipboard {
    inner: RefCell<Option<arboard::Clipboard>>,
}

impl TuiClipboard {
    pub(crate) fn new() -> Self {
        Self {
            inner: RefCell::new(arboard::Clipboard::new().ok()),
        }
    }
}

impl Clipboard for TuiClipboard {
    fn read_text(&self) -> Option<String> {
        self.inner.borrow_mut().as_mut()?.get_text().ok()
    }

    fn write_text(&self, text: &str) {
        // 1. arboard — local desktop clipboard (works when not over SSH).
        if let Some(cb) = self.inner.borrow_mut().as_mut() {
            let _ = cb.set_text(text);
        }
        // 2. OSC 52 — terminal clipboard escape (works over SSH / tmux).
        //
        // Write to stdout AND to /dev/tty (Unix-only) for reliability:
        //  - stdout: the normal TUI output stream; works in most setups.
        //  - /dev/tty: the controlling terminal device, always reachable
        //    even when stdout is redirected (e.g. run via a wrapper script
        //    that pipes stdout). The two writes are harmless duplicates for
        //    normal use where stdout already is the tty.
        emit_osc52_to(text, &mut std::io::stdout());
        #[cfg(unix)]
        if let Ok(mut tty) = std::fs::OpenOptions::new().write(true).open("/dev/tty") {
            emit_osc52_to(text, &mut tty);
        }
        // 3. Native clipboard tool (wl-copy / xclip / xsel) — best-effort
        //    fallback for local X11-inside-tmux setups where neither leg
        //    above reaches the real system clipboard. Offloaded to
        //    a detached thread: these tools daemonize after reading
        //    stdin, so spawning them synchronously here would risk
        //    stalling the UI loop on a slow fork/exec.
        #[cfg(unix)]
        {
            let owned = text.to_string();
            let _ = std::thread::spawn(move || write_clipboard_via_native_tool(&owned));
        }
    }

    /// Clear the **local** desktop clipboard via the same `arboard`
    /// handle [`Self::read_text`] already reads through.
    ///
    /// Deliberately not a three-leg operation like [`Self::write_text`]:
    /// OSC 52 has no "clear" form (only "set to this base64 payload") and
    /// the native-tool fallback (`wl-copy`/`xclip`/`xsel`) only knows how
    /// to *serve* new content, not command a remote/outer clipboard to go
    /// empty. So this is honest about its reach — same "local only,
    /// nothing over SSH" ceiling [`Self::read_text`] already has — rather
    /// than faking a clear by writing an empty string through the other
    /// two legs, which would leave `ClipboardFormat::Text` reporting
    /// present-but-empty instead of genuinely absent.
    ///
    /// `read_image`/`write_image`/`write_html`/`read_file_list` stay at
    /// the trait's `Unsupported` default on `TuiClipboard` — OSC 52 (the
    /// one channel that reaches a remote/SSH session) has no image or
    /// HTML form, so this backend's clipboard is text-only by design, not
    /// by omission (see [`crate::backend::Clipboard::read_image`]'s doc).
    fn clear(&self) -> ServiceResult<()> {
        let mut inner = self.inner.borrow_mut();
        let cb = inner.as_mut().ok_or(BackendError::PlatformFailure {
            context: "arboard::Clipboard::new (no local clipboard available)".to_string(),
        })?;
        cb.clear().map_err(|e| BackendError::PlatformFailure {
            context: format!("arboard::clear: {e}"),
        })
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    // `base64_encode`/`tmux_passthrough_wrap` themselves are tested in
    // `tui::kitty_graphics`, where they now live; the tests below only
    // cover this module's own OSC 52 sequence-building on top of them.

    #[test]
    fn osc52_sequence_correct() {
        let mut out = Vec::new();
        emit_osc52_with("hello", false, &mut out);
        // ESC ] 52 ; c ; aGVsbG8= BEL
        assert_eq!(String::from_utf8(out).unwrap(), "\x1b]52;c;aGVsbG8=\x07");
    }

    #[test]
    fn osc52_empty_text() {
        let mut out = Vec::new();
        emit_osc52_with("", false, &mut out);
        assert_eq!(String::from_utf8(out).unwrap(), "\x1b]52;c;\x07");
    }

    #[test]
    fn osc52_tmux_emits_raw_then_passthrough() {
        let mut out = Vec::new();
        emit_osc52_with("hello", true, &mut out);
        // Raw sequence first, then the DCS-passthrough copy with the
        // inner ESC doubled and an `ESC \` terminator.
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "\x1b]52;c;aGVsbG8=\x07\x1bPtmux;\x1b\x1b]52;c;aGVsbG8=\x07\x1b\\"
        );
    }

    #[test]
    fn native_candidates_wayland_first_when_wayland() {
        let candidates = native_clipboard_candidates(true);
        assert_eq!(candidates[0].0, "wl-copy");
        assert_eq!(candidates[1].0, "xclip");
        assert_eq!(candidates[2].0, "xsel");
    }

    #[test]
    fn native_candidates_x11_first_when_not_wayland() {
        let candidates = native_clipboard_candidates(false);
        assert_eq!(candidates[0].0, "xclip");
        assert_eq!(candidates[1].0, "xsel");
        assert_eq!(candidates[2].0, "wl-copy");
    }

    #[test]
    fn native_candidates_always_list_all_three_tools_regardless_of_order() {
        // A mislabelled session (e.g. Wayland compositor that doesn't set
        // $WAYLAND_DISPLAY) should still find a working tool — so both
        // orderings must contain the same three programs.
        for wayland in [true, false] {
            let names: Vec<&str> = native_clipboard_candidates(wayland)
                .iter()
                .map(|(program, _)| *program)
                .collect();
            assert!(names.contains(&"wl-copy"), "{names:?}");
            assert!(names.contains(&"xclip"), "{names:?}");
            assert!(names.contains(&"xsel"), "{names:?}");
        }
    }

    #[test]
    fn native_candidate_args_target_the_system_clipboard_selection() {
        // xclip/xsel default to the PRIMARY selection unless told
        // otherwise — verify each candidate explicitly requests the
        // CLIPBOARD selection that `xclip -o -selection clipboard` reads.
        let candidates = native_clipboard_candidates(false);
        let xclip = candidates.iter().find(|(p, _)| *p == "xclip").unwrap();
        assert_eq!(xclip.1, &["-selection", "clipboard"]);
        let xsel = candidates.iter().find(|(p, _)| *p == "xsel").unwrap();
        assert_eq!(xsel.1, &["--clipboard", "--input"]);
    }

    // ── Clipboard image/html/file-list/clear degrade story ─────────────

    /// TUI is text-only by design (OSC 52 has no image/HTML form), so
    /// `read_image`/`write_image`/`write_html`/`read_file_list` must stay
    /// on the trait's `Unsupported` default — this pins that degrade
    /// story so a future change to `TuiClipboard` can't silently start
    /// (or stop) overriding one of them.
    #[test]
    fn image_html_and_file_list_are_unsupported_by_design() {
        let cb = TuiClipboard::new();
        assert_eq!(cb.read_image(), Err(BackendError::Unsupported));
        assert_eq!(
            cb.write_image(&crate::backend::RgbaImage {
                width: 1,
                height: 1,
                pixels: vec![0, 0, 0, 255],
            }),
            Err(BackendError::Unsupported)
        );
        assert_eq!(
            cb.write_html("<b>hi</b>", "hi"),
            Err(BackendError::Unsupported)
        );
        assert_eq!(cb.read_file_list(), Err(BackendError::Unsupported));
    }

    /// A string no other writer of the one systemwide clipboard produces,
    /// so [`clear_empties_the_local_clipboard`] can tell "my text
    /// survived `clear()`" (a real bug) apart from "somebody else's text
    /// landed after my `clear()`" (interference — see that test's doc).
    const CLEAR_TEST_SENTINEL: &str = "some text #954 (tui clear test)";

    /// `clear()` real round trip through the local `arboard` leg — skips
    /// gracefully (rather than failing) when this environment has no
    /// local desktop clipboard at all (headless CI, pure SSH session),
    /// since that's a real gap this test isn't trying to paper over.
    ///
    /// # The systemwide clipboard has other writers
    ///
    /// There is exactly **one** desktop clipboard per session, and this
    /// is not the only `#[test]` fn that writes it. `TuiDriver` wraps a
    /// real [`crate::tui::backend::TuiBackend`], whose `services()` is
    /// the real [`TuiPlatformServices`] — so every driver test that
    /// copies a selection (`tui::run::tests::ctrl_c_with_selection_emits_text_copied`,
    /// `ctrl_a_then_ctrl_c_copies_full_region`, and
    /// `tests/tui_example_driver.rs`'s `panel_drag_*` / `clipboard_demo_*`
    /// cases) writes the *real* clipboard too, on a `cargo test` worker
    /// thread running concurrently with this one. A blank-ish selection
    /// copies as just its row separators, which is how this assertion
    /// first failed on macOS with `left: Some("\n\n\n\n")`.
    ///
    /// [`crate::macos::lock_real_pasteboard`]'s "one mutex, taken by
    /// every real-pasteboard test" invariant cannot be reused here, for
    /// two independent reasons:
    ///
    /// 1. `mod macos` is gated on `all(feature = "macos", target_os = "macos")`
    ///    (`lib.rs`), and the failing gate is `cargo test --features tui`
    ///    — the lock simply isn't compiled in this build.
    /// 2. A `Mutex` is process-local, and `tests/tui_example_driver.rs`
    ///    is a *separate test binary* that cargo runs in parallel with
    ///    the lib tests. No in-process lock can exclude it (nor anything
    ///    else on the developer's desktop that touches the clipboard
    ///    mid-run).
    ///
    /// So this test is written to be *correct under interference* rather
    /// than to pretend it owns the clipboard:
    ///
    /// - It primes through the same `arboard` handle `clear()` operates
    ///   on instead of [`TuiClipboard::write_text`]. `clear()` is
    ///   deliberately arboard-only (see its doc), so the other two legs
    ///   add no coverage here — and the OSC 52 leg actively harms: a
    ///   terminal that honours `OSC 52` (iTerm2, kitty, WezTerm) applies
    ///   it *asynchronously*, so it can re-set the clipboard to the
    ///   sentinel after `clear()` has already run and fail this test for
    ///   a reason that has nothing to do with `clear()`. (`write_text`'s
    ///   three legs are covered by
    ///   `tests/tui_example_driver.rs::clipboard_demo_ctrl_c_writes_through_all_three_legs_and_confirms`
    ///   and the `emit_osc52_to` unit tests.)
    /// - After `clear()`, `None` is the outcome on an idle desktop, and a
    ///   *different* string means another writer claimed the clipboard
    ///   afterwards. What `clear()` must never leave behind is the
    ///   sentinel itself, which no other writer produces — that is the
    ///   assertion, and it still fails loudly if `clear()` ever no-ops.
    #[allow(clippy::print_stderr)]
    #[test]
    fn clear_empties_the_local_clipboard() {
        let cb = TuiClipboard::new();

        // Prime via the arboard handle itself — scoped so the borrow is
        // released before `clear()` borrows it again.
        {
            let mut inner = cb.inner.borrow_mut();
            let Some(handle) = inner.as_mut() else {
                eprintln!("skipping: no local desktop clipboard in this environment");
                return;
            };
            if let Err(e) = handle.set_text(CLEAR_TEST_SENTINEL) {
                eprintln!("skipping: local clipboard rejected a write ({e})");
                return;
            }
        }

        match cb.read_text() {
            None => {
                // The handle exists and `set_text` reported success, so
                // this is either an environment where the write silently
                // doesn't take (no real desktop clipboard behind the
                // handle) or another writer wiped it in between. Neither
                // leaves anything for `clear()` to be judged on.
                eprintln!(
                    "skipping: the sentinel wasn't readable back — no usable desktop \
                     clipboard here, or another writer wiped it first"
                );
                return;
            }
            Some(text) if text != CLEAR_TEST_SENTINEL => {
                eprintln!(
                    "skipping: another writer claimed the systemwide clipboard before \
                     clear() could run (read back {text:?}) — nothing to assert about clear()"
                );
                return;
            }
            Some(_) => {}
        }

        cb.clear().expect(
            "clear should succeed once set_text/read_text already proved a local clipboard is live",
        );

        let after = cb.read_text();
        assert!(
            !sentinel_survived_clear(after.as_deref()),
            "clear() must drop the text it was given; the sentinel is still on the clipboard"
        );
        if let Some(text) = after {
            eprintln!(
                "note: another writer re-populated the clipboard after clear() ({text:?}); \
                 clear() still dropped this test's own text"
            );
        }
    }

    /// The verdict [`clear_empties_the_local_clipboard`] applies to what
    /// the clipboard holds *after* `clear()`: only the sentinel itself
    /// surviving is a `clear()` failure. `None` is the idle-desktop
    /// outcome, and any *other* string is another writer's, which means
    /// `clear()` did drop ours before that write landed (quadraui#1129 —
    /// see the caller's doc for why interference is unavoidable here).
    fn sentinel_survived_clear(after: Option<&str>) -> bool {
        after == Some(CLEAR_TEST_SENTINEL)
    }

    /// Pins [`sentinel_survived_clear`]'s three cases
    /// deterministically, with no real clipboard involved — the flake it
    /// fixes is environment-dependent, this discrimination is not.
    #[test]
    fn only_the_sentinel_surviving_clear_counts_as_a_clear_failure() {
        assert!(
            sentinel_survived_clear(Some(CLEAR_TEST_SENTINEL)),
            "a no-op clear() leaves the sentinel behind — that must still fail loudly"
        );
        assert!(
            !sentinel_survived_clear(None),
            "an empty clipboard is exactly what clear() promises"
        );
        assert!(
            !sentinel_survived_clear(Some("\n\n\n\n")),
            "the row separators of a blank selection copied by a concurrent TuiDriver \
             test — the literal value that made #1129's macOS run red — is interference, \
             not a clear() failure"
        );
    }
}

// ── URL opening tests ───────────────────────────────────────────────────────────

#[cfg(test)]
mod open_url_tests {
    use super::*;

    #[test]
    fn osc8_hyperlink_sequence_wraps_url_as_its_own_link_text() {
        assert_eq!(
            osc8_hyperlink_sequence("https://example.com"),
            "\x1b]8;;https://example.com\x1b\\https://example.com\x1b]8;;\x1b\\"
        );
    }

    #[test]
    fn emit_osc8_hyperlink_to_writes_the_sequence_and_reports_success() {
        let mut out = Vec::new();
        assert!(emit_osc8_hyperlink_to("https://example.com", &mut out));
        assert_eq!(
            String::from_utf8(out).unwrap(),
            osc8_hyperlink_sequence("https://example.com")
        );
    }

    /// A writer that always fails — stands in for "no controlling
    /// terminal/stream reachable at all", the one case
    /// [`emit_osc8_hyperlink_to`] should honestly report `false` for.
    struct FailingWriter;
    impl std::io::Write for FailingWriter {
        fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("simulated write failure (#969 test)"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn emit_osc8_hyperlink_to_reports_failure_when_the_writer_fails() {
        let mut w = FailingWriter;
        assert!(!emit_osc8_hyperlink_to("https://example.com", &mut w));
    }

    /// Off Unix there is no `/dev/tty` to write a second copy to, so
    /// [`emit_osc8_hyperlink_to_tty`]'s `not(unix)` arm must report a hard
    /// `false` rather than claiming a write it never made — leaving the
    /// stdout leg to carry [`emit_osc8_hyperlink`] on its own.
    ///
    /// Together with the `unix` arm below, this pins the `cfg`-overloaded
    /// pair that replaced an inline `#[cfg(unix)]` block inside
    /// `emit_osc8_hyperlink`. That block mutated a `let mut` accumulator,
    /// which made the `mut` an `unused_mut` **error** on Windows under
    /// CI's `RUSTFLAGS: -D warnings` while every Unix build of the exact
    /// same source stayed green.
    #[cfg(not(unix))]
    #[test]
    fn emit_osc8_hyperlink_to_tty_reports_false_without_a_dev_tty() {
        assert!(!emit_osc8_hyperlink_to_tty("https://example.com/969"));
    }

    /// On Unix whether `/dev/tty` opens is environment-dependent (CI
    /// runners usually have no controlling terminal), so both answers are
    /// legitimate — this asserts only that the call is total. See the
    /// `not(unix)` arm above for the shared doc.
    #[cfg(unix)]
    #[test]
    fn emit_osc8_hyperlink_to_tty_is_total_on_unix() {
        let _ = emit_osc8_hyperlink_to_tty("https://example.com/969");
    }

    /// [`emit_osc8_hyperlink`] reports success whenever *either* stream
    /// accepted the sequence. Under `cargo test` stdout is always a
    /// writable stream (a pipe, if not a tty), so the stdout leg alone
    /// carries this on every platform — including Windows, where
    /// [`emit_osc8_hyperlink_to_tty`] is the constant-`false` arm and the
    /// combined result must still be `true`.
    #[test]
    fn emit_osc8_hyperlink_succeeds_on_the_stdout_leg_alone() {
        assert!(emit_osc8_hyperlink("https://example.com/969"));
    }

    /// Acceptance bar: `open_url_result` reports `Ok(())` when an
    /// opener is present. Exercised through [`open_url_via`] with a
    /// harmless stand-in "opener" (a command every supported host can
    /// spawn without doing anything) instead of the real
    /// [`crate::desktop::try_open_with_default`] — spawning the *actual*
    /// platform opener would launch a real browser, which is avoided here.
    /// This proves the production logic: a successful open short circuits
    /// to `Ok(())` without touching the OSC 8 fallback.
    #[test]
    fn open_url_via_returns_ok_when_the_opener_spawns() {
        let result = open_url_via("https://example.com/969", |_url| {
            #[cfg(unix)]
            {
                std::process::Command::new("true").spawn().is_ok()
            }
            #[cfg(windows)]
            {
                std::process::Command::new("cmd")
                    .args(["/c", "exit", "0"])
                    .spawn()
                    .is_ok()
            }
        });
        assert_eq!(result, Ok(()));
    }

    /// Acceptance bar: when the opener can't launch (no desktop session,
    /// binary missing), `open_url_via` falls back to emitting an OSC 8
    /// hyperlink — which succeeds here because stdout is writable even
    /// under `cargo test`, so this reports `Ok(())` rather than
    /// `Unsupported`. Writes real OSC 8 bytes to the test process's
    /// stdout as a side effect (harmless — harmless side effect on stdout).
    #[test]
    fn open_url_via_falls_back_to_osc8_when_the_opener_is_missing() {
        let result = open_url_via("https://example.com/969", |_url| false);
        assert_eq!(result, Ok(()));
    }

    /// A URL carrying a raw control character (here, a second `ESC`) must
    /// never reach the OSC 8 writer, even when the opener leg fails and
    /// stdout is otherwise writable. The control-character guard
    /// short-circuits straight to `Unsupported` instead of calling
    /// `emit_osc8_hyperlink`.
    #[test]
    fn open_url_via_rejects_control_characters_in_the_osc8_fallback() {
        let malicious_url = "https://example.com/\x1b]0;pwned\x07";
        let result = open_url_via(malicious_url, |_url| false);
        assert_eq!(result, Err(BackendError::Unsupported));
    }

    /// The genuinely-earned `Unsupported`: opener launch fails *and* the
    /// OSC 8 write fails. Forces the second leg to fail by injecting
    /// [`emit_osc8_hyperlink_to`]'s failure path directly rather than
    /// `open_url_via` (which always writes to the real stdout/tty) — see
    /// [`emit_osc8_hyperlink_to_reports_failure_when_the_writer_fails`]
    /// above for that half, and
    /// [`open_url_via_falls_back_to_osc8_when_the_opener_is_missing`] for
    /// why a genuinely headless *process* (real stdout writable, no real
    /// opener) still resolves `Ok`.
    #[test]
    fn unsupported_is_only_reachable_when_both_legs_fail() {
        // Opener leg: definitely fails to launch.
        let opener_failed = std::process::Command::new("quadraui-969-this-binary-does-not-exist")
            .spawn()
            .is_err();
        assert!(
            opener_failed,
            "expected a nonexistent binary to fail to spawn"
        );
        // OSC 8 leg: definitely fails to write.
        let mut w = FailingWriter;
        let osc8_failed = !emit_osc8_hyperlink_to("https://example.com/969", &mut w);
        assert!(osc8_failed, "expected the failing writer to fail the write");
        // Both legs failing is exactly `open_url_result`'s
        // `Err(BackendError::Unsupported)` condition.
    }

    /// This test calls the real, fully-wired `PlatformServices::open_url_result`
    /// trait method end to end (`TuiPlatformServices`'s one-line delegation to
    /// `open_url_via` with the real [`crate::desktop::try_open_with_default`]),
    /// so that delegation itself is exercised rather than trusted by inspection.
    ///
    /// Safe to do without launching a real browser only because `$PATH` is
    /// temporarily redirected (guarded by
    /// [`crate::desktop::PATH_OVERRIDE_TEST_LOCK`] and always restored via a
    /// drop guard even on panic) to a directory containing a stub executable
    /// under the *exact* name [`crate::desktop::unix_open_with_default_command`]
    /// looks up on this platform (`open` on macOS, `xdg-open` elsewhere on Unix)
    /// that exits `0` immediately — so `try_open_with_default`'s real
    /// `Command::new(..).spawn()` finds and successfully launches *that*.
    ///
    /// **Unix only.** Windows' opener is a direct `ShellExecuteW` FFI call with
    /// no `$PATH`-resolved binary to intercept this way.
    #[cfg(unix)]
    #[test]
    fn open_url_result_returns_ok_through_the_real_delegation() {
        let _guard = crate::desktop::PATH_OVERRIDE_TEST_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());

        #[cfg(target_os = "macos")]
        const OPENER_NAME: &str = "open";
        #[cfg(all(unix, not(target_os = "macos")))]
        const OPENER_NAME: &str = "xdg-open";

        let tmp = tempfile::tempdir().expect("tempdir");
        let stub_path = tmp.path().join(OPENER_NAME);
        std::fs::write(&stub_path, b"#!/bin/sh\nexit 0\n").expect("write stub opener");
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&stub_path, std::fs::Permissions::from_mode(0o755))
                .expect("chmod +x stub opener");
        }

        let original_path = std::env::var_os("PATH");
        struct RestorePath(Option<std::ffi::OsString>);
        impl Drop for RestorePath {
            fn drop(&mut self) {
                match self.0.take() {
                    Some(path) => std::env::set_var("PATH", path),
                    None => std::env::remove_var("PATH"),
                }
            }
        }
        let _restore = RestorePath(original_path.clone());

        let mut new_path = std::ffi::OsString::from(tmp.path());
        if let Some(existing) = &original_path {
            new_path.push(":");
            new_path.push(existing);
        }
        std::env::set_var("PATH", new_path);

        let services = TuiPlatformServices::new();
        let result = services.open_url_result("https://example.com/969");
        assert_eq!(result, Ok(()));
    }

    /// Acceptance bar: `open_url_result` rejects a bare
    /// executable path with `Err(BackendError::Unsupported)` and never
    /// spawns anything, even when an opener binary that *would* succeed
    /// is sitting right there on `$PATH` — [`crate::desktop::validate_open_url`]
    /// rejects the input before `open_url_via` ever runs the opener
    /// closure. Uses the same `$PATH`-stub technique as
    /// `open_url_result_returns_ok_through_the_real_delegation`, except
    /// the stub opener here writes a marker file so this test can prove
    /// it was never invoked, rather than merely assuming so from the
    /// `Err` return value alone.
    ///
    /// **Unix only** — see that test's doc for why Windows has no
    /// `$PATH`-resolved-binary equivalent to intercept this way.
    #[cfg(unix)]
    #[test]
    fn open_url_result_rejects_a_bare_executable_path_and_spawns_nothing() {
        let _guard = crate::desktop::PATH_OVERRIDE_TEST_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());

        #[cfg(target_os = "macos")]
        const OPENER_NAME: &str = "open";
        #[cfg(all(unix, not(target_os = "macos")))]
        const OPENER_NAME: &str = "xdg-open";

        let tmp = tempfile::tempdir().expect("tempdir");
        let stub_path = tmp.path().join(OPENER_NAME);
        let marker_path = tmp.path().join("opener-was-invoked");
        std::fs::write(
            &stub_path,
            format!("#!/bin/sh\ntouch {:?}\nexit 0\n", marker_path),
        )
        .expect("write stub opener");
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&stub_path, std::fs::Permissions::from_mode(0o755))
                .expect("chmod +x stub opener");
        }

        let original_path = std::env::var_os("PATH");
        struct RestorePath(Option<std::ffi::OsString>);
        impl Drop for RestorePath {
            fn drop(&mut self) {
                match self.0.take() {
                    Some(path) => std::env::set_var("PATH", path),
                    None => std::env::remove_var("PATH"),
                }
            }
        }
        let _restore = RestorePath(original_path.clone());

        let mut new_path = std::ffi::OsString::from(tmp.path());
        if let Some(existing) = &original_path {
            new_path.push(":");
            new_path.push(existing);
        }
        std::env::set_var("PATH", new_path);

        let services = TuiPlatformServices::new();
        let result = services.open_url_result("/usr/bin/calc.exe");
        assert_eq!(result, Err(BackendError::Unsupported));
        assert!(
            !marker_path.exists(),
            "the opener must never be spawned for a bare executable path"
        );
    }

    /// Before this fix,
    /// `TuiPlatformServices::open_path` hand-rolled its own
    /// `std::process::Command::new(OPENER).arg(path).spawn()` instead of
    /// delegating to [`crate::desktop::open_with_default`] the way
    /// `macos::services`/`win::services`'s `open_path` already did — so it
    /// never got the `stdout`/`stderr` nulling
    /// [`crate::desktop::unix_open_with_default_command`]'s doc calls out
    /// as "matters most for `tui`", and stayed `Err(Unsupported)` on
    /// Windows despite `crate::desktop::open_with_default` trivially
    /// covering it there too. This exercises the real, fully-wired
    /// `PlatformServices::open_path` end to end (same `$PATH`-stub
    /// technique as `open_url_result_returns_ok_through_the_real_delegation`
    /// above) to prove the delegation is actually in place, not just
    /// documented.
    ///
    /// **Unix only** — see that test's doc for why Windows has no
    /// `$PATH`-resolved-binary equivalent to intercept this way.
    #[cfg(unix)]
    #[test]
    fn open_path_returns_ok_through_the_real_delegation() {
        let _guard = crate::desktop::PATH_OVERRIDE_TEST_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());

        #[cfg(target_os = "macos")]
        const OPENER_NAME: &str = "open";
        #[cfg(all(unix, not(target_os = "macos")))]
        const OPENER_NAME: &str = "xdg-open";

        let tmp = tempfile::tempdir().expect("tempdir");
        let stub_path = tmp.path().join(OPENER_NAME);
        std::fs::write(&stub_path, b"#!/bin/sh\nexit 0\n").expect("write stub opener");
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&stub_path, std::fs::Permissions::from_mode(0o755))
                .expect("chmod +x stub opener");
        }

        let original_path = std::env::var_os("PATH");
        struct RestorePath(Option<std::ffi::OsString>);
        impl Drop for RestorePath {
            fn drop(&mut self) {
                match self.0.take() {
                    Some(path) => std::env::set_var("PATH", path),
                    None => std::env::remove_var("PATH"),
                }
            }
        }
        let _restore = RestorePath(original_path.clone());

        let mut new_path = std::ffi::OsString::from(tmp.path());
        if let Some(existing) = &original_path {
            new_path.push(":");
            new_path.push(existing);
        }
        std::env::set_var("PATH", new_path);

        let services = TuiPlatformServices::new();
        let scratch = std::path::Path::new("/tmp/quadraui-1087-open-path-scratch");
        assert_eq!(services.open_path(scratch), Ok(()));
    }

    /// With `$PATH` redirected to a directory containing no opener binary,
    /// `open_path` now reports `Err` (via [`crate::desktop::open_with_default`])
    /// instead of the unconditional `Err(BackendError::Unsupported)` returned
    /// before the opener was delegated to `crate::desktop`.
    #[cfg(unix)]
    #[test]
    fn open_path_reports_err_when_the_opener_is_missing() {
        let _guard = crate::desktop::PATH_OVERRIDE_TEST_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let original_path = std::env::var_os("PATH");
        struct RestorePath(Option<std::ffi::OsString>);
        impl Drop for RestorePath {
            fn drop(&mut self) {
                match self.0.take() {
                    Some(path) => std::env::set_var("PATH", path),
                    None => std::env::remove_var("PATH"),
                }
            }
        }
        let _restore = RestorePath(original_path);
        let empty_dir = tempfile::tempdir().expect("tempdir");
        std::env::set_var("PATH", empty_dir.path());

        let services = TuiPlatformServices::new();
        let scratch = std::path::Path::new("/tmp/quadraui-1087-open-path-scratch");
        assert!(services.open_path(scratch).is_err());
    }

    /// `TuiPlatformServices::new()` — the shape every unit test and
    /// [`crate::tui::testing::TuiDriver`] session constructs — never calls
    /// [`TuiPlatformServices::set_terminal_suspend`], so `run_in_terminal`
    /// must report `Unsupported` without ever touching a real terminal or
    /// spawning anything.
    #[test]
    fn run_in_terminal_reports_unsupported_with_no_live_session_wired() {
        let services = TuiPlatformServices::new();
        assert_eq!(
            services.run_in_terminal(&["true".to_string()]),
            Err(BackendError::Unsupported)
        );
    }

    /// An empty `argv` is a caller error, reported as
    /// [`BackendError::PlatformFailure`] — distinct from the "no live
    /// session" `Unsupported` case above, and checked first so it never
    /// depends on whether a session happens to be wired.
    #[test]
    fn run_in_terminal_rejects_empty_argv() {
        let services = TuiPlatformServices::new();
        assert!(matches!(
            services.run_in_terminal(&[]),
            Err(BackendError::PlatformFailure { .. })
        ));
    }

    /// No-op [`TerminalSuspend`]: stands in for [`super::super::run::LiveTerminalSuspend`]
    /// so `run_in_terminal` can be exercised without a real terminal.
    struct FakeTerminalSuspend;
    impl TerminalSuspend for FakeTerminalSuspend {
        fn suspend(&mut self) -> std::io::Result<()> {
            Ok(())
        }
        fn resume(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// A successful `run_in_terminal` round trip leaves
    /// [`TuiPlatformServices::take_pending_full_repaint`] set — the child
    /// process had the real screen, so the next frame must force a full
    /// repaint (and re-send every Sixel image) instead of diffing against
    /// ratatui's now-stale buffer. Regression test for the screen going
    /// blank after shelling out to `$EDITOR`/`$PAGER`.
    #[test]
    fn run_in_terminal_marks_a_pending_full_repaint_on_success() {
        // `"true"` is resolved through `$PATH`, which
        // `open_path_reports_err_when_the_opener_is_missing` (this module)
        // temporarily clears — take the same lock so the two never race.
        let _guard = crate::desktop::PATH_OVERRIDE_TEST_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let services = TuiPlatformServices::new();
        services.set_terminal_suspend(Box::new(FakeTerminalSuspend));
        assert!(!services.take_pending_full_repaint());
        assert_eq!(services.run_in_terminal(&["true".to_string()]), Ok(()));
        assert!(services.take_pending_full_repaint());
        // Consumed, not just read.
        assert!(!services.take_pending_full_repaint());
    }
}

// ── Notification OSC tests ───────────────────────────────────────────────────────

#[cfg(test)]
mod notification_osc_tests {
    use super::*;

    #[test]
    fn strip_control_chars_removes_escape_and_other_controls_but_keeps_the_rest() {
        assert_eq!(strip_control_chars("plain text"), "plain text");
        assert_eq!(strip_control_chars("a\x1b]0;pwned\x07b"), "a]0;pwnedb");
        assert_eq!(strip_control_chars("tab\tnewline\n"), "tabnewline");
    }

    #[test]
    fn osc9_notification_sequence_joins_title_and_body() {
        assert_eq!(
            osc9_notification_sequence("Build", "Finished"),
            "\x1b]9;Build: Finished\x07"
        );
    }

    #[test]
    fn osc9_notification_sequence_drops_a_dangling_prefix_for_an_empty_title() {
        assert_eq!(
            osc9_notification_sequence("", "Finished"),
            "\x1b]9;Finished\x07"
        );
    }

    #[test]
    fn osc777_notification_sequence_carries_title_and_body_as_distinct_fields() {
        assert_eq!(
            osc777_notification_sequence("Build", "Finished"),
            "\x1b]777;notify;Build;Finished\x07"
        );
    }

    #[test]
    fn emit_notification_osc_to_writes_both_sequences_and_reports_success() {
        let mut out = Vec::new();
        assert!(emit_notification_osc_to("Build", "Finished", &mut out));
        assert_eq!(
            String::from_utf8(out).unwrap(),
            format!(
                "{}{}",
                osc9_notification_sequence("Build", "Finished"),
                osc777_notification_sequence("Build", "Finished")
            )
        );
    }

    /// Same "always-fails writer" stand-in [`emit_osc8_hyperlink_to`]'s
    /// own test uses — stands in for "no controlling terminal/stream
    /// reachable at all", the one case [`emit_notification_osc_to`]
    /// should honestly report `false` for.
    struct FailingWriter;
    impl std::io::Write for FailingWriter {
        fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other(
                "simulated write failure (#1092 test)",
            ))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn emit_notification_osc_to_reports_failure_when_the_writer_fails() {
        let mut w = FailingWriter;
        assert!(!emit_notification_osc_to("Build", "Finished", &mut w));
    }

    /// Acceptance bar: a title/body carrying a raw control character must
    /// never reach the OSC sequences unstripped. Drives
    /// [`strip_control_chars`] and the pure sequence builders directly
    /// (same as the OSC 8 leg's control-character guard) — a test on the
    /// building blocks [`emit_notification_osc`] composes in that same
    /// order, not an end-to-end capture of its actual output.
    #[test]
    fn stripped_title_and_body_never_carry_a_raw_escape_into_the_sequence() {
        let title = strip_control_chars("t\x1b]0;pwned\x07itle");
        let body = strip_control_chars("b\x1body");
        assert!(!title.contains('\x1b') && !title.contains('\x07'));
        assert!(!body.contains('\x1b') && !body.contains('\x07'));

        // Each builder emits exactly one `ESC` introducer (its own) — a
        // sanitized title/body must not add any more than that.
        let osc9 = osc9_notification_sequence(&title, &body);
        assert_eq!(osc9.matches('\x1b').count(), 1, "{osc9:?}");
        let osc777 = osc777_notification_sequence(&title, &body);
        assert_eq!(osc777.matches('\x1b').count(), 1, "{osc777:?}");
    }

    /// Acceptance bar: `send_notification` reaches one of its two legs
    /// (writing OSC 9/777 bytes to the test process's stdout/`/dev/tty`,
    /// or — on an unrecognized terminal, which is what a non-interactive
    /// test process almost always is — spawning the native
    /// `osascript`/`notify-send` command, itself silent on failure) as a
    /// side effect — harmless either way. Doesn't assert a visible
    /// notification appeared; only that the call doesn't panic and
    /// returns.
    #[test]
    fn send_notification_does_not_panic() {
        let services = TuiPlatformServices::new();
        let _ = services.send_notification(Notification::new(
            "quadraui#1092",
            "send_notification smoke test",
        ));
    }

    /// [`terminal_renders_notification_osc_for`]'s allow-list, pinned
    /// independently of the real process environment: Windows Terminal,
    /// iTerm2, WezTerm, kitty and rxvt-derived terminals render the OSC
    /// escapes; a plain/unset `$TERM` and `$TERM_PROGRAM` — the shape
    /// almost every CI runner and headless test process presents — don't.
    #[test]
    fn terminal_allowlist_recognizes_known_capable_terminals_and_nothing_else() {
        assert!(terminal_renders_notification_osc_for(None, None, true));
        assert!(terminal_renders_notification_osc_for(
            Some("iTerm.app"),
            None,
            false
        ));
        assert!(terminal_renders_notification_osc_for(
            Some("WezTerm"),
            None,
            false
        ));
        assert!(terminal_renders_notification_osc_for(
            None,
            Some("xterm-kitty"),
            false
        ));
        assert!(terminal_renders_notification_osc_for(
            None,
            Some("rxvt-unicode-256color"),
            false
        ));
        assert!(!terminal_renders_notification_osc_for(
            Some("Apple_Terminal"),
            Some("xterm-256color"),
            false
        ));
        assert!(!terminal_renders_notification_osc_for(None, None, false));
        assert!(!terminal_renders_notification_osc_for(
            None,
            Some("xterm"),
            false
        ));
    }

    /// Acceptance bar: exactly one delivery leg fires per call — pinning
    /// the decision [`should_spawn_native_notifier`] makes, the one
    /// `send_notification` itself defers to, for every reachable
    /// combination of "is the terminal on the OSC allow-list" and "did
    /// the escape write reach a target".
    #[test]
    fn exactly_one_leg_is_chosen_for_every_capability_and_write_outcome() {
        // Unrecognized terminal: the escape leg is never even attempted
        // (`send_notification` short-circuits on `terminal_renders_osc &&`
        // before calling `emit_notification_osc` at all), so the native
        // leg is the sole leg — never both, never neither.
        assert!(should_spawn_native_notifier(false, false));

        // Recognized terminal, write succeeded: `send_notification`
        // returns `Ok(())` straight from that branch without ever
        // consulting this function, but pin the decision anyway — a
        // capable terminal whose write worked must not *also* get a
        // native popup stacked on top of the one it already rendered.
        assert!(!should_spawn_native_notifier(true, true));

        // Recognized terminal, write failed (no `/dev/tty`, stdout not
        // writable): the native leg is the fallback, so delivery survives
        // a broken escape channel on an otherwise-capable terminal.
        assert!(should_spawn_native_notifier(true, false));
    }

    /// [`notify_send_args`] threads [`Notification::tag`] into the
    /// `notify-send` replace-hint id end-to-end — the glue the blocking
    /// review found only the pure [`crate::desktop::tui_notify_send_command`]
    /// builder covered, not the `Notification` -> id translation feeding it.
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn notify_send_args_threads_the_tag_into_the_request_id() {
        let (request_id, title, body) =
            notify_send_args(&Notification::new("t", "b").with_tag("build-status"));
        assert_eq!(
            request_id,
            crate::desktop::notification_request_id(Some("build-status"))
        );
        assert_eq!(title, "t");
        assert_eq!(body, "b");
    }

    /// An untagged notification still gets a real, distinct request id
    /// each time (the `"auto:"` branch) rather than `None` — the replace
    /// hint `notify-send` receives, so two untagged notifications never
    /// collide with each other even without a caller-supplied tag.
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn notify_send_args_without_a_tag_still_gets_a_unique_request_id() {
        let (first, ..) = notify_send_args(&Notification::new("t", "b"));
        let (second, ..) = notify_send_args(&Notification::new("t", "b"));
        assert_ne!(first, second);
    }
}

/// Default `PlatformServices` impl for the TUI backend.
pub struct TuiPlatformServices {
    clipboard: TuiClipboard,
    /// A test's fake, set by [`Self::install_clipboard`].
    installed_clipboard: std::cell::OnceCell<Rc<dyn Clipboard>>,
    /// Shared handle onto the live paint target for the nested dialog
    /// loop — see the module doc's "Dialogs" section.
    /// `None` until [`Self::set_dialog_surface`] is called (and in unit
    /// tests that never call it), mirroring
    /// `GtkPlatformServices::window`'s "`None` until wired" shape:
    /// every dialog method degrades to `None` rather than panicking.
    dialog_surface: RefCell<Option<Rc<RefCell<dyn DialogSurface>>>>,
    /// Scripted input for the nested dialog loop. `None` (the production
    /// default) means "read real crossterm input"; `Some` — even an
    /// empty queue — means "test mode, never touch the real terminal".
    /// Set via [`Self::queue_dialog_events`].
    scripted_dialog_events: RefCell<Option<VecDeque<UiEvent>>>,
    /// The live runner's terminal-mode negotiation for
    /// [`Self::run_in_terminal`]. `None` (unit tests, `TuiDriver`) makes
    /// `run_in_terminal` report `Unsupported`, like [`Self::dialog_surface`].
    terminal_suspend: RefCell<Option<Box<dyn TerminalSuspend>>>,
    /// Set when [`Self::run_in_terminal`]'s resume or
    /// [`Self::run_nested_dialog_loop`] paints over the whole physical
    /// screen outside ratatui's own buffer diff — see
    /// [`Self::take_pending_full_repaint`].
    pending_full_repaint: Cell<bool>,
}

impl TuiPlatformServices {
    pub fn new() -> Self {
        Self {
            clipboard: TuiClipboard::new(),
            installed_clipboard: std::cell::OnceCell::new(),
            dialog_surface: RefCell::new(None),
            scripted_dialog_events: RefCell::new(None),
            terminal_suspend: RefCell::new(None),
            pending_full_repaint: Cell::new(false),
        }
    }

    /// Consume (reset to `false`) whether the physical screen changed
    /// outside ratatui's diff since the last check — `run_in_terminal`
    /// handing the terminal to `$EDITOR`/`$PAGER` and resuming, or a
    /// nested dialog loop (file picker, message box) drawing its own
    /// frames through the shared `Terminal` — so ratatui's old buffer no
    /// longer matches what's on screen. [`super::run::TuiRunner::run_one`]
    /// ORs this into the same `full_repaint` flag
    /// [`crate::Backend::request_full_repaint`] sets, which clears the
    /// buffer and [`super::backend::TuiBackend::invalidate_sixel_images`]
    /// on the next frame instead of diffing (and Sixel-skipping) against
    /// stale content.
    pub(crate) fn take_pending_full_repaint(&self) -> bool {
        self.pending_full_repaint.replace(false)
    }

    /// Wire the shared paint target the nested dialog loop draws
    /// through. Called once by [`super::run::run_with`] right after the
    /// live `Terminal` is constructed, mirroring
    /// `GtkPlatformServices::set_window`. See the module doc for why
    /// this must be the *same* `Terminal` instance the live runner
    /// itself draws through, not an independently constructed one.
    pub(crate) fn set_dialog_surface(&self, surface: Rc<RefCell<dyn DialogSurface>>) {
        *self.dialog_surface.borrow_mut() = Some(surface);
    }

    /// Wire the live terminal-mode negotiation [`Self::run_in_terminal`]
    /// suspends/resumes. Called once by [`super::run::setup_terminal`]
    /// right after the live `Terminal` is constructed, mirroring
    /// [`Self::set_dialog_surface`].
    pub(crate) fn set_terminal_suspend(&self, suspend: Box<dyn TerminalSuspend>) {
        *self.terminal_suspend.borrow_mut() = Some(suspend);
    }

    /// Seed the nested dialog loop's event source. Must be called
    /// *before* the event that triggers the dialog-opening call is
    /// dispatched — the loop drains this queue synchronously, with no
    /// way to be fed more input mid-call. See the module doc's
    /// "Dialogs" section and this module's `dialog_tests`.
    ///
    /// Not `#[cfg(test)]`: the `pub` [`crate::tui::testing::TuiDriver`]
    /// forwards to this from downstream crates' tests, which never set
    /// `cfg(test)` on quadraui itself.
    pub(crate) fn queue_dialog_events(&self, events: impl IntoIterator<Item = UiEvent>) {
        self.scripted_dialog_events
            .borrow_mut()
            .get_or_insert_with(VecDeque::new)
            .extend(events);
    }

    /// Answer [`PlatformServices::clipboard`] with `clipboard` from now
    /// on; the first install wins. Not `#[cfg(test)]`, as above.
    pub(crate) fn install_clipboard(&self, clipboard: Rc<dyn Clipboard>) -> bool {
        self.installed_clipboard.set(clipboard).is_ok()
    }

    /// Get the next batch of `UiEvent`s for a nested dialog loop —
    /// draining [`Self::scripted_dialog_events`] in test mode, or
    /// blocking on real crossterm input in production via
    /// [`super::backend::wait_for_stdin_ready`], the same guard
    /// [`crate::tui::backend::TuiBackend::wait_events`] uses: this
    /// crate's own `poll(2)` call blocks for up to 250ms at a time
    /// against `STDIN_FILENO`, waking immediately on a hangup rather
    /// than only noticing one between delegated crossterm calls, and
    /// only ever delegates to crossterm with `Duration::ZERO` once
    /// readiness is confirmed.
    fn next_dialog_events(&self) -> Vec<UiEvent> {
        {
            let mut scripted = self.scripted_dialog_events.borrow_mut();
            if let Some(queue) = scripted.as_mut() {
                return match queue.pop_front() {
                    Some(ev) => vec![ev],
                    // Exhausted without the controller resolving — this
                    // only happens on a malformed test script (missing
                    // its own terminating key). Synthesize Escape so the
                    // loop can never hang a test suite instead of
                    // spinning on an empty queue forever.
                    None => vec![UiEvent::KeyPressed {
                        key: Key::Named(NamedKey::Escape),
                        modifiers: Modifiers::default(),
                        repeat: false,
                    }],
                };
            }
        }
        loop {
            let deadline =
                std::time::Instant::now().checked_add(std::time::Duration::from_millis(250));
            match super::backend::wait_for_stdin_ready(deadline) {
                // `wait_for_stdin_ready` returns the instant it detects a
                // hangup, not after a full 250ms slice — but this
                // function's caller (`run_nested_dialog_loop`) has no
                // backoff of its own around this call, redrawing and
                // calling right back in. Sleeping out the slice here,
                // same as a real timeout would have taken, keeps that
                // outer loop from spinning instead of just relocating
                // the busy-spin one level up.
                super::backend::StdinReadiness::HungUp => {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                    return Vec::new();
                }
                // No input within this slice — loop back and wait again
                // rather than blocking indefinitely in one call.
                super::backend::StdinReadiness::TimedOut => continue,
                super::backend::StdinReadiness::Ready => {
                    return match ratatui::crossterm::event::poll(std::time::Duration::ZERO) {
                        Ok(true) => match ratatui::crossterm::event::read() {
                            Ok(ev) => super::events::crossterm_to_uievents(ev),
                            Err(_) => Vec::new(),
                        },
                        // Readiness without a complete event yet (e.g. a
                        // split escape sequence) — loop back for another
                        // slice instead of returning nothing.
                        Ok(false) => continue,
                        Err(_) => Vec::new(),
                    };
                }
                // No reliable hangup signal for this fd — fall back to
                // delegating the whole slice straight to crossterm.
                super::backend::StdinReadiness::Unguarded => {
                    match ratatui::crossterm::event::poll(std::time::Duration::from_millis(250)) {
                        Ok(true) => {
                            return match ratatui::crossterm::event::read() {
                                Ok(ev) => super::events::crossterm_to_uievents(ev),
                                Err(_) => Vec::new(),
                            };
                        }
                        Ok(false) => continue,
                        Err(_) => return Vec::new(),
                    }
                }
            }
        }
    }

    /// Run `picker` through [`Self::run_nested_dialog_loop`]: paint it
    /// over the whole dialog viewport, resolve each event through its own
    /// input handling, apply every browsing change, and return every
    /// confirmed path ([`PathPicker::confirmed_paths`]; `None` when dismissed).
    fn run_path_picker<K: PickerKind>(&self, picker: PathPicker<K>) -> Option<Vec<PathBuf>> {
        let picker = RefCell::new(picker);
        self.run_nested_dialog_loop(
            |backend, viewport| {
                let _ = backend.draw_dyn(viewport, &*picker.borrow(), &());
            },
            |event, _backend, viewport| {
                let visible_rows = (viewport.height as usize).saturating_sub(PALETTE_CHROME_ROWS);
                let handled = picker.borrow().handle_event(event, visible_rows);
                match handled {
                    Handled::Event(PathPickerAction::Confirmed { path }) => {
                        NestedDialogStep::Resolved(picker.borrow().confirmed_paths(path))
                    }
                    Handled::Event(PathPickerAction::Cancelled) => NestedDialogStep::Cancelled,
                    Handled::Event(change) => {
                        picker.borrow_mut().apply(&change, visible_rows);
                        NestedDialogStep::Continue
                    }
                    _ => NestedDialogStep::Continue,
                }
            },
        )
    }

    /// Draw-and-read nested loop shared by [`Self::show_file_open_dialog`],
    /// [`Self::show_file_save_dialog`], and [`Self::show_message_dialog`]
    /// — the TUI counterpart of `GtkPlatformServices::pump_until_ready`.
    /// See the module doc's "Dialogs" section for the full
    /// design.
    ///
    /// Returns `None` immediately if no [`Self::dialog_surface`] is
    /// wired, or once it can no longer be sized (no controlling
    /// terminal). `draw` paints one frame given the current viewport;
    /// `handle_event` processes one input event against that same
    /// viewport and reports whether the loop should keep going.
    fn run_nested_dialog_loop<T>(
        &self,
        mut draw: impl FnMut(&mut dyn Backend, Rect),
        mut handle_event: impl FnMut(&UiEvent, &dyn Backend, Rect) -> NestedDialogStep<T>,
    ) -> Option<T> {
        let surface = self.dialog_surface.borrow().clone()?;
        let mut scratch = TuiBackend::new();
        loop {
            let size = surface.borrow().dialog_size()?;
            let viewport = Rect::new(0.0, 0.0, size.width as f32, size.height as f32);
            scratch.begin_frame(crate::Viewport::new(
                size.width as f32,
                size.height as f32,
                1.0,
            ));
            surface.borrow_mut().draw_dialog_frame(&mut |frame| {
                scratch.enter_frame_scope(frame, |b| draw(b, viewport));
            });
            scratch.end_frame();
            // Drawn through the shared `Terminal`, not the live runner's
            // own backend — its buffer and Sixel placement cache don't
            // know the dialog's chrome just covered their cells.
            self.pending_full_repaint.set(true);

            for event in self.next_dialog_events() {
                match handle_event(&event, &scratch, viewport) {
                    NestedDialogStep::Resolved(v) => return Some(v),
                    NestedDialogStep::Cancelled => return None,
                    NestedDialogStep::Continue => {}
                }
            }
        }
    }
}

impl Default for TuiPlatformServices {
    fn default() -> Self {
        Self::new()
    }
}

impl PlatformServices for TuiPlatformServices {
    fn clipboard(&self) -> &dyn Clipboard {
        self.installed_clipboard
            .get()
            .map_or(&self.clipboard, |installed| &**installed)
    }

    /// Nested draw-and-read loop over a [`FilePicker`] in
    /// [`FilePickerMode::Open`] — see the module doc's "Dialogs" section.
    /// `opts.initial_dir` seeds the browsing root (falling back to the
    /// process's current directory); `opts.filters` restricts which files
    /// are listed. `opts.title`/`opts.initial_filename` don't apply to an
    /// *open* dialog and are ignored, matching
    /// [`crate::backend::FileDialogOptions`]'s own doc ("ignored by
    /// `show_file_open_dialog`"). In `Open` mode the picker takes `-`, `j`
    /// and `k` as navigation before typing (see `FilePicker`'s module
    /// doc), so a file named e.g. `my-app.rs` can't be typed into the
    /// filter; arrow keys still reach it. Unlike `Open`,
    /// [`Self::show_file_save_dialog`] types those characters, so the
    /// destination filename can contain them.
    fn show_file_open_dialog(&self, opts: FileDialogOptions) -> Option<PathBuf> {
        self.run_path_picker(FilePicker::from_dialog_options(FilePickerMode::Open, opts))?
            .pop()
    }

    /// Nested draw-and-read loop over a [`FilePicker`] in
    /// [`FilePickerMode::Open`] with [`FilePicker::with_multi_select`]
    /// turned on — see [`Self::show_file_open_dialog`]'s doc for the
    /// shared shape. `Tab` marks/unmarks the highlighted row; `Enter`
    /// resolves through [`PathPicker::confirmed_paths`].
    fn show_file_open_dialog_multi(&self, opts: FileDialogOptions) -> Option<Vec<PathBuf>> {
        let picker = FilePicker::from_dialog_options(FilePickerMode::Open, opts);
        self.run_path_picker(picker.with_multi_select(true))
    }

    /// Nested draw-and-read loop over a [`FilePicker`] in
    /// [`FilePickerMode::Save`] — see [`Self::show_file_open_dialog`]'s
    /// doc for the shared shape. `opts.initial_filename` seeds the
    /// destination filename (the picker's query field — see `FilePicker`'s
    /// module doc for why the two are the same field in Save mode). Unlike
    /// [`Self::show_file_open_dialog`] and [`Self::show_folder_open_dialog`],
    /// `-`/`j`/`k` are *not* navigation here: the query doubles as the
    /// destination filename, so those three characters must type in
    /// unchanged (`journal.md`, `my-notes.txt`, `Makefile-k8s`). Arrow
    /// keys still move the selection.
    fn show_file_save_dialog(&self, opts: FileDialogOptions) -> Option<PathBuf> {
        let picker = FilePicker::from_dialog_options(FilePickerMode::Save, opts);
        self.run_path_picker(picker)?.pop()
    }

    /// Nested draw-and-read loop over a [`FolderPicker`] — see
    /// [`Self::show_file_open_dialog`]'s doc for the shared shape.
    /// `opts.initial_dir` seeds the browsing root (falling back to the
    /// process's current directory); `opts.initial_filename`/
    /// `opts.filters` don't apply to a directory chooser and are ignored,
    /// matching [`crate::backend::FileDialogOptions`]'s own doc on those
    /// two fields. `opts.title` *does* apply on GTK/Win/macOS, but TUI
    /// ignores it too: the folder picker always titles its palette
    /// `"Open Folder {root}"` with no override. This does not make
    /// `BackendCaps::folder_dialogs` `true` on `TuiBackend` — see the
    /// module doc's "Dialogs" section for why. The picker takes `-`, `j`
    /// and `k` as navigation before typing, so a folder named e.g.
    /// `my-app` can't be typed into the filter — arrow keys still reach it.
    fn show_folder_open_dialog(&self, opts: FileDialogOptions) -> Option<PathBuf> {
        self.run_path_picker(FolderPicker::from_dialog_options(opts))?
            .pop()
    }

    /// Nested draw-and-read loop over a [`crate::compose::MessageDialog`] —
    /// see the module doc's "Dialogs" section.
    fn show_message_dialog(&self, opts: MessageDialogOptions) -> Option<MessageDialogChoice> {
        let (dialog, mut state) = (MessageDialog::new(opts), MessageDialogState::default());
        self.run_nested_dialog_loop(
            |backend, viewport| _ = backend.draw_dyn(viewport, &dialog, &()),
            |event, backend, _viewport| match dialog.handle_event(&mut state, event, backend) {
                Handled::Event(id) => NestedDialogStep::Resolved(id),
                Handled::Consumed | Handled::Ignored => NestedDialogStep::Continue,
            },
        )
    }

    /// A genuine best-effort degrade — see the module doc's
    /// "Notifications" section for the full story. Exactly one leg
    /// delivers per call, chosen by [`terminal_renders_notification_osc`]
    /// rather than by whether a write merely succeeded: the OSC 9/777
    /// escape leg ([`emit_notification_osc`]) when the current terminal
    /// is on that allow-list, the native `osascript`/`notify-send`
    /// command-line notifier otherwise — including as a fallback when the
    /// terminal is on the allow-list but the escape write itself still
    /// didn't reach a target. `n.tag()` carries into the `notify-send` leg
    /// via [`notify_send_args`]/[`crate::desktop::notification_request_id`]
    /// as its replace hint.
    fn send_notification(&self, n: Notification) -> ServiceResult<()> {
        let terminal_renders_osc = terminal_renders_notification_osc();
        let escape_write_succeeded = terminal_renders_osc && emit_notification_osc(&n);
        if escape_write_succeeded {
            return Ok(());
        }
        if should_spawn_native_notifier(terminal_renders_osc, escape_write_succeeded) {
            #[cfg(target_os = "macos")]
            {
                let _ = crate::desktop::tui_macos_notify_command(&n.title, &n.body, n.is_silent())
                    .spawn();
            }
            #[cfg(all(unix, not(target_os = "macos")))]
            {
                let (request_id, title, body) = notify_send_args(&n);
                let _ = crate::desktop::tui_notify_send_command(&title, &body, Some(&request_id))
                    .spawn();
            }
        }
        Ok(())
    }

    /// Infallible wrapper over [`Self::open_url_result`], discarding its
    /// outcome — see that method's doc (and the module doc's "URL opening
    ///" section) for what actually happens here. Kept
    /// alongside the fallible twin per D-009 seam 2 / `PRIMITIVE_RULES.md`
    /// rule 2 ("new function alongside the old one"): both existing
    /// consumers, which only ever call `open_url`, keep compiling
    /// untouched while gaining the real behavior for free.
    fn open_url(&self, url: &str) {
        let _ = self.open_url_result(url);
    }

    /// Genuinely opens `url`, rather than #949's honest but
    /// unconditional `Err(BackendError::Unsupported)`. First validates
    /// `url` via [`crate::desktop::validate_open_url`] — rejecting a bare
    /// path, a `javascript:`/`data:` scheme, or a `file:` URL that points
    /// at an executable or app bundle, so this method stays "open a URL
    /// in a browser", not "run whatever string a caller hands it" — then
    /// tries the platform URL opener
    /// ([`crate::desktop::try_open_with_default`] — `xdg-open`/`open` on
    /// Unix, `ShellExecuteW` directly on Windows, never a shell); if it
    /// can't even launch (no desktop session, opener binary missing),
    /// falls back to an OSC 8 hyperlink ([`emit_osc8_hyperlink`]) so a
    /// capable terminal still makes the URL clickable. Only reports
    /// `Err(BackendError::Unsupported)` when validation fails or *neither*
    /// opener leg reached anything — see the module doc for the full
    /// three-step story.
    fn open_url_result(&self, url: &str) -> ServiceResult<()> {
        crate::desktop::validate_open_url(url)?;
        open_url_via(url, |u| {
            crate::desktop::try_open_with_default(std::ffi::OsStr::new(u))
        })
    }

    /// Delegates to [`crate::desktop::reveal_in_file_manager`]
    /// — `open -R` on macOS, `ShellExecuteW`-driven Explorer `/select,` on
    /// Windows, `org.freedesktop.FileManager1.ShowItems` over D-Bus
    /// (falling back to opening the parent directory) on Linux/BSD. Used
    /// to be an unconditional `Err(BackendError::Unsupported)` (issue
    /// #956) — see that shared function's doc, and the module doc's
    /// `shell.*` parity section, for why that was never actually earned:
    /// a terminal has no file-manager *window* of its own, but a desktop
    /// session running underneath it plainly does.
    fn reveal_in_file_manager(&self, path: &Path) -> ServiceResult<()> {
        crate::desktop::reveal_in_file_manager(path)
    }

    /// [`crate::desktop::open_with_default`] — the same
    /// idea [`Self::open_url_result`] above uses for a URL,
    /// applied to a filesystem path instead: a terminal running inside a
    /// desktop session (the common case — most TUI apps run in a
    /// graphical terminal emulator, not a bare VT) can still launch the
    /// OS's default handler for a *file*. `xdg-open`/`open` on Unix,
    /// `ShellExecuteW` directly on Windows — the exact same opener
    /// `macos::services`/`win::services`'s `open_path` now share, so a
    /// Windows Terminal host gets real support here too instead of the
    /// pre-#1087 `Err(BackendError::Unsupported)`. Best-effort: a
    /// successful launch reports `Ok(())` even though the opener may
    /// itself fail asynchronously with no way for this call to observe it
    /// (same "launch succeeded, outcome unknown" contract
    /// [`crate::tui::services::write_clipboard_via_native_tool`]'s
    /// tool-spawn leg already has).
    fn open_path(&self, path: &Path) -> ServiceResult<()> {
        crate::desktop::open_with_default(path.as_os_str())
    }

    /// [`crate::desktop::move_to_trash`] — genuinely **full**
    /// support on TUI, not a degrade: the `trash` crate needs only a
    /// filesystem, no live desktop/window-server session, so this is the
    /// exact same implementation GTK/macOS/Win-GUI use. See that
    /// function's doc and the module doc's "TUI story" note.
    fn move_to_trash(&self, path: &Path) -> ServiceResult<()> {
        crate::desktop::move_to_trash(path)
    }

    /// [`crate::desktop::restore_from_trash`] — full support on a TUI
    /// built for Windows or a freedesktop.org trash-spec Unix (the same
    /// filesystem-only path `move_to_trash` already has there); an honest
    /// `Err(BackendError::Unsupported)` on a TUI built for macOS, since
    /// that function's own doc explains the `trash` crate's `os_limited`
    /// module — the only part able to list/restore a specific item — has
    /// no macOS implementation to delegate to.
    fn restore_from_trash(&self, path: &Path) -> ServiceResult<()> {
        crate::desktop::restore_from_trash(path)
    }

    /// Suspend this session's terminal negotiation
    /// ([`TerminalSuspend::suspend`]), spawn `argv[0]` with `argv[1..]`
    /// as its arguments inheriting stdin/stdout/stderr directly, wait for
    /// it to exit, then resume ([`TerminalSuspend::resume`]) regardless
    /// of how the child exited. `Err(BackendError::Unsupported)` with no
    /// terminal touched when no live session is wired (see
    /// [`TuiPlatformServices::terminal_suspend`]'s doc — unit tests and
    /// [`crate::tui::testing::TuiDriver`] never wire one).
    fn run_in_terminal(&self, argv: &[String]) -> ServiceResult<()> {
        let Some((program, args)) = argv.split_first() else {
            return Err(BackendError::PlatformFailure {
                context: "run_in_terminal: argv is empty".to_string(),
            });
        };
        let mut guard = self.terminal_suspend.borrow_mut();
        let Some(suspend) = guard.as_mut() else {
            return Err(BackendError::Unsupported);
        };
        suspend
            .suspend()
            .map_err(|err| BackendError::PlatformFailure {
                context: format!("run_in_terminal: suspending the terminal failed: {err}"),
            })?;
        let spawn_result = std::process::Command::new(program).args(args).status();
        // Resume unconditionally — a child that failed to spawn, or that
        // exited nonzero, must not leave the terminal stuck outside its
        // negotiated modes.
        let resume_result = suspend.resume();
        // The child had the real screen; whether or not resume itself
        // reported an error, ratatui's buffer and the Sixel placement
        // cache no longer match what's physically there.
        self.pending_full_repaint.set(true);
        // A nonzero exit is the child's own business (`vim :cq`, a
        // `$PAGER` closed with `q`) — only a spawn failure is reported.
        spawn_result.map_err(|err| BackendError::PlatformFailure {
            context: format!("run_in_terminal: spawning {program:?} failed: {err}"),
        })?;
        resume_result.map_err(|err| BackendError::PlatformFailure {
            context: format!("run_in_terminal: resuming the terminal failed: {err}"),
        })
    }

    /// [`crate::desktop::list_trash`] — same targets as [`Self::restore_from_trash`].
    fn list_trash(&self) -> ServiceResult<Vec<TrashItem>> {
        crate::desktop::list_trash()
    }

    /// [`crate::desktop::list_handlers`] — real on freedesktop.org-Unix
    /// only (shells out to `xdg-mime`/`gio`), `Unsupported` on macOS and
    /// Windows under a terminal — see that function's own doc.
    fn list_handlers(&self, path: &Path) -> ServiceResult<Vec<HandlerApp>> {
        crate::desktop::list_handlers(path)
    }

    /// [`crate::desktop::open_with`] — same targets as [`Self::list_handlers`].
    fn open_with(&self, path: &Path, handler_id: &str) -> ServiceResult<()> {
        crate::desktop::open_with(path, handler_id)
    }

    /// BEL (`\x07`), written to both stdout and (Unix) `/dev/tty` for the
    /// same reliability reason [`TuiClipboard::write_text`]'s OSC 52 leg
    /// writes to both: stdout may be redirected away from
    /// the terminal by a wrapper script, but `/dev/tty` always reaches
    /// the controlling terminal directly. Arguably the most *honest* of
    /// this issue's four TUI overrides — BEL is a terminal's only
    /// notification channel, so this is full support, not a fallback.
    fn beep(&self) -> ServiceResult<()> {
        use std::io::Write;
        let _ = std::io::stdout().write_all(b"\x07");
        let _ = std::io::stdout().flush();
        #[cfg(unix)]
        if let Ok(mut tty) = std::fs::OpenOptions::new().write(true).open("/dev/tty") {
            let _ = tty.write_all(b"\x07");
            let _ = tty.flush();
        }
        Ok(())
    }

    /// The honest TUI degrade — see
    /// `crate::tui::caps::detect_system_theme`'s doc for exactly what
    /// signal this reads (`COLORFGBG`) and why there is no OSC 11 live
    /// probe here yet. `Err(BackendError::Unsupported)` on any terminal
    /// that doesn't set `COLORFGBG` (the majority — xterm, GNOME
    /// Terminal, kitty, WezTerm, iTerm2, Alacritty, Windows Terminal all
    /// leave it unset).
    fn system_theme(&self) -> ServiceResult<SystemTheme> {
        super::caps::detect_system_theme().ok_or(BackendError::Unsupported)
    }

    /// A truthful degrade, not `Unsupported` (issue #959, see the crate's
    /// `CLAUDE.md` "TUI story" note for this issue): one [`Display`]
    /// whose `bounds`/`work_area` are both the terminal's cell grid —
    /// `crossterm::terminal::size()`, the same query
    /// [`crate::tui::run::paint_frame`]'s own doc names as reaching the
    /// process's real controlling terminal (`/dev/tty` on Unix) rather
    /// than whatever `Write` sink a backend happens to be constructed
    /// with. `scale` is always `1.0` (a cell has no DPI concept) and
    /// `primary` is always `true` (one grid, trivially the only one).
    ///
    /// `Err(BackendError::PlatformFailure)` when that query itself fails
    /// — no controlling terminal at all (piped stdout, `cargo test`'s
    /// captured output with no pty attached). An honest outcome for a
    /// headless environment that genuinely has no terminal size to
    /// report, not a bug to paper over with a guessed value.
    fn displays(&self) -> ServiceResult<Vec<Display>> {
        let (width, height) =
            ratatui::crossterm::terminal::size().map_err(|e| BackendError::PlatformFailure {
                context: format!("crossterm::terminal::size: {e}"),
            })?;
        let bounds = Rect::new(0.0, 0.0, width as f32, height as f32);
        Ok(vec![Display {
            bounds,
            work_area: bounds,
            scale: 1.0,
            primary: true,
        }])
    }

    /// **Deliberately not overridden** — kept explicit purely so a reader
    /// scanning this file for #959 coverage finds this note instead of
    /// wondering why the method is missing (same posture
    /// [`Self::reveal_in_file_manager`]'s doc explains for an identical
    /// case). A terminal has no synchronous "where is the mouse right
    /// now" query at all — only `UiEvent::MouseMoved`, delivered when
    /// the terminal's mouse-tracking mode is on, and only ever in cell
    /// coordinates relative to this terminal's own grid, not a
    /// cross-display screen position. `Err(BackendError::Unsupported)`,
    /// the trait's own default, is the honest final answer here.
    fn cursor_screen_point(&self) -> ServiceResult<Point> {
        Err(BackendError::Unsupported)
    }

    /// A truthful degrade, not a silent `Unsupported`: a terminal app has
    /// no package format this backend controls, so it can't actually
    /// download or stage anything, but it can still tell a host an
    /// update exists. [`TuiUpdateService::download_and_stage`] emits an
    /// "update available: …" diagnostic through [`crate::diagnostics`]
    /// before returning the same `Unsupported` every other backend's
    /// default does.
    fn update_service(&self) -> &dyn UpdateService {
        static SERVICE: TuiUpdateService = TuiUpdateService;
        &SERVICE
    }

    // `begin_power_save_block`/`end_power_save_block` and
    // `login_item_enabled` all fall through to the trait's own
    // `Unsupported` default — a terminal has no sleep-inhibitor API and
    // no OS login-item registration to query, so there is no honest
    // non-error answer to give for any of the three. See this module's
    // "Login items" doc section and `power`'s module doc. Left
    // unoverridden (rather than restated here) so that default is the
    // one place this behavior lives, the same posture
    // `add_recent_document`/`clear_recent_documents`/`set_dock_menu`
    // already have below.

    // `add_recent_document`, `clear_recent_documents`, and `set_dock_menu`
    // all fall through to the trait's own `Unsupported` default — see
    // this module's "Recent documents / Dock menu" doc section above for
    // why a terminal has no honest "success" value for any of the three.
    // Left unoverridden (rather than restated here) so that default is
    // the one place this behavior lives.

    /// Delegates to [`crate::desktop::icon_for_path`] — `qlmanage -t -i`
    /// on macOS, `gio info`'s themed icon name resolved against the
    /// active GTK icon theme (walking its inherited themes down to
    /// `hicolor`) on Linux/BSD. See that function's own doc for the full
    /// per-platform story and the Windows gap.
    fn icon_for_path(&self, path: &Path, size: u32) -> ServiceResult<ImageSource> {
        crate::desktop::icon_for_path(path, size)
    }

    /// Delegates to [`crate::desktop::thumbnail_for_path`] — `qlmanage
    /// -t` on macOS, the freedesktop.org thumbnail cache on Linux/BSD.
    /// See that function's own doc for the full per-platform story and
    /// the Windows gap.
    fn thumbnail_for_path(&self, path: &Path, size: u32) -> ServiceResult<ImageSource> {
        crate::desktop::thumbnail_for_path(path, size)
    }

    fn platform_name(&self) -> &'static str {
        "tui"
    }
}

/// [`UpdateService`] for the TUI backend. Every method falls back to the
/// trait's own `Unsupported` default except [`Self::download_and_stage`],
/// which first surfaces the update as a diagnostic — see this type's
/// use in [`TuiPlatformServices::update_service`].
struct TuiUpdateService;

impl UpdateService for TuiUpdateService {
    fn download_and_stage(&self, info: &UpdateInfo) -> ServiceResult<StagedUpdate> {
        diagnostics::emit(format!("update available: {}", info.version));
        Err(BackendError::Unsupported)
    }
}

#[cfg(test)]
mod update_service_tests {
    use super::*;
    use crate::update::UpdateFeed;
    use std::sync::{Arc, Mutex};

    // Shares the process-global diagnostics sink slot with every other
    // test that calls `set_sink`/`clear_sink` — see
    // `diagnostics::test_guard`'s doc.
    fn guard() -> std::sync::MutexGuard<'static, ()> {
        diagnostics::test_guard()
    }

    #[test]
    fn check_for_update_and_apply_on_quit_stay_unsupported() {
        let service = TuiPlatformServices::new();
        let feed = UpdateFeed::new("https://example.com/appcast.xml");
        assert_eq!(
            service.update_service().check_for_update(&feed),
            Err(BackendError::Unsupported)
        );

        let info = UpdateInfo::new("1.2.3", "notes", "https://example.com/v1.2.3", "sig");
        let staged = StagedUpdate::new(info);
        assert_eq!(
            service.update_service().apply_on_quit(staged),
            Err(BackendError::Unsupported)
        );
    }

    #[test]
    fn download_and_stage_emits_the_available_version_then_degrades() {
        let _g = guard();
        let received: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let received_in_sink = Arc::clone(&received);
        diagnostics::set_sink(move |msg: &str| {
            received_in_sink.lock().unwrap().push(msg.to_string());
        });

        let service = TuiPlatformServices::new();
        let info = UpdateInfo::new("1.2.3", "notes", "https://example.com/v1.2.3", "sig");
        let result = service.update_service().download_and_stage(&info);

        assert_eq!(result, Err(BackendError::Unsupported));
        assert_eq!(
            received.lock().unwrap().as_slice(),
            ["update available: 1.2.3"]
        );
        diagnostics::clear_sink();
    }
}

#[cfg(test)]
mod power_save_block_tests {
    use super::*;
    use crate::power::{BlockerId, PowerSaveKind};

    /// A terminal has no sleep-inhibitor API to call into — `begin`/
    /// `end_power_save_block` stay at the trait's own `Unsupported`
    /// default, the same answer GTK/macOS/Win give (none of them
    /// override either method). Callers must be able to tell "this
    /// backend can't hold the machine awake" from "it did and is now
    /// holding it", so a faked-up blocker id that never asked the OS for
    /// anything is not an honest `Ok`.
    #[test]
    fn begin_and_end_stay_unsupported() {
        let service = TuiPlatformServices::new();
        assert_eq!(
            service.begin_power_save_block(PowerSaveKind::PreventDisplaySleep),
            Err(BackendError::Unsupported)
        );
        assert_eq!(
            service.end_power_save_block(BlockerId::next()),
            Err(BackendError::Unsupported)
        );
    }

    #[test]
    fn on_battery_and_thermal_state_stay_unsupported() {
        let service = TuiPlatformServices::new();
        assert_eq!(service.on_battery(), Err(BackendError::Unsupported));
        assert_eq!(service.thermal_state(), Err(BackendError::Unsupported));
    }

    #[test]
    fn global_shortcuts_stay_unsupported() {
        use crate::accelerator::KeyBinding;
        use crate::accelerator::{Accelerator, AcceleratorId, AcceleratorScope, GlobalShortcutId};

        let service = TuiPlatformServices::new();
        let accel = Accelerator {
            id: AcceleratorId::new("app.summon"),
            binding: KeyBinding::Literal("<C-S-space>".to_string()),
            scope: AcceleratorScope::Global,
            label: None,
        };
        assert_eq!(
            service.register_global_shortcut(accel),
            Err(BackendError::Unsupported)
        );
        assert_eq!(
            service.unregister_global_shortcut(GlobalShortcutId::next()),
            Err(BackendError::Unsupported)
        );
        assert_eq!(
            service.unregister_all_global_shortcuts(),
            Err(BackendError::Unsupported)
        );
    }
}

/// Pins [`crate::backend::PlatformServices::app_path`]'s default body end
/// to end through [`TuiPlatformServices`], which — like every other
/// backend — overrides nothing and relies entirely on that default. See
/// `paths`'s own module doc for why the TUI story is full support, not a
/// degrade.
#[cfg(test)]
mod app_path_tests {
    use super::*;
    use crate::backend::PlatformServices;
    use crate::paths::{self, AppPathKind};

    fn guard() -> std::sync::MutexGuard<'static, ()> {
        paths::test_guard()
    }

    #[test]
    fn resolves_a_user_data_path_scoped_by_the_app_identifier() {
        let _g = guard();
        paths::clear_app_identifier();
        paths::set_app_identifier("quadraui-tui-services-app-path-test");

        let service = TuiPlatformServices::new();
        let resolved = service
            .app_path(AppPathKind::UserData)
            .expect("UserData should resolve on every platform this crate supports");
        assert!(
            resolved
                .to_string_lossy()
                .contains("quadraui-tui-services-app-path-test"),
            "{resolved:?} should be scoped by the app identifier"
        );

        paths::clear_app_identifier();
    }
}

#[cfg(test)]
mod message_dialog_tests {
    use super::*;
    use crate::backend::MessageDialogOptions;

    /// `show_message_dialog` now drives a real nested
    /// draw-and-read loop over `MessageDialog` — but that loop
    /// needs somewhere to paint (`set_dialog_surface`), which a bare
    /// `TuiPlatformServices::new()` never wires. This pins the resulting
    /// degrade: `None`, not a panic, mirroring
    /// `GtkPlatformServices::show_message_dialog`'s identical "no window
    /// wired yet" shape. See `dialog_tests` below for the real, wired
    /// round trip this issue's acceptance bar actually asks for.
    #[test]
    fn show_message_dialog_returns_none_when_no_surface_wired() {
        let services = TuiPlatformServices::new();
        let opts = MessageDialogOptions {
            title: "Unsaved Changes".to_string(),
            body: "Do you want to save?".to_string(),
            buttons: Vec::new(),
            severity: None,
        };
        assert!(services.show_message_dialog(opts).is_none());
    }

    /// `show_folder_open_dialog` drives the same kind of nested
    /// draw-and-read loop as `show_message_dialog` above, over
    /// `FolderPicker` instead — same "no surface wired yet"
    /// degrade applies. See `dialog_tests` below for the real, wired
    /// confirm/cancel round trips.
    #[test]
    fn show_folder_open_dialog_returns_none_when_no_surface_wired() {
        let services = TuiPlatformServices::new();
        assert!(services
            .show_folder_open_dialog(FileDialogOptions::default())
            .is_none());
    }

    // `open_url_result` now delegates to `crate::desktop::try_open_with_default`.
    // Deliberately not pinned by a test that calls the real `open_url_result`:
    // on a host with a real desktop opener (e.g. macOS's `open`), that would
    // actually launch a browser. See `open_url_tests` below for the acceptance-bar
    // coverage instead — it exercises the same "opener present → `Ok`",
    // "opener absent → OSC 8 fallback" logic through `open_url_via` with a
    // harmless stand-in command.

    // `reveal_in_file_manager` now delegates to `crate::desktop::reveal_in_file_manager`.
    // Deliberately not pinned by a test that calls the real method here: on macOS
    // this would genuinely spawn Finder, and on Linux with a live session bus and
    // file manager, it would genuinely pop a window. See `crate::desktop`'s own
    // `reveal_in_file_manager_tests` for acceptance-bar coverage instead — command
    // construction per platform plus the "every leg fails → `Unsupported`" outcome.

    /// BEL is a terminal's only notification channel — this
    /// pins that `beep` reports success (rather than the trait's
    /// `Unsupported` default) on every host this runs on, since writing
    /// to stdout/`/dev/tty` never depends on a live desktop session the
    /// way `open_path`/`move_to_trash` might. Doesn't assert on the
    /// actual bytes written (stdout isn't captured here) — just that this
    /// backend claims real support instead of silently degrading.
    #[test]
    fn beep_reports_success() {
        let services = TuiPlatformServices::new();
        assert_eq!(services.beep(), Ok(()));
    }

    /// A terminal has no synchronous cursor-position query
    /// — `cursor_screen_point` always reports `Unsupported`, on every
    /// host this runs on (no environment dependency, unlike `displays`
    /// below).
    #[test]
    fn cursor_screen_point_always_reports_unsupported_on_tui() {
        let services = TuiPlatformServices::new();
        assert_eq!(
            services.cursor_screen_point(),
            Err(BackendError::Unsupported)
        );
    }

    /// `displays` reads the real controlling terminal via
    /// `crossterm::terminal::size()` — genuinely environment-dependent
    /// (no pty under `cargo test`'s captured output is a real,
    /// non-bug `Err`, same "skip rather than fail" posture
    /// `backend::secret_store_tests`' `answered` helper documents for an
    /// unreachable OS credential store). When it *does* answer, pin the
    /// honest-degrade shape this backend promises: exactly one display,
    /// `work_area == bounds`, `scale == 1.0`, `primary == true`.
    #[test]
    #[allow(clippy::print_stderr)]
    fn displays_reports_one_cell_grid_display_or_skips_headless() {
        let services = TuiPlatformServices::new();
        match services.displays() {
            Ok(displays) => {
                assert_eq!(displays.len(), 1);
                let d = displays[0];
                assert_eq!(d.work_area, d.bounds);
                assert_eq!(d.scale, 1.0);
                assert!(d.primary);
            }
            Err(e) => {
                eprintln!(
                    "skipping: displays() failed in this environment ({e:?}) — no controlling \
                     terminal attached (piped/captured output, no pty)"
                );
            }
        }
    }

    /// A terminal has no OS login-item registration to query — this pins
    /// the trait's own `Unsupported` default, the same answer GTK/
    /// macOS/Win give (none of them override this method either), on
    /// every host this runs on (no environment dependency, unlike
    /// `displays` above). A faked-up `Ok(false)` would read as "this app
    /// is not registered to start at login", which this backend has no
    /// way to actually know.
    #[test]
    fn login_item_enabled_always_reports_unsupported_on_tui() {
        let services = TuiPlatformServices::new();
        assert_eq!(
            services.login_item_enabled(),
            Err(BackendError::Unsupported)
        );
    }

    /// A terminal has no OS-level recent-documents list to add to — this
    /// pins the typed degrade documented in the module doc's "Recent
    /// documents / Dock menu" section: the call stays `Unsupported`
    /// rather than discarding the path and reporting success.
    #[test]
    fn add_recent_document_stays_unsupported_on_tui() {
        let services = TuiPlatformServices::new();
        assert_eq!(
            services.add_recent_document(std::path::Path::new("/tmp/report.pdf")),
            Err(BackendError::Unsupported)
        );
    }

    /// Same typed-degrade story as [`add_recent_document_stays_unsupported_on_tui`]:
    /// there is no list on this backend to clear.
    #[test]
    fn clear_recent_documents_stays_unsupported_on_tui() {
        let services = TuiPlatformServices::new();
        assert_eq!(
            services.clear_recent_documents(),
            Err(BackendError::Unsupported)
        );
    }

    /// A terminal has no Dock icon to attach a menu to, mirroring
    /// [`add_recent_document_stays_unsupported_on_tui`] above.
    #[test]
    fn set_dock_menu_stays_unsupported_on_tui() {
        use crate::primitives::context_menu::{ContextMenu, ContextMenuPlacement};
        use crate::types::WidgetId;

        let services = TuiPlatformServices::new();
        let menu = ContextMenu {
            id: WidgetId::new("dock-menu"),
            items: Vec::new(),
            selected_idx: 0,
            bg: None,
            placement: ContextMenuPlacement::AnchorPoint,
            glyphs: Default::default(),
        };
        assert_eq!(
            services.set_dock_menu(&menu),
            Err(BackendError::Unsupported)
        );
    }

    /// Same typed-degrade story as the three methods above — see the
    /// module doc's "Recent documents / Dock menu" section.
    #[test]
    fn set_jump_list_stays_unsupported_on_tui() {
        use crate::backend::JumpListItem;

        let services = TuiPlatformServices::new();
        let items = [JumpListItem::new().with_title("Recent project")];
        assert_eq!(
            services.set_jump_list(&items),
            Err(BackendError::Unsupported)
        );
    }
}

/// Issue #965 acceptance bar: prove the nested dialog loop returns a real
/// user choice — a selected path, a saved path, a pressed button — not
/// merely that it doesn't panic. Every test here wires a real
/// `ratatui::Terminal<TestBackend>` via `set_dialog_surface` and a
/// scripted `UiEvent` sequence via `queue_dialog_events`, then calls the
/// `PlatformServices` method exactly as an app would — the *same*
/// `FilePicker`/`FolderPicker`/`MessageDialog`
/// input handling and `TuiBackend` paint path production uses, with no live
/// terminal involved. See the module doc's "Dialogs" section.
#[cfg(test)]
mod dialog_tests {
    use super::*;
    use crate::backend::{MessageDialogButton, MessageDialogOptions};
    use crate::types::WidgetId;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    /// Wire a fresh `TuiPlatformServices` to a headless `TestBackend`
    /// surface, so its nested dialog loop has somewhere to paint without
    /// a live terminal.
    fn wired_services(width: u16, height: u16) -> TuiPlatformServices {
        let services = TuiPlatformServices::new();
        let terminal = Terminal::new(TestBackend::new(width, height)).expect("TestBackend");
        let surface: Rc<RefCell<dyn DialogSurface>> = Rc::new(RefCell::new(terminal));
        services.set_dialog_surface(surface);
        services
    }

    fn key_char(c: char) -> UiEvent {
        UiEvent::KeyPressed {
            key: Key::Char(c),
            modifiers: Modifiers::default(),
            repeat: false,
        }
    }

    fn key_named(k: NamedKey) -> UiEvent {
        UiEvent::KeyPressed {
            key: Key::Named(k),
            modifiers: Modifiers::default(),
            repeat: false,
        }
    }

    #[test]
    fn show_file_open_dialog_confirms_a_selected_path() {
        let tmp = tempfile::tempdir().expect("tempdir");
        std::fs::write(tmp.path().join("target.txt"), b"").expect("write file");
        let services = wired_services(60, 20);
        // Filter down to the one file whose name contains "targ", then
        // confirm it — the fuzzy filter drops the unrelated ".." entry
        // along the way (it has no "t"/"a"/"r"/"g" subsequence).
        services.queue_dialog_events(vec![
            key_char('t'),
            key_char('a'),
            key_char('r'),
            key_char('g'),
            key_named(NamedKey::Enter),
        ]);
        let opts = FileDialogOptions {
            initial_dir: Some(tmp.path().to_path_buf()),
            ..Default::default()
        };
        let result = services.show_file_open_dialog(opts);
        assert_eq!(result, Some(tmp.path().join("target.txt")));
    }

    #[test]
    fn show_file_open_dialog_cancelled_returns_none() {
        let tmp = tempfile::tempdir().expect("tempdir");
        std::fs::write(tmp.path().join("target.txt"), b"").expect("write file");
        let services = wired_services(60, 20);
        services.queue_dialog_events(vec![key_named(NamedKey::Escape)]);
        let opts = FileDialogOptions {
            initial_dir: Some(tmp.path().to_path_buf()),
            ..Default::default()
        };
        assert_eq!(services.show_file_open_dialog(opts), None);
    }

    /// A nested dialog loop draws through the shared `Terminal`, covering
    /// whatever the live runner's own backend last painted there — so it
    /// must leave [`TuiPlatformServices::take_pending_full_repaint`] set
    /// regardless of how the dialog was dismissed. Regression test for a
    /// Sixel image staying blank (or showing the file picker's leftovers)
    /// after a nested dialog closes.
    #[test]
    fn a_dismissed_dialog_marks_a_pending_full_repaint() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let services = wired_services(60, 20);
        services.queue_dialog_events(vec![key_named(NamedKey::Escape)]);
        let opts = FileDialogOptions {
            initial_dir: Some(tmp.path().to_path_buf()),
            ..Default::default()
        };
        assert!(!services.take_pending_full_repaint());
        assert_eq!(services.show_file_open_dialog(opts), None);
        assert!(services.take_pending_full_repaint());
        // Consumed, not just read.
        assert!(!services.take_pending_full_repaint());
    }

    /// `Tab` marks two rows without closing the picker; `Enter` then
    /// resolves every marked row, not just the one Enter lands on.
    #[test]
    fn show_file_open_dialog_multi_confirms_every_marked_path() {
        let tmp = tempfile::tempdir().expect("tempdir");
        std::fs::write(tmp.path().join("alpha.rs"), b"").expect("write alpha");
        std::fs::write(tmp.path().join("beta.rs"), b"").expect("write beta");
        let services = wired_services(60, 20);
        services.queue_dialog_events(vec![
            // Mark "alpha.rs" (filtered rows: "..", "alpha.rs", "beta.rs").
            key_named(NamedKey::Down),
            key_named(NamedKey::Tab),
            // Mark "beta.rs" too, then confirm.
            key_named(NamedKey::Down),
            key_named(NamedKey::Tab),
            key_named(NamedKey::Enter),
        ]);
        let opts = FileDialogOptions {
            initial_dir: Some(tmp.path().to_path_buf()),
            ..Default::default()
        };
        let mut result = services
            .show_file_open_dialog_multi(opts)
            .expect("confirmed");
        result.sort();
        assert_eq!(
            result,
            vec![tmp.path().join("alpha.rs"), tmp.path().join("beta.rs")]
        );
    }

    /// With nothing marked, `show_file_open_dialog_multi` resolves to the
    /// single highlighted row, wrapped in a one-element `Vec` — the same
    /// fallback [`PlatformServices::show_file_open_dialog_multi`]'s
    /// default documents for a backend that never overrides it.
    #[test]
    fn show_file_open_dialog_multi_falls_back_to_the_single_highlighted_row() {
        let tmp = tempfile::tempdir().expect("tempdir");
        std::fs::write(tmp.path().join("target.txt"), b"").expect("write file");
        let services = wired_services(60, 20);
        services.queue_dialog_events(vec![
            key_char('t'),
            key_char('a'),
            key_char('r'),
            key_char('g'),
            key_named(NamedKey::Enter),
        ]);
        let opts = FileDialogOptions {
            initial_dir: Some(tmp.path().to_path_buf()),
            ..Default::default()
        };
        let result = services.show_file_open_dialog_multi(opts);
        assert_eq!(result, Some(vec![tmp.path().join("target.txt")]));
    }

    #[test]
    fn show_file_open_dialog_multi_cancelled_returns_none() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let services = wired_services(60, 20);
        services.queue_dialog_events(vec![key_named(NamedKey::Escape)]);
        let opts = FileDialogOptions {
            initial_dir: Some(tmp.path().to_path_buf()),
            ..Default::default()
        };
        assert_eq!(services.show_file_open_dialog_multi(opts), None);
    }

    #[test]
    fn show_file_save_dialog_confirms_a_typed_name() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let services = wired_services(60, 20);
        services.queue_dialog_events(vec![
            key_char('n'),
            key_char('e'),
            key_char('w'),
            key_char('.'),
            key_char('t'),
            key_char('x'),
            key_char('t'),
            key_named(NamedKey::Enter),
        ]);
        let opts = FileDialogOptions {
            initial_dir: Some(tmp.path().to_path_buf()),
            ..Default::default()
        };
        let result = services.show_file_save_dialog(opts);
        assert_eq!(result, Some(tmp.path().join("new.txt")));
    }

    #[test]
    fn show_file_save_dialog_seeds_initial_filename() {
        // Confirming immediately (no typing) should save under
        // `initial_filename` verbatim — proves `opts.initial_filename`
        // actually reaches the picker's query field.
        let tmp = tempfile::tempdir().expect("tempdir");
        let services = wired_services(60, 20);
        services.queue_dialog_events(vec![key_named(NamedKey::Enter)]);
        let opts = FileDialogOptions {
            initial_dir: Some(tmp.path().to_path_buf()),
            initial_filename: Some("untitled.txt".to_string()),
            ..Default::default()
        };
        let result = services.show_file_save_dialog(opts);
        assert_eq!(result, Some(tmp.path().join("untitled.txt")));
    }

    #[test]
    fn show_folder_open_dialog_confirms_a_selected_path() {
        let tmp = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(tmp.path().join("targetdir")).expect("create dir");
        let services = wired_services(60, 20);
        // Filter down to the one subdirectory whose name contains "targ",
        // then confirm it.
        services.queue_dialog_events(vec![
            key_char('t'),
            key_char('a'),
            key_char('r'),
            key_char('g'),
            key_named(NamedKey::Enter),
        ]);
        let opts = FileDialogOptions {
            initial_dir: Some(tmp.path().to_path_buf()),
            ..Default::default()
        };
        let result = services.show_folder_open_dialog(opts);
        assert_eq!(result, Some(tmp.path().join("targetdir")));
    }

    #[test]
    fn show_folder_open_dialog_cancelled_returns_none() {
        let tmp = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(tmp.path().join("targetdir")).expect("create dir");
        let services = wired_services(60, 20);
        services.queue_dialog_events(vec![key_named(NamedKey::Escape)]);
        let opts = FileDialogOptions {
            initial_dir: Some(tmp.path().to_path_buf()),
            ..Default::default()
        };
        assert_eq!(services.show_folder_open_dialog(opts), None);
    }

    #[test]
    fn show_message_dialog_resolves_a_pressed_button() {
        let services = wired_services(60, 20);
        // Move focus to the second button, then activate it.
        services.queue_dialog_events(vec![key_named(NamedKey::Right), key_named(NamedKey::Enter)]);
        let opts = MessageDialogOptions {
            title: "Unsaved Changes".to_string(),
            body: "Do you want to save?".to_string(),
            buttons: vec![
                MessageDialogButton {
                    id: WidgetId::new("save"),
                    label: "Save".into(),
                    is_default: true,
                    is_cancel: false,
                    spec: None,
                },
                MessageDialogButton {
                    id: WidgetId::new("cancel"),
                    label: "Cancel".into(),
                    is_default: false,
                    is_cancel: true,
                    spec: None,
                },
            ],
            severity: None,
        };
        let result = services.show_message_dialog(opts);
        assert_eq!(result, Some(WidgetId::new("cancel")));
    }

    #[test]
    fn show_message_dialog_escape_resolves_cancel_button() {
        let services = wired_services(60, 20);
        services.queue_dialog_events(vec![key_named(NamedKey::Escape)]);
        let opts = MessageDialogOptions {
            title: "Heads up".to_string(),
            body: "Something happened.".to_string(),
            buttons: vec![
                MessageDialogButton {
                    id: WidgetId::new("ok"),
                    label: "OK".into(),
                    is_default: true,
                    is_cancel: false,
                    spec: None,
                },
                MessageDialogButton {
                    id: WidgetId::new("cancel"),
                    label: "Cancel".into(),
                    is_default: false,
                    is_cancel: true,
                    spec: None,
                },
            ],
            severity: None,
        };
        assert_eq!(
            services.show_message_dialog(opts),
            Some(WidgetId::new("cancel"))
        );
    }

    /// RAII guard restoring one process-wide environment variable this
    /// test module's `$PATH`/`XDG_DATA_DIRS` stubbing overrides, even on
    /// panic-unwind — same always-restore, drop-guard posture
    /// `crate::platform::open_with`'s own `RestorePath` uses.
    #[cfg(all(unix, not(target_os = "macos")))]
    struct RestoreEnv {
        name: &'static str,
        previous: Option<std::ffi::OsString>,
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    impl RestoreEnv {
        fn capture(name: &'static str) -> Self {
            Self {
                name,
                previous: std::env::var_os(name),
            }
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    impl Drop for RestoreEnv {
        fn drop(&mut self) {
            match self.previous.take() {
                Some(value) => std::env::set_var(self.name, value),
                None => std::env::remove_var(self.name),
            }
        }
    }

    /// Stubs `xdg-mime`/`gio` (the same `$PATH`-override technique
    /// [`crate::platform::handlers`]'s own tests use) to answer a single
    /// deterministic handler app ("Stub Editor"), regardless of what
    /// desktop tooling the host running this test actually has, and
    /// writes the backing `.desktop` file [`crate::platform::handlers::list_handlers`]
    /// resolves its display name from under `XDG_DATA_DIRS`. Returns the
    /// temp dir and the two restore guards (keep all three alive — the
    /// temp dir owns the stub scripts and the `.desktop` file, and
    /// dropping either guard early restores the override while the test
    /// still needs it) and a scratch path to pass to `choose_handler`.
    /// Caller must hold [`crate::platform::open_with::PATH_OVERRIDE_TEST_LOCK`]
    /// for the duration, same as every other `$PATH`-stubbing test in this
    /// crate.
    #[cfg(all(unix, not(target_os = "macos")))]
    fn stub_handler_tools() -> (
        tempfile::TempDir,
        RestoreEnv,
        RestoreEnv,
        std::path::PathBuf,
    ) {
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
exit 0\n",
        )
        .expect("write gio stub");
        for name in ["xdg-mime", "gio"] {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(bin_dir.join(name), std::fs::Permissions::from_mode(0o755))
                .expect("chmod +x stub");
        }
        let restore_path = RestoreEnv::capture("PATH");
        std::env::set_var("PATH", &bin_dir);
        let restore_data_dirs = RestoreEnv::capture("XDG_DATA_DIRS");
        std::env::set_var("XDG_DATA_DIRS", tmp.path());

        let scratch = tmp.path().join("scratch.txt");
        std::fs::write(&scratch, b"hi").expect("write scratch file");
        (tmp, restore_path, restore_data_dirs, scratch)
    }

    /// Acceptance bar: `choose_handler`'s nested `MessageDialog` loop
    /// genuinely resolves to the handler [`stub_handler_tools`] stubbed,
    /// not merely to *some* `Ok` — Enter activates the default button,
    /// which `choose_handler` builds with `is_default` set from
    /// [`crate::backend::HandlerApp::is_default`].
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn choose_handler_resolves_the_chosen_app() {
        let _guard = crate::platform::open_with::PATH_OVERRIDE_TEST_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let (_tmp, _restore_path, _restore_data_dirs, scratch) = stub_handler_tools();

        let services = wired_services(60, 20);
        services.queue_dialog_events(vec![key_named(NamedKey::Enter)]);
        let chosen = services
            .choose_handler(&scratch)
            .expect("the stubbed tools must answer")
            .expect("Enter must confirm the default button, not cancel");
        assert_eq!(chosen.id, "stub-editor.desktop");
        assert_eq!(chosen.name, "Stub Editor");
        assert!(chosen.is_default);
    }

    /// Escape resolves `choose_handler` to `None`, the same cancel shape
    /// [`show_message_dialog_escape_resolves_cancel_button`] already pins
    /// for the plain `MessageDialog` case — `choose_handler`'s trailing
    /// Cancel button is `is_cancel: true`, so this never confuses "the
    /// user cancelled" with "there was nothing to choose among".
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn choose_handler_escape_resolves_to_none() {
        let _guard = crate::platform::open_with::PATH_OVERRIDE_TEST_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let (_tmp, _restore_path, _restore_data_dirs, scratch) = stub_handler_tools();

        let services = wired_services(60, 20);
        services.queue_dialog_events(vec![key_named(NamedKey::Escape)]);
        assert_eq!(
            services
                .choose_handler(&scratch)
                .expect("stubbed tools must answer"),
            None
        );
    }

    #[test]
    fn scripted_queue_exhaustion_synthesizes_escape_instead_of_hanging() {
        // A malformed script that never resolves the dialog must not spin
        // forever — `next_dialog_events` synthesizes Escape once the
        // queue drains, which resolves to the cancel button here.
        let services = wired_services(60, 20);
        services.queue_dialog_events(Vec::<UiEvent>::new());
        let opts = MessageDialogOptions {
            title: "T".to_string(),
            body: "B".to_string(),
            buttons: vec![MessageDialogButton {
                id: WidgetId::new("cancel"),
                label: "Cancel".into(),
                is_default: false,
                is_cancel: true,
                spec: None,
            }],
            severity: None,
        };
        assert_eq!(
            services.show_message_dialog(opts),
            Some(WidgetId::new("cancel"))
        );
    }
}
