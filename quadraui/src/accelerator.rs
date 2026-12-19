//! Declarative cross-platform keybindings.
//!
//! Apps declare `Accelerator`s and register them with the active
//! [`Backend`][crate::Backend]. The backend watches native key events, matches
//! them to the registered accelerators, and emits
//! [`UiEvent::Accelerator`][crate::UiEvent::Accelerator] when one fires.
//! Apps dispatch on [`AcceleratorId`] without parsing key strings themselves.
//!
//! ## Platform idiom parity
//!
//! Universal bindings ([`KeyBinding::Save`], [`KeyBinding::Copy`], etc.)
//! render as `⌘S` on macOS and `Ctrl+S` elsewhere — the app doesn't care.
//! App-specific bindings use [`KeyBinding::Literal`], which accepts both
//! vim-style (`<C-S-t>`) and plus-style (`Ctrl+Shift+T`) input.
//!
//! See `quadraui/docs/decisions/BACKEND_TRAIT_PROPOSAL.md` §3 for the full rationale.
//!
//! ## Global (OS-wide) shortcuts
//!
//! Everything above fires only while the app is focused — a native key
//! event has to reach the backend's event loop first. [`GlobalShortcutId`]
//! and [`GlobalShortcutRegistry`] are the seam for the opposite case: a
//! shortcut the OS delivers even when the app isn't focused, registered
//! through [`crate::PlatformServices::register_global_shortcut`] and
//! reported back as [`crate::UiEvent::GlobalShortcut`]. This module ships
//! the backend-neutral bookkeeping only — minting ids and rejecting a
//! binding already claimed — never a real OS hotkey call; see
//! [`GlobalShortcutRegistry`]'s own doc for what wraps it and what doesn't
//! yet.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::backend::{BackendError, ServiceResult};
use crate::event::Key;
use crate::types::{Modifiers, WidgetId};

/// Stable identifier for a registered accelerator. Apps match on this in the
/// [`UiEvent::Accelerator`][crate::UiEvent::Accelerator] arm of their
/// dispatcher.
///
/// Conventionally namespaced (`"editor.save"`, `"plugin:my-ext:send"`) so
/// plugin accelerators don't collide with app accelerators.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AcceleratorId(pub String);

impl AcceleratorId {
    pub fn new(s: impl Into<String>) -> Self {
        Self(s.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for AcceleratorId {
    fn from(s: &str) -> Self {
        Self(s.to_string())
    }
}

impl From<String> for AcceleratorId {
    fn from(s: String) -> Self {
        Self(s)
    }
}

/// When an [`Accelerator`] should fire relative to app state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum AcceleratorScope {
    /// Fires regardless of what's focused. E.g. "Ctrl+P" for the palette.
    Global,
    /// Fires only when the given widget (or its descendants) have focus.
    /// Used for widget-local shortcuts like Esc inside a picker.
    Widget(WidgetId),
    /// Fires only when the given mode is active. For vim-like apps: `"n"`
    /// = Normal mode, `"i"` = Insert, `"v"` = Visual. Apps define the
    /// mode strings.
    Mode(String),
}

/// The key combination to bind.
///
/// Universal variants render platform-appropriately (e.g. `⌘S` on macOS);
/// [`KeyBinding::Literal`] is for app-specific bindings that don't have a
/// universal name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum KeyBinding {
    // ── Universal accelerators (render platform-appropriately) ─────────
    Save,
    Open,
    New,
    Close,
    Copy,
    Cut,
    Paste,
    /// Consumed by [`crate::primitives::text_input::EditOp::from_key_binding`]
    Undo,
    /// See [`Self::Undo`].
    Redo,
    /// Also consumed by
    /// [`crate::primitives::text_input::EditOp::from_key_binding`] — see
    /// [`Self::Undo`].
    SelectAll,
    Find,
    Replace,
    Quit,

    // ── File-manager verbs (render platform-appropriately) ─────────────
    /// Rename the selected item.
    Rename,
    /// Move the selected item to the trash/recycle bin (soft delete, not
    /// permanent).
    MoveToTrash,
    /// Show the selected item's properties/info panel.
    Properties,
    /// Navigate to the previous location in history.
    NavigateBack,
    /// Navigate to the parent folder.
    NavigateUp,
    /// Open the selected item (enter a folder, launch a file).
    OpenItem,
    /// Reload the current view from disk.
    Refresh,
    /// Open a new tab.
    NewTab,
    /// Close the current tab.
    CloseTab,
    /// Switch to the next tab.
    NextTab,
    /// Switch to the previous tab.
    PrevTab,
    /// Create a new folder in the current location.
    NewFolder,
    /// Focus the address/location bar for direct path entry.
    GoToLocation,
    /// Show or hide hidden (dotfile) items.
    ToggleHidden,

    /// App-specific binding. Parser accepts **both** vim-style
    /// (`<C-S-t>`) and plus-style (`Ctrl+Shift+T`) input; first character
    /// determines which parser runs. See
    /// [`parse_key_binding`] for the grammar.
    Literal(String),
}

impl KeyBinding {
    /// Short, platform-neutral English name for the action a universal
    /// binding represents — for a command palette, verb list, or
    /// status-bar hint, never a key combo (use [`render_binding`] for
    /// that). `None` for [`KeyBinding::Literal`], which has no universal
    /// verb name: the app that chose the binding owns its own label (see
    /// [`Accelerator::label`]).
    pub fn describe(&self) -> Option<&'static str> {
        match self {
            KeyBinding::Save => Some("Save"),
            KeyBinding::Open => Some("Open"),
            KeyBinding::New => Some("New"),
            KeyBinding::Close => Some("Close"),
            KeyBinding::Copy => Some("Copy"),
            KeyBinding::Cut => Some("Cut"),
            KeyBinding::Paste => Some("Paste"),
            KeyBinding::Undo => Some("Undo"),
            KeyBinding::Redo => Some("Redo"),
            KeyBinding::SelectAll => Some("Select All"),
            KeyBinding::Find => Some("Find"),
            KeyBinding::Replace => Some("Replace"),
            KeyBinding::Quit => Some("Quit"),
            KeyBinding::Rename => Some("Rename"),
            KeyBinding::MoveToTrash => Some("Move to Trash"),
            KeyBinding::Properties => Some("Properties"),
            KeyBinding::NavigateBack => Some("Back"),
            KeyBinding::NavigateUp => Some("Up a Folder"),
            KeyBinding::OpenItem => Some("Open"),
            KeyBinding::Refresh => Some("Refresh"),
            KeyBinding::NewTab => Some("New Tab"),
            KeyBinding::CloseTab => Some("Close Tab"),
            KeyBinding::NextTab => Some("Next Tab"),
            KeyBinding::PrevTab => Some("Previous Tab"),
            KeyBinding::NewFolder => Some("New Folder"),
            KeyBinding::GoToLocation => Some("Go to Location"),
            KeyBinding::ToggleHidden => Some("Show Hidden Items"),
            KeyBinding::Literal(_) => None,
        }
    }
}

/// A declared accelerator: its stable ID, the keys that trigger it, the
/// scope in which it's active, and an optional display label for menus.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Accelerator {
    pub id: AcceleratorId,
    pub binding: KeyBinding,
    pub scope: AcceleratorScope,
    /// Human-readable label for menus, tooltips, help. `None` means the
    /// backend derives one from the binding (e.g. "Ctrl+Shift+T").
    pub label: Option<String>,
}

// ─── Parsing ────────────────────────────────────────────────────────────────

/// Parsed form of a [`KeyBinding::Literal`] string. Backends match native
/// key events against this struct.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ParsedBinding {
    pub modifiers: Modifiers,
    /// Lowercased character for letters; uppercase named key (`Enter`,
    /// `F1`, `Escape`) for non-printables.
    pub key: String,
}

/// Parse a `KeyBinding::Literal` string. Accepts two formats:
///
/// - **Vim-style**: `<C-S-t>`, `<C-A-Left>`, `<F5>`. Starts with `<`.
///   Modifier letters: `C` = Ctrl, `S` = Shift, `A` = Alt, `D`/`M` =
///   Cmd/Super.
/// - **Plus-style**: `Ctrl+Shift+T`, `Cmd+S`, `Alt+F4`. Case-insensitive
///   modifiers.
///
/// Format is detected from the first character — `<` means vim-style,
/// anything else means plus-style. Single-character bindings without
/// separators (e.g. `"a"`, `"Escape"`) parse as plus-style with no
/// modifiers.
///
/// Returns `None` on unparseable input.
pub fn parse_key_binding(s: &str) -> Option<ParsedBinding> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if s.starts_with('<') {
        parse_vim_style(s)
    } else {
        parse_plus_style(s)
    }
}

/// Vim-style: `<C-S-t>`, `<C-A-Left>`, `<F5>`, `<Escape>`.
fn parse_vim_style(s: &str) -> Option<ParsedBinding> {
    let inner = s.strip_prefix('<')?.strip_suffix('>')?;
    if inner.is_empty() {
        return None;
    }
    let parts: Vec<&str> = inner.split('-').collect();
    // Last part is the key; earlier parts are modifier letters.
    let (key_part, mod_parts) = parts.split_last()?;
    let mut modifiers = Modifiers::default();
    for m in mod_parts {
        match *m {
            "C" => modifiers.ctrl = true,
            "S" => modifiers.shift = true,
            "A" => modifiers.alt = true,
            "D" | "M" => modifiers.cmd = true,
            _ => return None,
        }
    }
    Some(ParsedBinding {
        modifiers,
        key: normalise_key_name(key_part),
    })
}

/// Plus-style: `Ctrl+Shift+T`, `Cmd+S`, `Alt+F4`, `Escape`.
fn parse_plus_style(s: &str) -> Option<ParsedBinding> {
    let parts: Vec<&str> = s.split('+').map(str::trim).collect();
    if parts.is_empty() || parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    let mut modifiers = Modifiers::default();
    let mut key: Option<String> = None;
    for p in &parts {
        let lower = p.to_ascii_lowercase();
        match lower.as_str() {
            "ctrl" | "control" => modifiers.ctrl = true,
            "shift" => modifiers.shift = true,
            "alt" | "option" | "opt" => modifiers.alt = true,
            "cmd" | "command" | "super" | "win" | "meta" => modifiers.cmd = true,
            _ => {
                if key.is_some() {
                    // More than one non-modifier token → malformed.
                    return None;
                }
                key = Some(normalise_key_name(p));
            }
        }
    }
    Some(ParsedBinding {
        modifiers,
        key: key?,
    })
}

/// Normalise a key name to the canonical form [`key_to_binding_name`]
/// produces, so a binding written with a common alias or in any case
/// still matches the key event a backend actually emits.
///
/// - Single letters → lowercase (`T` → `t`).
/// - Named keys → case-folded, then mapped through [`canonical_alias`] and
///   TitleCased (`esc` / `ctrl+ESCAPE` / `Esc` → `Escape`, `return` →
///   `Enter`, `arrowup` → `Up`, `f13` → `F13`).
fn normalise_key_name(s: &str) -> String {
    if s.chars().count() == 1 {
        return s.to_ascii_lowercase();
    }
    canonical_alias(s).unwrap_or_else(|| s.to_string())
}

/// Map a case-insensitive alias to the canonical [`NamedKey::name`]
/// spelling, or `None` for a name that's already canonical (or unknown —
/// unparseable literals are left as-is so `render_literal` can still show
/// the raw string the app wrote).
fn canonical_alias(s: &str) -> Option<String> {
    let lower = s.to_ascii_lowercase();
    let canonical = match lower.as_str() {
        "esc" | "escape" => "Escape",
        "return" | "cr" | "enter" => "Enter",
        "tab" => "Tab",
        "backtab" => "BackTab",
        "backspace" | "bs" => "Backspace",
        "delete" | "del" => "Delete",
        "insert" | "ins" => "Insert",
        "home" => "Home",
        "end" => "End",
        "pageup" | "pgup" => "PageUp",
        "pagedown" | "pgdn" | "pgdown" => "PageDown",
        "up" | "arrowup" => "Up",
        "down" | "arrowdown" => "Down",
        "left" | "arrowleft" => "Left",
        "right" | "arrowright" => "Right",
        "capslock" => "CapsLock",
        "numlock" => "NumLock",
        "scrolllock" => "ScrollLock",
        "menu" => "Menu",
        _ => {
            // `f1`..`f24` (any case) → `F1`..`F24`.
            if let Some(digits) = lower.strip_prefix('f') {
                if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
                    return Some(format!("F{digits}"));
                }
            }
            return None;
        }
    };
    Some(canonical.to_string())
}

// ─── Matching ───────────────────────────────────────────────────────────────

/// Parse a [`KeyBinding`] (any variant) into a [`ParsedBinding`]. Returns
/// `None` for unparseable literals — those silently miss matching, same
/// as [`parse_key_binding`]'s contract. The universal arms map to the
/// canonical vim-style strings [`parse_key_binding`] itself accepts, so a
/// `KeyBinding::Save` and a `KeyBinding::Literal("<C-s>".into())` resolve
/// identically.
pub fn parse_binding(b: &KeyBinding) -> Option<ParsedBinding> {
    match b {
        KeyBinding::Literal(s) if s.is_empty() => None,
        KeyBinding::Literal(s) => parse_key_binding(s),
        KeyBinding::Save => parse_key_binding("<C-s>"),
        KeyBinding::Open => parse_key_binding("<C-o>"),
        KeyBinding::New => parse_key_binding("<C-n>"),
        KeyBinding::Close => parse_key_binding("<C-w>"),
        KeyBinding::Copy => parse_key_binding("<C-c>"),
        KeyBinding::Cut => parse_key_binding("<C-x>"),
        KeyBinding::Paste => parse_key_binding("<C-v>"),
        KeyBinding::Undo => parse_key_binding("<C-z>"),
        KeyBinding::Redo => parse_key_binding("<C-S-z>"),
        KeyBinding::SelectAll => parse_key_binding("<C-a>"),
        KeyBinding::Find => parse_key_binding("<C-f>"),
        KeyBinding::Replace => parse_key_binding("<C-h>"),
        KeyBinding::Quit => parse_key_binding("<C-q>"),
        KeyBinding::Rename => parse_key_binding("<F2>"),
        KeyBinding::MoveToTrash => parse_key_binding("<Delete>"),
        KeyBinding::Properties => parse_key_binding("<A-Enter>"),
        KeyBinding::NavigateBack => parse_key_binding("<A-Left>"),
        KeyBinding::NavigateUp => parse_key_binding("<A-Up>"),
        KeyBinding::OpenItem => parse_key_binding("<Enter>"),
        KeyBinding::Refresh => parse_key_binding("<F5>"),
        KeyBinding::NewTab => parse_key_binding("<C-t>"),
        KeyBinding::CloseTab => parse_key_binding("<C-w>"),
        KeyBinding::NextTab => parse_key_binding("<C-Tab>"),
        KeyBinding::PrevTab => parse_key_binding("<C-S-Tab>"),
        KeyBinding::NewFolder => parse_key_binding("<C-S-n>"),
        KeyBinding::GoToLocation => parse_key_binding("<C-l>"),
        KeyBinding::ToggleHidden => parse_key_binding("<C-h>"),
    }
}

/// Canonical key name for a native [`Key`], in the same form
/// [`ParsedBinding`]'s `key` field uses — lowercased single ASCII
/// characters, named keys in their `normalise_key_name` TitleCase.
/// Backends and resolvers match a native key press against a registered
/// binding by comparing this name (plus modifiers) against
/// `ParsedBinding::key`.
pub fn key_to_binding_name(key: &Key) -> String {
    match key {
        Key::Char(c) => {
            // Single ASCII letters parse as lowercase in
            // `parse_key_binding`; mirror that so `<C-S-T>` and
            // `Ctrl+Shift+t` both match here.
            if c.is_ascii() {
                c.to_ascii_lowercase().to_string()
            } else {
                c.to_string()
            }
        }
        Key::Named(named) => named.name().into_owned(),
    }
}

// ─── Rendering ──────────────────────────────────────────────────────────────

/// Render an [`Accelerator`] for display in a menu, tooltip, or help overlay.
///
/// Always platform-appropriate: `⌘⇧T` on macOS, `Ctrl+Shift+T` on
/// Win/Linux/TUI — regardless of which input format the app used.
pub fn render_accelerator(acc: &Accelerator, platform: Platform) -> String {
    if let Some(ref label) = acc.label {
        return label.clone();
    }
    render_binding(&acc.binding, platform)
}

/// Render just the [`KeyBinding`] portion.
pub fn render_binding(b: &KeyBinding, platform: Platform) -> String {
    match b {
        KeyBinding::Save => platform.fmt_mod_letter("Ctrl", "S"),
        KeyBinding::Open => platform.fmt_mod_letter("Ctrl", "O"),
        KeyBinding::New => platform.fmt_mod_letter("Ctrl", "N"),
        KeyBinding::Close => platform.fmt_mod_letter("Ctrl", "W"),
        KeyBinding::Copy => platform.fmt_mod_letter("Ctrl", "C"),
        KeyBinding::Cut => platform.fmt_mod_letter("Ctrl", "X"),
        KeyBinding::Paste => platform.fmt_mod_letter("Ctrl", "V"),
        KeyBinding::Undo => platform.fmt_mod_letter("Ctrl", "Z"),
        KeyBinding::Redo => platform.fmt_mod_shift_letter("Ctrl", "Z"),
        KeyBinding::SelectAll => platform.fmt_mod_letter("Ctrl", "A"),
        KeyBinding::Find => platform.fmt_mod_letter("Ctrl", "F"),
        KeyBinding::Replace => platform.fmt_mod_letter("Ctrl", "H"),
        KeyBinding::Quit => platform.fmt_mod_letter("Ctrl", "Q"),
        KeyBinding::Rename => render_literal("<F2>", platform),
        KeyBinding::MoveToTrash => render_literal("<Delete>", platform),
        KeyBinding::Properties => render_literal("<A-Enter>", platform),
        KeyBinding::NavigateBack => render_literal("<A-Left>", platform),
        KeyBinding::NavigateUp => render_literal("<A-Up>", platform),
        KeyBinding::OpenItem => render_literal("<Enter>", platform),
        KeyBinding::Refresh => render_literal("<F5>", platform),
        KeyBinding::NewTab => platform.fmt_mod_letter("Ctrl", "T"),
        KeyBinding::CloseTab => platform.fmt_mod_letter("Ctrl", "W"),
        KeyBinding::NextTab => platform.fmt_mod_letter("Ctrl", "Tab"),
        KeyBinding::PrevTab => platform.fmt_mod_shift_letter("Ctrl", "Tab"),
        KeyBinding::NewFolder => platform.fmt_mod_shift_letter("Ctrl", "N"),
        KeyBinding::GoToLocation => platform.fmt_mod_letter("Ctrl", "L"),
        KeyBinding::ToggleHidden => platform.fmt_mod_letter("Ctrl", "H"),
        KeyBinding::Literal(s) => render_literal(s, platform),
    }
}

fn render_literal(s: &str, platform: Platform) -> String {
    match parse_key_binding(s) {
        Some(p) => platform.fmt_parsed(&p),
        // Unparseable literal — show the raw string rather than hide it.
        None => s.to_string(),
    }
}

/// Platform identity for rendering. Backends return their own variant from
/// [`PlatformServices::platform_name`][crate::PlatformServices::platform_name].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Platform {
    Macos,
    Windows,
    Linux,
    Tui,
}

impl Platform {
    fn fmt_mod_letter(self, modifier: &str, letter: &str) -> String {
        match self {
            Platform::Macos => format!("{}{}", self.cmd_glyph(), letter),
            _ => format!("{}+{}", modifier, letter),
        }
    }

    fn fmt_mod_shift_letter(self, modifier: &str, letter: &str) -> String {
        match self {
            Platform::Macos => format!("{}⇧{}", self.cmd_glyph(), letter),
            _ => format!("{}+Shift+{}", modifier, letter),
        }
    }

    fn fmt_parsed(self, p: &ParsedBinding) -> String {
        match self {
            Platform::Macos => {
                let mut s = String::new();
                if p.modifiers.ctrl {
                    s.push('⌃');
                }
                if p.modifiers.alt {
                    s.push('⌥');
                }
                if p.modifiers.shift {
                    s.push('⇧');
                }
                if p.modifiers.cmd {
                    s.push('⌘');
                }
                s.push_str(&display_key(&p.key));
                s
            }
            _ => {
                let mut parts: Vec<&str> = Vec::new();
                if p.modifiers.ctrl {
                    parts.push("Ctrl");
                }
                if p.modifiers.alt {
                    parts.push("Alt");
                }
                if p.modifiers.shift {
                    parts.push("Shift");
                }
                if p.modifiers.cmd {
                    parts.push("Super");
                }
                let key_disp = display_key(&p.key);
                parts.push(&key_disp);
                parts.join("+")
            }
        }
    }

    fn cmd_glyph(self) -> &'static str {
        match self {
            Platform::Macos => "⌘",
            _ => "",
        }
    }
}

fn display_key(k: &str) -> String {
    if k.chars().count() == 1 {
        k.to_ascii_uppercase()
    } else {
        k.to_string()
    }
}

// ─── Global shortcuts ───────────────────────────────────────────────────────

/// Opaque handle to a registered OS-wide global shortcut, returned by
/// [`crate::PlatformServices::register_global_shortcut`], consumed by
/// [`crate::PlatformServices::unregister_global_shortcut`], and carried by
/// [`crate::UiEvent::GlobalShortcut`] when the OS delivers the hotkey.
///
/// Allocator-issued, not caller-constructed — mirrors the monotonic-id
/// pattern [`crate::power::BlockerId`] uses: a global-shortcut id has no
/// meaningful string or numeric form a caller would ever want to pick
/// itself, only identity. `Serialize`/`Deserialize` (unlike `BlockerId`,
/// which never leaves a backend) because it travels inside a `UiEvent` —
/// every `UiEvent` payload satisfies that bound, see `event.rs`'s module
/// doc.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct GlobalShortcutId(u64);

impl GlobalShortcutId {
    /// Mint the next globally unique [`GlobalShortcutId`]. Backend-internal:
    /// an app never constructs one of these itself, only receives one back
    /// from [`crate::PlatformServices::register_global_shortcut`] (today via
    /// [`GlobalShortcutRegistry::register`], which every per-backend
    /// override is expected to wrap).
    pub(crate) fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// Backend-shared bookkeeping for OS-wide global shortcuts: mints
/// [`GlobalShortcutId`]s and rejects a key binding already claimed by
/// another registration.
///
/// This is bookkeeping only — it never calls an OS hotkey API itself and
/// no in-tree backend owns one yet. A per-backend
/// [`crate::PlatformServices::register_global_shortcut`] override (Win32
/// `RegisterHotKey`, Carbon/Cocoa `RegisterEventHotKey`, the
/// `org.freedesktop.portal.GlobalShortcuts` XDG portal on GTK/Linux) is
/// expected to wrap its native call around this registry, the same way a
/// [`crate::PlatformServices::begin_power_save_block`] override is
/// expected to wrap [`crate::power::BlockerId::next`] in `power.rs` —
/// those are the epic's
/// backend-specific follow-ons, out of scope here. TUI has no OS-wide
/// hotkey of its own to register, so it inherits
/// [`crate::PlatformServices::register_global_shortcut`]'s default
/// [`BackendError::Unsupported`] rather than holding a registry.
#[derive(Debug, Default)]
pub struct GlobalShortcutRegistry {
    /// The single source of truth: each claimed binding maps to the id
    /// that holds it. `unregister` does a linear scan to find `id`'s
    /// binding rather than keeping a second, id-keyed map in sync by
    /// hand — registries at this cardinality (a handful of app-wide
    /// hotkeys) don't need the O(1) reverse lookup.
    claimed: HashMap<ParsedBinding, GlobalShortcutId>,
}

impl GlobalShortcutRegistry {
    /// An empty registry — nothing registered, nothing claimed.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register `accel`'s key binding, minting a fresh [`GlobalShortcutId`]
    /// on success.
    ///
    /// Rejects with [`BackendError::PlatformFailure`] when the binding
    /// doesn't parse, or when it's already claimed by an earlier
    /// registration in this registry — the same shape a real OS hotkey API
    /// reports a taken combination as (e.g. Win32 `RegisterHotKey`'s
    /// `ERROR_HOTKEY_ALREADY_REGISTERED`), not a dedicated error variant,
    /// since [`BackendError`] isn't `#[non_exhaustive]` and a new variant
    /// would be a breaking change for an outcome a native call already
    /// shapes this way.
    ///
    /// `accel.scope` is ignored: a global shortcut is OS-wide by
    /// construction, so an [`AcceleratorScope::Widget`] or
    /// [`AcceleratorScope::Mode`] value carries no meaning here. Only
    /// `accel.binding` (parsed into the claimed key combination) and
    /// `accel.id` (used in error text) are read.
    pub fn register(&mut self, accel: &Accelerator) -> ServiceResult<GlobalShortcutId> {
        let parsed =
            parse_binding(&accel.binding).ok_or_else(|| BackendError::PlatformFailure {
                context: format!(
                    "global shortcut {:?}: unparseable key binding",
                    accel.id.as_str()
                ),
            })?;
        if self.claimed.contains_key(&parsed) {
            return Err(BackendError::PlatformFailure {
                context: format!(
                    "global shortcut {:?}: key combination already registered",
                    accel.id.as_str()
                ),
            });
        }
        let id = GlobalShortcutId::next();
        self.claimed.insert(parsed, id);
        Ok(id)
    }

    /// Release `id`'s claim on its key binding, freeing it for a future
    /// [`Self::register`] call. A no-op if `id` isn't currently registered
    /// (already unregistered, or never valid for this registry) — an app
    /// that unregisters a shortcut it already unregistered (or never
    /// registered) doesn't need to track the state itself to avoid an
    /// error.
    pub fn unregister(&mut self, id: GlobalShortcutId) {
        self.claimed.retain(|_, claimed_id| *claimed_id != id);
    }

    /// Release every currently registered shortcut.
    pub fn unregister_all(&mut self) {
        self.claimed.clear();
    }
}

// ─── Tests ──────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::NamedKey;

    fn mods(ctrl: bool, shift: bool, alt: bool, cmd: bool) -> Modifiers {
        Modifiers {
            ctrl,
            shift,
            alt,
            cmd,
        }
    }

    #[test]
    fn parse_vim_style_basic() {
        let p = parse_key_binding("<C-S-t>").unwrap();
        assert_eq!(p.modifiers, mods(true, true, false, false));
        assert_eq!(p.key, "t");
    }

    #[test]
    fn parse_vim_style_named_key() {
        let p = parse_key_binding("<C-A-Left>").unwrap();
        assert_eq!(p.modifiers, mods(true, false, true, false));
        assert_eq!(p.key, "Left");
    }

    #[test]
    fn parse_vim_style_no_modifiers() {
        let p = parse_key_binding("<F5>").unwrap();
        assert_eq!(p.modifiers, Modifiers::default());
        assert_eq!(p.key, "F5");
    }

    #[test]
    fn parse_vim_style_cmd_via_d_modifier() {
        let p = parse_key_binding("<D-s>").unwrap();
        assert_eq!(p.modifiers, mods(false, false, false, true));
    }

    #[test]
    fn parse_vim_style_rejects_unknown_modifier() {
        assert!(parse_key_binding("<X-t>").is_none());
    }

    #[test]
    fn parse_vim_style_rejects_unclosed() {
        assert!(parse_key_binding("<C-t").is_none());
    }

    #[test]
    fn parse_plus_style_basic() {
        let p = parse_key_binding("Ctrl+Shift+T").unwrap();
        assert_eq!(p.modifiers, mods(true, true, false, false));
        assert_eq!(p.key, "t");
    }

    #[test]
    fn parse_plus_style_case_insensitive_modifiers() {
        let p = parse_key_binding("ctrl+SHIFT+t").unwrap();
        assert_eq!(p.modifiers, mods(true, true, false, false));
        assert_eq!(p.key, "t");
    }

    #[test]
    fn parse_plus_style_cmd_aliases() {
        for input in ["Cmd+S", "Command+S", "Super+S", "Win+S", "Meta+S"] {
            let p = parse_key_binding(input).unwrap_or_else(|| panic!("failed to parse {input}"));
            assert_eq!(p.modifiers, mods(false, false, false, true));
            assert_eq!(p.key, "s", "input was {input}");
        }
    }

    #[test]
    fn parse_plus_style_alt_aliases() {
        for input in ["Alt+F4", "Option+F4", "Opt+F4"] {
            let p = parse_key_binding(input).unwrap();
            assert_eq!(p.modifiers, mods(false, false, true, false));
            assert_eq!(p.key, "F4");
        }
    }

    #[test]
    fn parse_plus_style_bare_key() {
        let p = parse_key_binding("Escape").unwrap();
        assert_eq!(p.modifiers, Modifiers::default());
        assert_eq!(p.key, "Escape");

        let p = parse_key_binding("a").unwrap();
        assert_eq!(p.key, "a");
    }

    #[test]
    fn parse_plus_style_rejects_multiple_keys() {
        assert!(parse_key_binding("Ctrl+A+B").is_none());
    }

    #[test]
    fn parse_plus_style_rejects_empty_parts() {
        assert!(parse_key_binding("Ctrl++T").is_none());
        assert!(parse_key_binding("+T").is_none());
    }

    #[test]
    fn parse_empty_or_whitespace() {
        assert!(parse_key_binding("").is_none());
        assert!(parse_key_binding("   ").is_none());
    }

    #[test]
    fn parse_round_trip_vim_and_plus_agree() {
        let vim = parse_key_binding("<C-S-t>").unwrap();
        let plus = parse_key_binding("Ctrl+Shift+T").unwrap();
        assert_eq!(vim, plus);
    }

    #[test]
    fn render_save_macos_vs_other() {
        let acc = Accelerator {
            id: AcceleratorId::new("app.save"),
            binding: KeyBinding::Save,
            scope: AcceleratorScope::Global,
            label: None,
        };
        assert_eq!(render_accelerator(&acc, Platform::Macos), "⌘S");
        assert_eq!(render_accelerator(&acc, Platform::Windows), "Ctrl+S");
        assert_eq!(render_accelerator(&acc, Platform::Linux), "Ctrl+S");
        assert_eq!(render_accelerator(&acc, Platform::Tui), "Ctrl+S");
    }

    #[test]
    fn render_redo_uses_shift_on_every_platform() {
        let b = KeyBinding::Redo;
        assert_eq!(render_binding(&b, Platform::Macos), "⌘⇧Z");
        assert_eq!(render_binding(&b, Platform::Linux), "Ctrl+Shift+Z");
    }

    #[test]
    fn render_literal_parses_and_formats() {
        let b = KeyBinding::Literal("<C-S-t>".into());
        assert_eq!(render_binding(&b, Platform::Linux), "Ctrl+Shift+T");
        assert_eq!(render_binding(&b, Platform::Macos), "⌃⇧T");
    }

    #[test]
    fn render_literal_plus_style_round_trips() {
        let b = KeyBinding::Literal("Ctrl+Shift+T".into());
        assert_eq!(render_binding(&b, Platform::Linux), "Ctrl+Shift+T");
    }

    #[test]
    fn render_literal_unparseable_falls_back_to_raw() {
        let b = KeyBinding::Literal("gibberish".into());
        assert_eq!(render_binding(&b, Platform::Linux), "gibberish");
    }

    #[test]
    fn render_uses_explicit_label_when_set() {
        let acc = Accelerator {
            id: AcceleratorId::new("custom"),
            binding: KeyBinding::Literal("<C-S-t>".into()),
            scope: AcceleratorScope::Global,
            label: Some("Secret handshake".into()),
        };
        assert_eq!(
            render_accelerator(&acc, Platform::Linux),
            "Secret handshake"
        );
    }

    #[test]
    fn accelerator_serde_round_trip() {
        let acc = Accelerator {
            id: AcceleratorId::new("editor.save"),
            binding: KeyBinding::Save,
            scope: AcceleratorScope::Global,
            label: None,
        };
        let json = serde_json::to_string(&acc).unwrap();
        let back: Accelerator = serde_json::from_str(&json).unwrap();
        assert_eq!(acc, back);

        let acc = Accelerator {
            id: AcceleratorId::new("terminal.maximize"),
            binding: KeyBinding::Literal("<C-S-t>".into()),
            scope: AcceleratorScope::Mode("normal".into()),
            label: Some("Maximize terminal".into()),
        };
        let json = serde_json::to_string(&acc).unwrap();
        let back: Accelerator = serde_json::from_str(&json).unwrap();
        assert_eq!(acc, back);
    }

    // ── parse_binding / key_to_binding_name ─────────────────────────────

    #[test]
    fn parse_binding_universal_matches_literal_equivalent() {
        assert_eq!(parse_binding(&KeyBinding::Save), parse_key_binding("<C-s>"));
        assert_eq!(
            parse_binding(&KeyBinding::Redo),
            parse_key_binding("<C-S-z>")
        );
    }

    #[test]
    fn parse_binding_literal_delegates_to_parse_key_binding() {
        assert_eq!(
            parse_binding(&KeyBinding::Literal("Ctrl+P".into())),
            parse_key_binding("Ctrl+P")
        );
    }

    #[test]
    fn parse_binding_empty_literal_is_none() {
        assert!(parse_binding(&KeyBinding::Literal(String::new())).is_none());
    }

    #[test]
    fn file_manager_verbs_all_parse_to_a_binding() {
        // Every new universal variant resolves to a real `ParsedBinding` —
        // none of them should silently fall through to `None`, the way an
        // unparseable `Literal` would.
        for b in [
            KeyBinding::Rename,
            KeyBinding::MoveToTrash,
            KeyBinding::Properties,
            KeyBinding::NavigateBack,
            KeyBinding::NavigateUp,
            KeyBinding::OpenItem,
            KeyBinding::Refresh,
            KeyBinding::NewTab,
            KeyBinding::CloseTab,
            KeyBinding::NextTab,
            KeyBinding::PrevTab,
            KeyBinding::NewFolder,
            KeyBinding::GoToLocation,
            KeyBinding::ToggleHidden,
        ] {
            assert!(
                parse_binding(&b).is_some(),
                "{b:?} should resolve to a ParsedBinding"
            );
        }
    }

    #[test]
    fn file_manager_verbs_resolve_to_their_documented_default() {
        assert_eq!(
            parse_binding(&KeyBinding::Rename),
            parse_key_binding("<F2>")
        );
        assert_eq!(
            parse_binding(&KeyBinding::MoveToTrash),
            parse_key_binding("<Delete>")
        );
        assert_eq!(
            parse_binding(&KeyBinding::NavigateUp),
            parse_key_binding("<A-Up>")
        );
        assert_eq!(
            parse_binding(&KeyBinding::NewFolder),
            parse_key_binding("<C-S-n>")
        );
        assert_eq!(
            parse_binding(&KeyBinding::ToggleHidden),
            parse_key_binding("<C-h>")
        );
    }

    #[test]
    fn render_binding_renders_every_file_manager_verb_on_every_platform() {
        // No variant should panic or fall through unrendered on any
        // platform, macOS included (where `fmt_mod_letter`/
        // `fmt_mod_shift_letter` swap in the Cmd glyph).
        for b in [
            KeyBinding::Rename,
            KeyBinding::MoveToTrash,
            KeyBinding::Properties,
            KeyBinding::NavigateBack,
            KeyBinding::NavigateUp,
            KeyBinding::OpenItem,
            KeyBinding::Refresh,
            KeyBinding::NewTab,
            KeyBinding::CloseTab,
            KeyBinding::NextTab,
            KeyBinding::PrevTab,
            KeyBinding::NewFolder,
            KeyBinding::GoToLocation,
            KeyBinding::ToggleHidden,
        ] {
            for platform in [
                Platform::Macos,
                Platform::Windows,
                Platform::Linux,
                Platform::Tui,
            ] {
                assert!(!render_binding(&b, platform).is_empty());
            }
        }
        assert_eq!(render_binding(&KeyBinding::Rename, Platform::Tui), "F2");
        assert_eq!(
            render_binding(&KeyBinding::NewFolder, Platform::Macos),
            "⌘⇧N"
        );
        assert_eq!(
            render_binding(&KeyBinding::NewFolder, Platform::Linux),
            "Ctrl+Shift+N"
        );
    }

    #[test]
    fn describe_names_every_universal_variant_and_nothing_for_literal() {
        assert_eq!(KeyBinding::Rename.describe(), Some("Rename"));
        assert_eq!(KeyBinding::MoveToTrash.describe(), Some("Move to Trash"));
        assert_eq!(KeyBinding::Save.describe(), Some("Save"));
        assert_eq!(KeyBinding::Literal("<C-p>".into()).describe(), None);
    }

    #[test]
    fn key_to_binding_name_lowercases_ascii_char() {
        assert_eq!(key_to_binding_name(&Key::Char('P')), "p");
        assert_eq!(key_to_binding_name(&Key::Char('p')), "p");
    }

    #[test]
    fn key_to_binding_name_named_key_matches_parsed_binding() {
        assert_eq!(key_to_binding_name(&Key::Named(NamedKey::F(5))), "F5");
        let parsed = parse_key_binding("<F5>").unwrap();
        assert_eq!(key_to_binding_name(&Key::Named(NamedKey::F(5))), parsed.key);
    }

    #[test]
    fn f13_and_above_round_trip_through_key_to_binding_name() {
        // `key_to_binding_name` defers to `NamedKey::name`, which has no
        // F-key upper bound, so a GTK/Win `Ctrl+F13` press matches an
        // accelerator registered as `F13`.
        for n in [13_u8, 24] {
            let name = key_to_binding_name(&Key::Named(NamedKey::F(n)));
            assert_eq!(name, format!("F{n}"));
            let parsed = parse_key_binding(&format!("Ctrl+F{n}")).unwrap();
            assert_eq!(parsed.key, name);
        }
    }

    #[test]
    fn common_aliases_normalise_to_the_canonical_spelling() {
        for (alias, canonical) in [
            ("Ctrl+Esc", "Escape"),
            ("ctrl+escape", "Escape"),
            ("Ctrl+Return", "Enter"),
            ("ctrl+return", "Enter"),
            ("Ctrl+ArrowUp", "Up"),
            ("Alt+f13", "F13"),
        ] {
            let parsed =
                parse_key_binding(alias).unwrap_or_else(|| panic!("failed to parse {alias}"));
            assert_eq!(parsed.key, canonical, "alias was {alias}");
        }
    }

    #[test]
    fn alias_binding_matches_the_canonical_key_event() {
        let parsed = parse_key_binding("Ctrl+Esc").unwrap();
        assert_eq!(
            parsed.key,
            key_to_binding_name(&Key::Named(NamedKey::Escape))
        );

        let parsed = parse_key_binding("ctrl+return").unwrap();
        assert_eq!(
            parsed.key,
            key_to_binding_name(&Key::Named(NamedKey::Enter))
        );

        let parsed = parse_key_binding("Ctrl+F13").unwrap();
        assert_eq!(
            parsed.key,
            key_to_binding_name(&Key::Named(NamedKey::F(13)))
        );
    }

    // ─── Global shortcuts ───────────────────────────────────────────────

    fn test_accel(id: &str, binding: &str) -> Accelerator {
        Accelerator {
            id: AcceleratorId::new(id),
            binding: KeyBinding::Literal(binding.to_string()),
            scope: AcceleratorScope::Global,
            label: None,
        }
    }

    #[test]
    fn global_shortcut_id_next_is_monotonically_unique() {
        let a = GlobalShortcutId::next();
        let b = GlobalShortcutId::next();
        let c = GlobalShortcutId::next();
        assert_ne!(a, b);
        assert_ne!(b, c);
        assert_ne!(a, c);
    }

    #[test]
    fn global_shortcut_id_round_trips_through_json() {
        let id = GlobalShortcutId::next();
        let json = serde_json::to_string(&id).unwrap();
        let back: GlobalShortcutId = serde_json::from_str(&json).unwrap();
        assert_eq!(id, back);
    }

    #[test]
    fn registry_register_mints_distinct_ids() {
        let mut registry = GlobalShortcutRegistry::new();
        let a = registry
            .register(&test_accel("app.summon", "<C-S-space>"))
            .unwrap();
        let b = registry
            .register(&test_accel("app.media.next", "<C-S-Right>"))
            .unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn registry_rejects_double_registration_of_same_binding() {
        let mut registry = GlobalShortcutRegistry::new();
        registry
            .register(&test_accel("app.summon", "<C-S-space>"))
            .unwrap();
        let err = registry
            .register(&test_accel("app.other", "<C-S-space>"))
            .unwrap_err();
        assert!(matches!(err, BackendError::PlatformFailure { .. }));
    }

    #[test]
    fn registry_rejects_unparseable_binding() {
        let mut registry = GlobalShortcutRegistry::new();
        let err = registry.register(&test_accel("app.bad", "")).unwrap_err();
        assert!(matches!(err, BackendError::PlatformFailure { .. }));
    }

    #[test]
    fn registry_unregister_frees_the_binding_for_reuse() {
        let mut registry = GlobalShortcutRegistry::new();
        let id = registry
            .register(&test_accel("app.summon", "<C-S-space>"))
            .unwrap();
        registry.unregister(id);
        // The same binding can now be claimed again — by any id, not
        // necessarily reusing the freed one.
        assert!(registry
            .register(&test_accel("app.summon.v2", "<C-S-space>"))
            .is_ok());
    }

    #[test]
    fn registry_unregister_is_idempotent_on_unknown_id() {
        let mut registry = GlobalShortcutRegistry::new();
        let id = registry
            .register(&test_accel("app.summon", "<C-S-space>"))
            .unwrap();
        registry.unregister(id);
        // Unregistering an already-freed (or never-valid) id is a no-op,
        // not a panic or error.
        registry.unregister(id);
    }

    #[test]
    fn registry_unregister_all_frees_every_binding() {
        let mut registry = GlobalShortcutRegistry::new();
        registry
            .register(&test_accel("app.summon", "<C-S-space>"))
            .unwrap();
        registry
            .register(&test_accel("app.media.next", "<C-S-Right>"))
            .unwrap();
        registry.unregister_all();
        assert!(registry
            .register(&test_accel("app.summon.v2", "<C-S-space>"))
            .is_ok());
        assert!(registry
            .register(&test_accel("app.media.next.v2", "<C-S-Right>"))
            .is_ok());
    }
}
