//! Backend-neutral event type.
//!
//! `UiEvent` is what flows up from the active [`Backend`][crate::Backend] to
//! the app each frame. Backends translate their native input events (crossterm
//! key events, GTK signals, Win32 messages, Cocoa responder methods) into
//! `UiEvent` variants; apps dispatch on the variant without caring which
//! backend produced it.
//!
//! ## Invariants
//!
//! Every `UiEvent` satisfies:
//! - `Debug + Clone + PartialEq + Serialize + Deserialize` — see
//!   `docs/decisions/BACKEND_TRAIT_PROPOSAL.md` §2 for rationale. One
//!   variant, [`Self::User`], satisfies the `Serialize`/`Deserialize`/
//!   `PartialEq` half only nominally — see [`UserPayload`]'s doc for why
//!   an opaque `Any` payload can't do better and what its impls actually
//!   do instead.
//! - Owned data only — no closures, no non-`'static` references. A `UiEvent`
//!   can be logged, replayed, serialised for a plugin boundary, or sent
//!   across threads with no ceremony. [`Self::User`] is the one exception
//!   to "serialised for a plugin boundary" — it's an in-process-only
//!   handoff by design.
//! - Mouse events carry `Option<WidgetId>` — the backend does hit-testing
//!   **before** emitting so apps dispatch on widget identity.
//!
//! ## Event routing — hit-test vs focus
//!
//! | Class | Routed by |
//! |---|---|
//! | Mouse (`MouseDown`, `MouseUp`, `MouseMoved`, `MouseEntered`, `MouseLeft`, `DoubleClick`, `Scroll`) | Hit-test at cursor position |
//! | Keyboard (`KeyPressed`, `CharTyped`, `Composition*`) | Focus |
//! | Accelerator | [`AcceleratorScope`][crate::AcceleratorScope] |
//! | `GlobalShortcut` | Broadcast (no target) — the OS delivered it outside focus entirely |
//! | Window (`WindowResized`, `WindowClose`, `WindowFocused`, `DpiChanged`) | Application-global |
//! | `FilesDropped` | Hit-test at drop position |
//! | `ClipboardPaste` | Focus |
//! | `TextCopied` | Broadcast (no target) |
//! | `FocusChanged` | Broadcast — names the new focus, if any |
//! | `OpenRequested` | Broadcast (no target) |
//! | `SystemThemeChanged` | Broadcast (no target) |
//! | `DisplaysChanged` | Broadcast (no target) |
//! | `PowerStateChanged` | Broadcast (no target) |
//!
//! The consequence apps rely on: **scroll wheel events dispatch to the
//! widget under the cursor, regardless of which widget has keyboard focus.**
//! Native convention on Win32, Cocoa, and GTK.
//!
//! ## Emission conformance — required vs. optional
//!
//! Not every backend emits every variant, and not every variant needs
//! to be emitted by every backend to be conformant. `docs/BACKEND.md`'s
//! "UiEvent emission matrix" is the published required/optional table
//! per backend, kept in sync with `docs/TESTING.md`'s C2 conformance
//! tier; `docs/decisions/DECISIONS.md`'s D-010 records the per-variant disposition
//! (wire / optional-capability / keep-undocumented-no-longer) this doc
//! comment reflects. Two variants get their own doc-comment note below
//! because the matrix alone doesn't explain *why*: [`Self::CharTyped`]
//! (the IME-vs-raw-keystroke duality) and [`Self::WindowClose`] (wired
//! for GTK/Win/macOS — issue #951 closed the macOS gap — with TUI's
//! legitimate non-applicability tracked as a separate, non-gap
//! disposition).
//!
//! ## Unit contract — `Point`, `Rect`, `Viewport`
//!
//! `Point`/`Rect`'s fields are bare `f32` — no `Px`/`Cell` newtype, no
//! marker generic. That is a deliberate, audited choice, not an
//! oversight: see `docs/decisions/DECISIONS.md` D-016 for the full
//! blast-radius argument (2000+ call sites across every primitive and
//! both rasterisers) against introducing one now. What *is* new here is
//! making the contract a type-level statement instead of an implicit
//! convention every call site has to already know:
//!
//! 1. **A `Point`/`Rect` value's unit is whatever its *producing*
//!    backend's [`Viewport`] uses** — TUI: whole cells. GTK / Win-GUI:
//!    device-independent pixels. macOS: Core Graphics points.
//!    A value never carries its own unit tag; the *call site* (which
//!    `Backend` impl produced it) is the only thing that says which one
//!    it is. There is no silent conversion between a TUI `Rect` and a
//!    GTK `Rect` — they are not interchangeable even though the type is
//!    the same.
//! 2. **[`Viewport::scale`] is a DPI/backing-scale factor *within* one
//!    GUI backend** (physical pixels ÷ logical pixels — see
//!    `GtkBackend::dpi_scale`), nothing more. GTK, Win-GUI, and macOS
//!    each derive it live in their real run loops (GTK's
//!    `notify::scale-factor` handler, Win-GUI's `GetDpiForWindow` /
//!    `WM_DPICHANGED`, macOS's `backingScaleFactor()`), so it varies
//!    whenever one of those backends runs on a non-1x display. Only
//!    every backend's *test harness* pins it to `1.0` — a headless
//!    surface has no live display to read a ratio from — and TUI pins
//!    it to `1.0` unconditionally, since a terminal cell has no DPI
//!    concept at all. **It is not a cross-backend conversion factor** —
//!    there is no `scale` value that turns a TUI cell count into a GTK
//!    pixel count, because a terminal cell's pixel size is a font
//!    metric (`line_height`/`char_width`), not a DPI ratio. A prior
//!    revision of this doc comment on [`Point`] read "apps that need to
//!    convert should use `Viewport::scale`" — that line was the bug: it
//!    told a reader `scale` solves a problem it cannot solve. Removed;
//!    see point 3.
//! 3. **Cross-backend-portable code derives sizes, it never hardcodes
//!    them.** Any shared `AppLogic`/compose-helper code that needs a
//!    dimension — a status-bar height, a dropdown row pitch — must
//!    compute it from [`crate::Backend::line_height`],
//!    [`crate::Backend::char_width`], [`crate::Backend::viewport`], or
//!    a `*_layout()` result. A bare numeric literal (`24.0`, `lh +
//!    4.0`) smuggles in an implicit unit assumption that is wrong on at
//!    least one backend. This isn't new policy — `docs/LESSONS.md`'s
//!    "Shared AppLogic code must not hardcode backend-native units" and
//!    "Dropdown item sizing must use backend-native units" entries are
//!    the two real incidents this generalises from — but it previously
//!    lived only in LESSONS.md, discoverable after the fact. It is now
//!    also stated here, on the types themselves, where `rustdoc` surfaces
//!    it before a third incident.

use serde::{Deserialize, Serialize};
use std::any::Any;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use crate::backend::SystemTheme;
use crate::power::PowerEventKind;
use crate::types::{Modifiers, WidgetId};
use crate::{
    ActivityBarEvent, BreadcrumbsEvent, CellGridEvent, ChartEvent, DataTableEvent, FormEvent,
    IconGridEvent, ListViewEvent, PaletteEvent, StatusBarEvent, TabBarEvent, TerminalEvent,
    TextDisplayEvent, ToolbarEvent, TreeEvent, TreeTableEvent,
};

// ─── Supporting types ───────────────────────────────────────────────────────

/// Keyboard key identity — a printable character or a named non-printable.
///
/// Apps that want every keystroke (text inputs, terminal passthrough) match
/// on `Key`; apps that only want keybindings prefer [`UiEvent::Accelerator`]
/// which already resolves the key + modifiers to a declared
/// [`AcceleratorId`][crate::AcceleratorId].
///
/// `#[non_exhaustive]`: a downstream `match` on `Key` needs a wildcard arm.
/// Construction (`Key::Char('x')`, `Key::Named(NamedKey::Enter)`) and
/// single-variant destructuring (`if let Key::Char(c) = key`) are
/// unaffected — only an exhaustive match with no catch-all breaks.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub enum Key {
    /// Printable character (after keyboard layout resolution).
    Char(char),
    /// Named non-printable key.
    Named(NamedKey),
}

/// Non-printable keyboard keys that have a stable cross-platform name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum NamedKey {
    Escape,
    Tab,
    BackTab,
    Enter,
    Backspace,
    Delete,
    Insert,
    Home,
    End,
    PageUp,
    PageDown,
    Up,
    Down,
    Left,
    Right,
    /// Function key 1-24. Values outside that range are backend-specific
    /// (emitted via [`UiEvent::BackendNative`] instead).
    F(u8),
    /// Caps lock, num lock, scroll lock — typically consumed by the OS but
    /// emitted for completeness.
    CapsLock,
    NumLock,
    ScrollLock,
    /// Menu / application key (right-click keyboard equivalent).
    Menu,
}

impl NamedKey {
    /// Canonical cross-backend name for this key — TitleCase, `F(n)` →
    /// `"F{n}"` for every `n` (not just 1-12).
    ///
    /// This is the **single** source of truth for stringifying a
    /// `NamedKey`: [`crate::accelerator::key_to_binding_name`],
    /// `primitives::list::key_to_event_string` and the form's
    /// `date_picker_key_name` all defer to it so
    /// a `Ctrl+F13` accelerator and a `KeyPressed { key: "F13", .. }` event
    /// agree on the same spelling.
    pub fn name(&self) -> std::borrow::Cow<'static, str> {
        use std::borrow::Cow;
        use NamedKey::*;
        match self {
            Escape => Cow::Borrowed("Escape"),
            Tab => Cow::Borrowed("Tab"),
            BackTab => Cow::Borrowed("BackTab"),
            Enter => Cow::Borrowed("Enter"),
            Backspace => Cow::Borrowed("Backspace"),
            Delete => Cow::Borrowed("Delete"),
            Insert => Cow::Borrowed("Insert"),
            Home => Cow::Borrowed("Home"),
            End => Cow::Borrowed("End"),
            PageUp => Cow::Borrowed("PageUp"),
            PageDown => Cow::Borrowed("PageDown"),
            Up => Cow::Borrowed("Up"),
            Down => Cow::Borrowed("Down"),
            Left => Cow::Borrowed("Left"),
            Right => Cow::Borrowed("Right"),
            F(n) => Cow::Owned(format!("F{n}")),
            CapsLock => Cow::Borrowed("CapsLock"),
            NumLock => Cow::Borrowed("NumLock"),
            ScrollLock => Cow::Borrowed("ScrollLock"),
            Menu => Cow::Borrowed("Menu"),
        }
    }
}

/// Mouse button identity.
///
/// `#[non_exhaustive]`: a downstream `match` on `MouseButton` needs a
/// wildcard arm. Construction (`MouseButton::Left`, `MouseButton::Other(3)`)
/// and single-variant destructuring (`if let MouseButton::Left = button`)
/// are unaffected — only an exhaustive match with no catch-all breaks. This
/// closes off a future button identity (e.g. a sixth mouse button) from
/// being a breaking change on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub enum MouseButton {
    #[default]
    Left,
    Right,
    Middle,
    /// Back / forward navigation buttons on 5-button mice.
    X1,
    X2,
    /// Backend-specific button index.
    Other(u8),
}

/// Bitmask of mouse buttons currently held down during a `MouseMoved` event.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ButtonMask {
    #[serde(default)]
    pub left: bool,
    #[serde(default)]
    pub right: bool,
    #[serde(default)]
    pub middle: bool,
}

/// Cursor position in the backend's native units.
///
/// - **TUI**: whole cells (typically integral values stored as `f32`).
/// - **GTK**: device-independent pixels (Cairo / Pango coordinates).
/// - **Win-GUI**: Direct2D DIPs.
/// - **macOS**: Core Graphics points.
///
/// See this module's "Unit contract" doc section for what "native
/// units" means precisely and why [`Viewport::scale`] does **not** help
/// convert a `Point` from one backend's unit to another's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// Scroll-wheel delta. Positive `y` = scroll up (toward the top of content).
/// Backends that report scroll in lines/cells/pixels normalise to their
/// native unit before emitting.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ScrollDelta {
    pub x: f32,
    pub y: f32,
}

impl ScrollDelta {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// Rectangular region in the backend's native units.
///
/// Same unit contract as [`Point`] — TUI cells, GTK/Win-GUI DIPs,
/// macOS points — see this module's "Unit contract" doc
/// section. A `Rect` produced by one backend is not meaningful passed
/// to another; there is no implicit conversion.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.x && p.x < self.x + self.width && p.y >= self.y && p.y < self.y + self.height
    }
}

/// Backend viewport dimensions in native units.
///
/// TUI: `width` and `height` are cell counts; `scale` is always `1.0`
/// (a terminal has no DPI concept). GTK / Win-GUI / macOS: pixel-ish
/// units with `scale` = backing/DPI ratio (physical px ÷ logical px).
///
/// `scale` answers "how many physical pixels per logical pixel on
/// *this* GUI backend's display", not "how do I convert this value
/// from one backend's unit into another's" — see this module's "Unit
/// contract" doc section.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Viewport {
    pub width: f32,
    pub height: f32,
    pub scale: f32,
}

impl Viewport {
    pub const fn new(width: f32, height: f32, scale: f32) -> Self {
        Self {
            width,
            height,
            scale,
        }
    }

    /// The viewport as a rect at the origin — what a modal that centres
    /// itself in the whole window (a [`crate::compose::MessageDialog`], a
    /// [`crate::compose::FormDialog`]) is painted and laid out in.
    pub fn rect(&self) -> Rect {
        Rect::new(0.0, 0.0, self.width, self.height)
    }
}

impl Default for Viewport {
    fn default() -> Self {
        Self::new(80.0, 24.0, 1.0)
    }
}

/// Backend-specific event the crate couldn't normalise.
///
/// The `payload` is an opaque backend-defined string (typically JSON). Apps
/// ignore this variant by default; only special-case it when a specific
/// platform feature is required.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct BackendNativeEvent {
    /// Backend identifier — matches [`Backend::platform_name`][crate::PlatformServices::platform_name].
    pub backend: String,
    /// Short name for the native event, e.g. `"win32.wm_sizing"`.
    pub kind: String,
    /// Opaque payload. Apps choosing to handle this variant parse it
    /// per-backend.
    pub payload: String,
}

// ─── Background-thread wake payload ────────────────────────────────────────

/// Opaque payload carried by [`UiEvent::User`].
///
/// Every other `UiEvent` variant satisfies this module's documented
/// invariant — `Debug + Clone + PartialEq + Serialize + Deserialize` — for
/// free, via the enum-level `#[derive(..)]`. An arbitrary app value can't:
/// a boxed trait object has no generic `Clone` (the vtable doesn't carry
/// one), no generic equality, and nothing to serialise into. `UserPayload`
/// is a hand-rolled wrapper that satisfies the same four traits by
/// necessity rather than by content:
///
/// - **`Clone`** — wraps `Arc<dyn Any + Send + Sync>` rather than
///   `Box<dyn Any + Send>`, so cloning bumps a refcount instead of
///   requiring the erased payload to know how to duplicate itself. This is
///   also what makes a `UiEvent::User` cross-thread-safe *after* delivery
///   (`Send + Sync`), on top of `Backend::waker`'s closure needing `Send`
///   to be called from a background thread in the first place.
/// - **`PartialEq`** — pointer identity ([`Arc::ptr_eq`]), the only
///   equality relation that makes sense for an erased type with no `Eq`
///   bound of its own.
/// - **`Debug`** — a fixed placeholder; the payload's real shape is opaque
///   by design.
/// - **`Serialize`/`Deserialize`** — both fail at the call site with a
///   descriptive error instead of failing to compile. `UiEvent::User` is
///   an in-process-only handoff (a background thread's result, delivered
///   through [`crate::Backend::waker`]) — it never legitimately crosses a
///   JSON boundary (a conformance scenario replay, a plugin wire format),
///   so there is no "right" wire representation to invent. A caller that
///   accidentally serialises a `Vec<UiEvent>` containing one gets a clear
///   error naming the cause instead of a silently-dropped field or a type
///   that doesn't compile for every other, genuinely serialisable variant.
pub struct UserPayload(Arc<dyn Any + Send + Sync>);

impl UserPayload {
    /// Wrap `value` for delivery as `UiEvent::User` — see
    /// [`crate::Backend::waker`] for the intended background-thread usage.
    pub fn new<T: Any + Send + Sync + 'static>(value: T) -> Self {
        Self(Arc::new(value))
    }

    /// Attempt to recover the original value. Returns `None` if `T` doesn't
    /// match the concrete type [`Self::new`] was called with.
    pub fn downcast_ref<T: Any + Send + Sync + 'static>(&self) -> Option<&T> {
        self.0.downcast_ref::<T>()
    }
}

// The raw-`Arc` seam between `UserPayload` and `crate::runtime::UserEventQueue`.
// Gated on exactly the same predicate as `mod runtime` in `lib.rs`, because
// those are its only callers: `from_arc` from `UserEventQueue::drain_into`,
// `into_arc` from each backend's `Backend::waker` closure (tui, gtk, macos,
// win). A default-features build (no backend feature at all) compiles
// `UserPayload` — `UiEvent::User` is unconditional — but not `runtime`, so
// without this gate both methods are dead code and `-D warnings` fails the
// `cargo package` verification build. Keep this cfg in lockstep with
// `lib.rs`'s `mod runtime` gate; a backend added to one must be added to the
// other.
#[cfg(any(
    feature = "tui",
    feature = "gtk",
    all(feature = "macos", target_os = "macos"),
    feature = "win"
))]
impl UserPayload {
    /// Crate-internal constructor for backends draining their own
    /// already-erased staging queue (`crate::runtime::UserEventQueue`)
    /// straight into a `UiEvent::User`.
    pub(crate) fn from_arc(payload: Arc<dyn Any + Send + Sync>) -> Self {
        Self(payload)
    }

    /// Crate-internal inverse of [`Self::from_arc`] — recovers the raw
    /// `Arc` so a `Backend::waker` closure can push it straight into
    /// [`crate::runtime::UserEventQueue`] without re-wrapping.
    pub(crate) fn into_arc(self) -> Arc<dyn Any + Send + Sync> {
        self.0
    }
}

impl fmt::Debug for UserPayload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("UserPayload").field(&"<opaque>").finish()
    }
}

impl Clone for UserPayload {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl PartialEq for UserPayload {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

// A binding delivers a `User` event's payload as whatever value its own
// waker posted, so the wire schema leaves it unconstrained.
#[cfg(feature = "schema")]
crate::schema_as!(UserPayload, "UserPayload", serde_json::Value);

impl Serialize for UserPayload {
    fn serialize<S>(&self, _serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        Err(serde::ser::Error::custom(
            "UiEvent::User carries an opaque Arc<dyn Any> payload and cannot be serialised",
        ))
    }
}

impl<'de> Deserialize<'de> for UserPayload {
    fn deserialize<D>(_deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        Err(serde::de::Error::custom(
            "UiEvent::User cannot be deserialised — it is an in-process-only \
             background-thread wake payload, never a wire value",
        ))
    }
}

/// Events a [`crate::Canvas`] with declared [`crate::CanvasRegion`]s emits,
/// carried by [`UiEvent::Canvas`]. A plain `Canvas` with an empty
/// [`crate::Canvas::regions`] list never produces one of these — a click or
/// hover against it resolves to a bare [`crate::CanvasHit::Inside`]/
/// [`Outside`][crate::CanvasHit::Outside], which a binding threads through
/// as the generic extra-body hit it already reports for any other additive
/// primitive with no typed click event of its own.
///
/// `region` on [`Self::RegionClicked`]/[`Self::RegionDoubleClicked`] is the
/// matched [`crate::CanvasRegion::id`] — resolved by
/// [`crate::CanvasLayout::region_hit_test`], never built directly against a
/// raw click. `x`/`y` are in the canvas's own LOCAL frame (same as every
/// [`crate::DrawOp`] coordinate — see [`crate::Canvas`]'s own module doc,
/// "Coordinate frame"), not the backend's absolute frame a `MouseDown`'s own
/// `position` carries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum CanvasEvent {
    /// A declared region was clicked (any mouse button — see `button`).
    RegionClicked {
        region: WidgetId,
        button: MouseButton,
        modifiers: Modifiers,
        x: f32,
        y: f32,
    },
    /// A declared region was double-clicked with `button` — the button
    /// [`UiEvent::DoubleClick`] carries. No `modifiers` field: a
    /// double-click carries none.
    RegionDoubleClicked {
        region: WidgetId,
        button: MouseButton,
        x: f32,
        y: f32,
    },
    /// The hovered region changed, including to/from no region at all.
    /// `None` means the pointer is over the canvas's own body but outside
    /// every declared region, or has left the canvas entirely — the same
    /// "stopped hovering" signal [`UiEvent::MouseLeft`] already carries at
    /// whole-widget granularity, one level finer here.
    RegionHovered { region: Option<String> },
}

// ─── The main event enum ────────────────────────────────────────────────────

/// Everything a user (or platform) can do that an app might care about.
///
/// Produced by [`Backend::poll_events`][crate::Backend::poll_events] every
/// frame; consumed by app dispatch code.
///
/// `#[non_exhaustive]`: a new variant (`Backend::poll_events` growing a new
/// event kind) is additive, not breaking — every exhaustive `match` outside
/// this crate must already carry a wildcard arm to compile at all. Variant
/// construction and per-variant destructuring (`if let UiEvent::MouseDown
/// { .. } = event`) are unaffected; only a `match` that tries to enumerate
/// every variant with no `_` arm is rejected:
///
/// ```compile_fail
/// // Rejected: `UiEvent` is `#[non_exhaustive]`, so a downstream `match`
/// // needs a wildcard arm even when every variant known today is listed.
/// fn handle(event: quadraui::UiEvent) {
///     match event {
///         quadraui::UiEvent::WindowClose => {}
///         quadraui::UiEvent::DisplaysChanged => {}
///         quadraui::UiEvent::ContextMenuDismissed => {}
///         // ... every other variant would still need its own arm, and
///         // the compiler would still reject this match without `_ => {}`.
///     }
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub enum UiEvent {
    // ── Input ───────────────────────────────────────────────────────────
    /// A declared accelerator fired. The backend matched a
    /// [`KeyBinding`][crate::KeyBinding] to one of the app's registered
    /// accelerators and is reporting the ID.
    Accelerator(crate::AcceleratorId, Modifiers),

    /// The OS delivered a global shortcut — a key combination registered
    /// through
    /// [`PlatformServices::register_global_shortcut`][crate::PlatformServices::register_global_shortcut]
    /// that fires regardless of whether this app's window has focus. The
    /// payload is the [`GlobalShortcutId`][crate::GlobalShortcutId]
    /// returned at registration time; unlike [`Self::Accelerator`] there is
    /// no [`Modifiers`] snapshot, since the OS-level hotkey APIs this wraps
    /// (Win32 `RegisterHotKey`, Carbon/Cocoa `RegisterEventHotKey`, the
    /// `org.freedesktop.portal.GlobalShortcuts` XDG portal) report only
    /// that the registered combination fired, not a live modifier state.
    ///
    /// **No backend emits this yet.** Same "declare the gap, don't fake
    /// it" posture as [`Self::PowerStateChanged`]: per-backend
    /// registration is a separate, backend-specific follow-on; see
    /// [`crate::accelerator`]'s module doc for what this seam does and
    /// doesn't cover. TUI has no OS-wide hotkey mechanism to register
    /// against — an OS global shortcut is physically absent on a
    /// terminal, the same way a tray icon or dock badge is — so it will
    /// never emit this variant.
    ///
    /// Routing: broadcast, like [`Self::PowerStateChanged`] — the OS
    /// delivered it outside the normal focus/hit-test path entirely.
    GlobalShortcut(crate::GlobalShortcutId),

    /// A raw key was pressed. Routes to the focused widget. Apps that only
    /// want keybindings should prefer `Accelerator` — the backend handles
    /// match-and-dispatch for them.
    KeyPressed {
        key: Key,
        modifiers: Modifiers,
        repeat: bool,
    },

    /// A key was pressed, identified by its **physical** hardware
    /// position (the key's US-ANSI label) rather than the character the
    /// active keyboard layout composed for it. A backend that detects
    /// this for a given keystroke dispatches it immediately before
    /// [`Self::KeyPressed`] for the same keystroke, so apps handling both
    /// see this one first. Routes to the focused widget, same as
    /// `KeyPressed`.
    ///
    /// This exists for a default binding that must survive every
    /// keyboard layout — e.g. an Option+letter chord on macOS, where
    /// Option composes a different (often non-ASCII) character per
    /// layout and `KeyPressed`'s `Key::Char` alone can't match it
    /// reliably. `modifiers` carries the full snapshot, so a caller
    /// wanting an exact combination (not just "Option held, anything
    /// else allowed") checks it directly, e.g. rejecting
    /// Cmd+Option+`letter`.
    ///
    /// **Optional capability**, like [`Self::MouseEntered`]: only the
    /// macOS backend emits this today, and only for a letter key
    /// (`letter` is lowercase ASCII `a`-`z`); a backend that never emits
    /// it is fully conformant.
    PhysicalKey {
        letter: char,
        modifiers: Modifiers,
        repeat: bool,
    },

    /// An IME **committed** the composed text for one character. Routes
    /// to the focused text-input widget, same as [`Self::KeyPressed`].
    ///
    /// This is reserved exclusively for the *output* of an IME
    /// composition sequence (dead-key accents, Japanese/Chinese/Korean
    /// input, emoji picker commit) — text a user produced through
    /// multiple keystrokes/UI interactions that resolve to one commit,
    /// which has no sensible `KeyPressed` translation of its own.
    ///
    /// A future IME backend must not emit both `CharTyped` and
    /// `KeyPressed{Key::Char}` for the same keystroke: real IME
    /// composition consumes the raw keydown while a composition is in
    /// progress (nothing reaches `KeyPressed` for it), and only the
    /// final commit produces `CharTyped`. Emitting both would double-
    /// insert on any consumer that (correctly, per its own doc) listens
    /// to both.
    CharTyped(char),

    /// A native input method (IME) began composing text. Fired once per
    /// composition sequence, before the first [`Self::CompositionUpdated`].
    /// Routes to the focused text-input widget, same as [`Self::CharTyped`]
    /// — no `widget` field; the app's own focus tracking decides the
    /// target.
    ///
    /// Not every composition is visible to the app as a distinct "start":
    /// some IMEs resolve a dead-key sequence with no preedit shown at all.
    /// A backend that cannot distinguish "instant, invisible composition"
    /// from "no composition" may skip this and [`Self::CompositionUpdated`]
    /// entirely and go straight to [`Self::CompositionCommitted`] — this is
    /// conformant, not a bug, the same "declare the gap, don't fake it"
    /// rule [`Self::MouseEntered`]/`FilesDropped` already use.
    ///
    /// **No backend emits this yet.** See `docs/IME_INPUT_PROPOSAL.md` for
    /// the per-backend wiring this variant is reserved for; TUI never
    /// emits it natively (a terminal delivers already-composed bytes, with
    /// no OS-level input-method framework underneath), though
    /// [`crate::tui::testing::TuiDriver::compose`] can script it headlessly
    /// to exercise a text-input widget's preedit handling without any
    /// backend wiring in place.
    CompositionStarted,

    /// The in-progress composition's preedit text changed. `preedit` is
    /// the current candidate text as the IME wants it displayed — already
    /// resolved to a single string; this does not carry per-segment
    /// underline/highlight attributes. `cursor` is a **byte offset into
    /// `preedit`**, matching [`crate::TextInput`]'s own cursor convention
    /// — not a char index, not a display-column index.
    ///
    /// Fired zero or more times between [`Self::CompositionStarted`] and
    /// the terminating [`Self::CompositionCommitted`]/
    /// [`Self::CompositionCancelled`]. Routes to the focused text-input
    /// widget, same as [`Self::CharTyped`].
    ///
    /// **No backend emits this yet** — see [`Self::CompositionStarted`]'s
    /// doc.
    CompositionUpdated {
        /// The candidate text the IME wants displayed.
        preedit: String,
        /// Byte offset into `preedit` the IME wants the secondary caret
        /// at.
        cursor: usize,
    },

    /// The composition finished and produced text. Routes to the focused
    /// text-input widget, same as [`Self::CharTyped`].
    ///
    /// Unlike `CharTyped(char)`, this carries the *whole* committed
    /// string, which a CJK IME routinely produces as a multi-character
    /// word in one shot — the shape an IME commit needs, alongside
    /// `CharTyped` rather than in place of it.
    ///
    /// A backend must not also emit [`Self::KeyPressed`]/
    /// [`Self::Accelerator`] for any keystroke consumed while composing —
    /// this is the terminating event for the suppressed window, not an
    /// addition on top of it.
    ///
    /// **No backend emits this yet** — see [`Self::CompositionStarted`]'s
    /// doc.
    CompositionCommitted(String),

    /// The composition was aborted with no text produced (Escape while
    /// composing, on platforms where that cancels rather than commits
    /// literally; focus loss mid-composition). No payload — there is
    /// nothing to insert. Routes to the focused text-input widget, same
    /// as [`Self::CharTyped`].
    ///
    /// **Best-effort, not a platform guarantee**: some IMEs never truly
    /// cancel — Escape just collapses the candidate list back to the raw
    /// keystrokes typed so far, which the platform then reports as an
    /// ordinary commit of that literal text, not a cancellation. A
    /// composition can also simply never produce either terminating event
    /// if focus is lost in a way the platform doesn't report cleanly; an
    /// app must not assume every [`Self::CompositionStarted`] is followed
    /// by exactly one of `CompositionCommitted`/`CompositionCancelled`.
    ///
    /// **No backend emits this yet** — see [`Self::CompositionStarted`]'s
    /// doc.
    CompositionCancelled,

    // ── Mouse ──────────────────────────────────────────────────────────
    /// `widget` is the painted leaf the press landed on (`None` over empty
    /// space), filled in by hit-testing before dispatch.
    ///
    /// **A press on a [`crate::primitive::DynWidget`] leaf that has its own
    /// semantic answer for it never reaches an app's event handler in this
    /// shape.** [`crate::primitive::DynWidget::handle`]/
    /// [`crate::interactive::Interactive::handle`] runs first; a
    /// [`crate::compose::Handled::Event`] outcome (e.g. `ListView` turning a
    /// row press into `ListViewEvent::SelectionChanged`, `IconGrid` into
    /// `IconGridEvent::SelectionChanged`, a `Button` into
    /// `ButtonEvent::Activated`) **replaces** this `MouseDown` outright — the
    /// app's handler sees only the semantic event, carrying the widget's id
    /// itself (via [`crate::interactive::WidgetAction::into_ui_event`]), not
    /// a `MouseDown` followed by it. A handler that needs "this press landed
    /// on widget X" reads `widget` off that semantic event (or off the
    /// [`Self::FocusChanged`]/[`Self::MouseUp`] the same press may also
    /// produce, neither of which this replacement touches), not off a raw
    /// `MouseDown` it assumes always arrives. A widget that answers
    /// [`crate::compose::Handled::Ignored`] (or isn't a `DynWidget` leaf at
    /// all, e.g. a plain `Text`) leaves this event to reach the handler
    /// unchanged, `widget` populated.
    MouseDown {
        widget: Option<WidgetId>,
        button: MouseButton,
        position: Point,
        modifiers: Modifiers,
    },
    MouseUp {
        widget: Option<WidgetId>,
        button: MouseButton,
        position: Point,
    },
    MouseMoved {
        position: Point,
        buttons: ButtonMask,
    },
    /// Optional capability — hover state is a real, likely-future
    /// desktop need (tooltip auto-show, hover highlighting) that has no
    /// substitute mechanism. A backend that never emits this is fully
    /// conformant.
    MouseEntered {
        widget: WidgetId,
    },
    /// See [`Self::MouseEntered`] — same optional-capability status,
    /// same rationale, always emitted/not-emitted as a pair.
    MouseLeft {
        widget: WidgetId,
    },
    /// The second press of a quick primary-button pair at one spot.
    /// [`crate::dispatch::DoubleClickDetector`] folds only
    /// [`MouseButton::Left`] presses, so two quick right-clicks stay two
    /// `MouseDown`s (two context-menu requests) rather than becoming a
    /// double-click. `button` names the button that was double-clicked,
    /// so a consumer matches on it rather than assuming one.
    ///
    /// A widget with no double-click meaning of its own receives this as
    /// a plain press of `button` (see
    /// [`crate::primitive::DynWidget::handle`]): two quick clicks on a
    /// `Button` activate it twice.
    DoubleClick {
        widget: Option<WidgetId>,
        button: MouseButton,
        position: Point,
    },
    /// Scroll-wheel event. **Routes to the widget under the cursor, not
    /// to the focused widget.** This is the native convention on every
    /// major desktop platform.
    Scroll {
        widget: Option<WidgetId>,
        delta: ScrollDelta,
        position: Point,
    },

    // ── Window ─────────────────────────────────────────────────────────
    WindowResized {
        viewport: Viewport,
    },
    /// Required capability on every windowed (non-TUI) backend —
    /// the app's only hook to observe or veto an OS-level window close
    /// (the "×" button, Alt-F4, window-manager close). Not applicable
    /// to TUI: a terminal has no OS window to close independently of
    /// the process exiting. The app's `Reaction` gates whether the close
    /// proceeds: `Exit` allows it, anything else vetoes it.
    WindowClose,
    WindowFocused(bool),
    /// Optional capability — Win emits this from `WM_DPICHANGED`;
    /// GTK observes the `DrawingArea`'s `notify::scale-factor` signal
    /// and macOS observes `NSWindowDidChangeBackingPropertiesNotification`,
    /// both firing on a live runtime DPI change (monitor move, external
    /// monitor plug/unplug) as well as at startup; TUI is always
    /// `scale == 1.0`, so it never applies there. `crate::runtime::preprocess_event`
    /// forces `EventOutcome::Redraw` for this variant regardless of what
    /// `AppLogic::handle` itself returns, so a repaint (and therefore a
    /// re-measure of any DPI-dependent layout) always follows receipt.
    DpiChanged(f32),

    /// Optional capability — one of the window's tri-state chrome flags
    /// (maximize/restore, fullscreen enter/exit, minimize/restore)
    /// changed: a window-manager keyboard shortcut, a title-bar
    /// double-click GTK/macOS handle natively, `Cmd+Ctrl+F`, or the app's
    /// own [`Backend::toggle_window_maximize`] /
    /// [`WindowControl::set_fullscreen`][crate::backend::WindowControl::set_fullscreen]
    /// call. Backends that wire this connect to their native "state
    /// changed" signal and push the window's fresh tri-state snapshot;
    /// apps use it to keep their own "is maximized" UI in sync. Not
    /// applicable to TUI: a terminal has no OS-level
    /// maximize/fullscreen/minimize state distinct from the alt-screen it
    /// already occupies.
    ///
    /// **This is a state snapshot, not a delta.** Treat it as idempotent:
    /// all three fields describe the window as it is now, so an app that
    /// assigns them (rather than toggling on receipt) stays correct even
    /// when the transition was one it requested itself. Producers
    /// deduplicate against the previously reported tri-state, so an
    /// ordinary resize drag — which changes none of the three — emits
    /// nothing.
    ///
    /// Win wires this off `WM_SIZE`, classifying from live `IsZoomed` /
    /// `IsIconic` queries plus
    /// [`WindowControl::is_fullscreen`][crate::backend::WindowControl::is_fullscreen]
    /// rather than from `WM_SIZE`'s `wParam`. One Win32 quirk surfaces
    /// through that: `IsZoomed` reports the `WS_MAXIMIZE` style, which
    /// Windows keeps set while a *maximized* window is minimized (so
    /// restoring it returns it to maximized rather than to its original
    /// size). Minimizing a maximized window therefore reports
    /// `maximized: true, minimized: true` together, and an app that
    /// renders a maximize/restore affordance should check `minimized`
    /// first. GTK and macOS have no producer yet.
    WindowStateChanged {
        maximized: bool,
        fullscreen: bool,
        minimized: bool,
    },

    // ── Drops + paste ──────────────────────────────────────────────────
    /// Optional capability — emitted by GTK (`gtk::DropTarget` on the
    /// `DrawingArea`), macOS (`NSDraggingDestination` on `QuadraView`),
    /// and Windows (`WM_DROPFILES`) when the user drops OS files onto
    /// the window. Not applicable to TUI: a terminal has no native
    /// drag-and-drop surface. `position` is in the same native units as
    /// every other pointer event (DIPs for GTK/macOS/Win).
    FilesDropped {
        paths: Vec<PathBuf>,
        position: Point,
    },
    ClipboardPaste(String),

    // ── Deep links / file associations / single-instance forwarding ────
    /// The OS asked this app to open one or more URLs and/or files.
    /// Emitted in two situations that apps handle identically:
    ///
    /// 1. **At startup**, decoded from `argv` (a `myapp://...` URL or a
    ///    document path the OS launched the process with — "open with",
    ///    a registered URL scheme handler, an OAuth callback redirect).
    /// 2. **At runtime**, when [`RunConfig::single_instance`] is enabled
    ///    and a second launch of the same app hands its request to the
    ///    already-running instance instead of starting a new process.
    ///
    /// `urls` and `files` are populated independently — a single launch
    /// can carry either, both, or (rarely) neither. Deliberately `String`
    /// rather than a parsed URL type: every value here is copied verbatim
    /// from whatever the OS handed the process with no validation.
    /// `files` uses `PathBuf` — same convention as [`Self::FilesDropped`].
    ///
    /// Registering as the OS handler for a scheme or extension is a
    /// packaging concern — quadraui does not do this for you. This
    /// variant only covers the runtime half: receiving the event once
    /// the OS has already routed it here.
    ///
    /// Routing: broadcast — there is no widget to hit-test or focus to
    /// route through.
    /// ```text
    /// $ grep -rn 'OpenRequested' ~/src/coord-tui/src ~/src/vimcode/src
    /// (no output — zero hits in both)
    /// ```
    ///
    /// Zero hits means neither consumer references this variant yet, but
    /// the real question for a *new enum variant* is whether either
    /// consumer's existing `match`es over `UiEvent` are exhaustive (no
    /// wildcard arm), since those would need to add one:
    ///
    /// - `vimcode`'s `tui_main/shell_app.rs::handle()` top-level dispatch
    ///   (`match event { UiEvent::KeyPressed { .. } => .., ..,
    ///   _ => Reaction::Continue }`) already ends in a wildcard arm.
    /// - `coord-tui`'s `app/events.rs::dispatch_handle()` top-level
    ///   dispatch (`match &event { UiEvent::KeyPressed { .. } => .., ..,
    ///   _ => {} }`) likewise already ends in a wildcard arm.
    ///
    /// Every other `UiEvent` match in both consumers is either an `if
    /// let` on one specific variant or itself wildcard-terminated. Adding
    /// `OpenRequested` compiles clean against both `develop`-tip
    /// checkouts with no consumer changes required.
    OpenRequested {
        urls: Vec<String>,
        files: Vec<PathBuf>,
    },

    // ── Clipboard copy notification ────────────────────────────────
    /// Text was copied to the clipboard by the TUI runner's built-in
    /// text-selection mechanism (click-drag → Ctrl-C). The payload is
    /// the text that was copied.
    ///
    /// This event is **distinct from [`Self::ClipboardPaste`]**. Paste
    /// means "insert text into the focused input"; `TextCopied` is a
    /// one-way notification that lets apps display a confirmation badge
    /// ("Copied!") without any risk of accidentally inserting text into
    /// an input widget that happens to handle `ClipboardPaste`.
    ///
    /// Routing: broadcast (no widget target — it is not input-focus
    /// routed). Apps that don't need copy confirmation can ignore it.
    TextCopied(String),

    // ── Focus ────────────────────────────────────────────────────────
    /// Keyboard focus moved (or was cleared).
    ///
    /// Emitted by the shared runner pipeline
    /// ([`crate::runtime::preprocess_event`]) whenever
    /// [`crate::focus::FocusTree::focus_next`]/`focus_prev` (driven
    /// by Tab/Shift+Tab) or [`crate::Backend::set_focus`]
    /// actually changes [`crate::Backend::focus_tree`]'s
    /// [`crate::focus::FocusTree::focused`] value. `None` means focus
    /// was cleared — no widget focused. A no-op cycle (e.g. Tab in a
    /// single-widget tab order) does not re-fire this event.
    ///
    /// Routing: broadcast — apps read the new value directly off the
    /// payload (or off [`crate::Backend::focus_tree`] at any later
    /// point) rather than this being routed to a specific widget's
    /// handler. Only fires for apps that opt in by returning a
    /// non-empty [`crate::runner::AppLogic::extra_tab_stops`].
    FocusChanged(Option<WidgetId>),

    // ── System theme change ─────────────────────────────────────────────
    /// The OS-level light/dark/accent/high-contrast preference changed
    /// while the app was running — the live counterpart to
    /// [`PlatformServices::system_theme`][crate::PlatformServices::system_theme]'s
    /// poll-on-demand query. Payload is the new value; apps that want the
    /// theme at startup call `system_theme()` once instead of waiting for
    /// this to fire.
    ///
    /// Win wires this off `WM_SETTINGCHANGE`, filtered to the
    /// `ImmersiveColorSet` setting name so it doesn't fire on every other
    /// unrelated settings change Windows bundles into that message. macOS
    /// wires it off `NSView`'s `viewDidChangeEffectiveAppearance` override
    /// point, which needs no notification-centre registration. GTK has no
    /// producer yet — same "declare the gap, don't fake it" posture as
    /// [`Self::WindowStateChanged`]: the variant exists so app code and
    /// the event vocabulary are ready before GTK wires its own native
    /// change notification (`Settings::connect_gtk_application_prefer_dark_theme_notify`).
    /// TUI has no equivalent OS notification at all — a terminal can't
    /// push, only answer a query — so it will never emit this variant.
    ///
    /// Routing: broadcast, like [`Self::TextCopied`]/[`Self::FocusChanged`].
    SystemThemeChanged(SystemTheme),

    // ── Display topology change ─────────────────────────────────────────
    /// The set of connected displays changed — a monitor was plugged in,
    /// unplugged, or its resolution/DPI/work-area changed — while the app
    /// was running. No payload: apps that care call
    /// [`PlatformServices::displays`][crate::PlatformServices::displays]
    /// again to get the fresh list, the same "event is a poke, not a
    /// snapshot" shape [`crate::UiEvent::FocusChanged`] uses for a
    /// pointer-sized payload instead of duplicating state that already has
    /// a getter. `DpiChanged` stays the narrower, already-wired live
    /// signal for "this window's own backing scale changed"; this variant
    /// is the broader "the whole display topology moved" one it doesn't
    /// cover (a monitor unplugged behind the window, say, with the
    /// window's own scale unaffected).
    ///
    /// Win wires this off `WM_DISPLAYCHANGE` — no payload to decode, so
    /// every receipt just pokes apps to re-read `displays()`. GTK and
    /// macOS have no producer yet — same "declare the gap, don't fake it"
    /// posture as [`Self::SystemThemeChanged`]/[`Self::WindowStateChanged`]:
    /// the variant exists so app code and the event vocabulary are ready
    /// before each backend wires its own native change notification
    /// (GTK's `gdk::Display::monitors` `items-changed` signal on the
    /// returned `gio::ListModel`, macOS's
    /// `NSApplicationDidChangeScreenParametersNotification`). TUI has no
    /// equivalent OS notification — a terminal resize arrives as
    /// [`Self::WindowResized`], not a display-topology change — so it will
    /// never emit this variant.
    ///
    /// Routing: broadcast, like [`Self::TextCopied`]/[`Self::FocusChanged`].
    DisplaysChanged,

    // ── Power state change ──────────────────────────────────────────────
    /// A power-state transition occurred: the system is suspending or
    /// resumed, switched between battery and AC, or the screen locked or
    /// unlocked. Payload names which one — see
    /// [`PowerEventKind`]. The live counterpart to
    /// [`PlatformServices::on_battery`][crate::PlatformServices::on_battery]/
    /// [`PlatformServices::thermal_state`][crate::PlatformServices::thermal_state]'s
    /// poll-on-demand queries.
    ///
    /// **No backend emits this yet.** Same "declare the gap, don't fake
    /// it" posture as [`Self::SystemThemeChanged`]/[`Self::DisplaysChanged`]
    /// (also zero producers today): the variant exists so app code and the
    /// event vocabulary are ready before a backend wires the native
    /// notification (macOS's `NSWorkspace` sleep/wake/battery
    /// notifications and `CGSessionDidLock`/`DidUnlock`, Win's
    /// `WM_POWERBROADCAST`/`WTSRegisterSessionNotification`, GTK/Linux's
    /// `org.freedesktop.login1` `PrepareForSleep` signal and
    /// `org.freedesktop.UPower`'s `OnBattery` property) into it. TUI has
    /// no equivalent OS notification to forward — a terminal process isn't
    /// told when the host suspends, resumes, or changes power source — so
    /// it will never emit this variant; see [`crate::power`]'s module doc.
    ///
    /// Routing: broadcast, like [`Self::TextCopied`]/[`Self::FocusChanged`].
    PowerStateChanged {
        kind: PowerEventKind,
    },

    // ── Cross-primitive scroll event ──────────────────────────────────
    /// A scrollbar drag or click resolved to a new offset. Generic
    /// over widget type — the `widget` field carries whatever
    /// `WidgetId` the app used when calling
    /// [`crate::DragState::begin`] with
    /// [`crate::DragTarget::ScrollbarY`]. Apps dispatch on `widget`
    /// and apply `new_offset` to the corresponding scroll-state
    /// field (palette `scroll_offset`, tree `scroll_top`, etc.).
    /// Replaces the old per-primitive `ScrollOffsetChanged` variants.
    ScrollOffsetChanged {
        widget: WidgetId,
        new_offset: usize,
    },

    /// A windowed list, tree, table or text display (one whose descriptor
    /// sets `items_window`) scrolled or moved its cursor outside the rows
    /// it has loaded: re-render widget `id` with `items_window.start =
    /// start` and the `count` rows from there. `count` is bounded by a
    /// few viewports, never by the collection's total.
    ///
    /// Routing: emitted by the widget, after the input that moved it —
    /// never at paint time, so a first frame or a grown viewport over
    /// unloaded rows shows placeholders until the app sends them or the
    /// next input asks. A [`crate::CellGrid`] asks for its cells through
    /// its own `CellGridEvent::CellsRequested` instead; see
    /// [`crate::behaviour::row_window`] for how the two map.
    RowsRequested {
        /// The windowed widget asking for rows.
        id: WidgetId,
        /// The absolute index of the first row to send, the next
        /// `items_window.start`.
        start: usize,
        /// How many rows to send from `start`.
        count: usize,
    },

    /// A standalone [`crate::Scrollbar`] widget resolved a gesture —
    /// thumb drag, track page, or wheel — to a new thumb position,
    /// expressed as `fraction` of the thumb's available travel
    /// (`0.0` = start of the track, `1.0` = end).
    ///
    /// A fraction rather than an item index because the `Scrollbar`
    /// descriptor is geometry-only: it carries the track and thumb it
    /// paints, never the content length or viewport size the offset in
    /// [`Self::ScrollOffsetChanged`] counts in. The host owns that
    /// content extent, so it maps `fraction` onto its own scroll state
    /// (`fraction * (total - visible)` for a row-indexed list,
    /// `fraction * max_scroll_px` for a pixel viewport).
    ///
    /// Routing: emitted by the widget that was hit, so `widget` is
    /// always the scrollbar's own id.
    ScrollbarMoved {
        widget: WidgetId,
        fraction: f32,
    },

    /// A standalone [`crate::Switch`] flipped, via
    /// [`crate::Switch::handle_key`] (`Enter`/`Space` while focused) or
    /// [`crate::Switch::click`] (a left click, regardless of focus).
    /// `value` is the *new* value, so a host doesn't need to re-read the
    /// descriptor after applying the event.
    SwitchToggled {
        widget: WidgetId,
        value: bool,
    },

    /// A standalone [`crate::RadioGroup`]'s selection changed, via
    /// [`crate::RadioGroup::handle_key`] (arrow-key cursor movement) or
    /// [`crate::RadioGroup::select`] (a click on a specific option).
    /// `index` is into [`crate::RadioGroup::options`].
    RadioGroupSelectionChanged {
        widget: WidgetId,
        index: usize,
    },

    /// A standalone [`crate::Button`] activated, via
    /// [`crate::Button::handle_key`] (`Enter`/`Space` while focused) or
    /// [`crate::Button::click`] (a left click, regardless of focus).
    ButtonActivated {
        widget: WidgetId,
    },

    /// A press landed on a clickable container's own area
    /// ([`crate::frame_tree::FrameTree::push_container`], or an app-layer
    /// `column`/`row` given an id or a click handler) and no widget
    /// inside it claimed the press: it fell in the container's padding
    /// or gaps, or on passive content such as a plain label. The
    /// innermost such container containing the press reports it.
    /// `double_click` is `true` for the second press of a double click,
    /// which arrives after the first press's own report.
    ContainerClicked {
        container: WidgetId,
        button: MouseButton,
        double_click: bool,
    },

    /// A [`crate::CommandCenter`]'s back arrow, forward arrow or search
    /// box was activated — a left press on that part, or an
    /// assistive-technology `Click` (which activates the search box).
    /// `target` names which part.
    CommandCenterActivated {
        widget: WidgetId,
        target: crate::CommandCenterTarget,
    },

    // ── Text selection ────────────────────────────────────────────────
    /// A mouse text-selection drag extended or finalised its range.
    /// Emitted by [`crate::dispatch::dispatch_mouse_drag`] while a
    /// [`crate::DragTarget::TextSelection`] is active.
    ///
    /// `anchor` is the screen position where the drag started (set
    /// once at click-down; does not change during the drag). `focus`
    /// is the current cursor position. Both are in the backend's
    /// native units (TUI: cells; GTK/macOS: pixels).
    ///
    /// The range `anchor → focus` defines what is currently selected —
    /// call [`crate::dispatch::text_selection_line_range`] to convert
    /// the pair to a list of `(row, col_start, col_end)` spans.
    /// The TUI backend applies selection highlights automatically
    /// inside the draw loop; other backends may consume this event to
    /// drive native selection highlight.
    ///
    /// If the user releases without moving (plain click), this event
    /// is never emitted; the app receives a plain `MouseDown + MouseUp`
    /// pair instead.
    TextSelectionChanged {
        region: WidgetId,
        anchor: Point,
        focus: Point,
    },

    // ── Split-tree divider drag ────────────────────────────────────────
    /// A [`crate::SplitTree`] — or [`crate::Split`] — divider drag
    /// moved. Emitted by [`crate::dispatch::dispatch_mouse_drag`] while
    /// a [`crate::DragTarget::SplitDivider`] is active.
    ///
    /// `tree` identifies which tree or `Split` (apps may host more than
    /// one — e.g. vimcode's editor-group tree and per-group window
    /// tree); apps dispatch on it and apply the update to the
    /// corresponding state. `split_index` is the pre-order index of the
    /// `SplitTree::Split` node being resized (see
    /// [`crate::SplitTreeDivider::split_index`]) — always `0` for a
    /// plain `Split`, which has exactly one divider. `new_ratio` is the
    /// resolved, already-clamped `0.0..=1.0` ratio ready to feed
    /// directly to [`crate::SplitTree::set_ratio_at_index`] or, for a
    /// `Split`, straight into `Split::ratio`.
    SplitDividerDragged {
        tree: WidgetId,
        split_index: usize,
        new_ratio: f32,
    },

    // ── Native menu activation ────────────────────────────────────────
    /// A menu item was activated via a native menu installer
    /// ([`Backend::install_menu_bar`][crate::Backend::install_menu_bar]).
    /// Carries the activated item's `WidgetId` regardless of nesting
    /// depth — submenu structure is transparent to the app.
    ///
    /// The in-window `MenuBar` primitive resolves clicks via
    /// [`crate::MenuBarLayout::hit_test`] / [`crate::MenuBarHit::Item`]
    /// instead; this variant is specifically for system-installed menus
    /// (macOS NSMenu; future Win32 `SetMenu`).
    MenuActivated(WidgetId),

    /// A right-click context menu — native (via
    /// [`Backend::show_context_menu`][crate::Backend::show_context_menu])
    /// or in-window painted (via
    /// [`crate::compose::ContextMenuController`]) — had one of its items
    /// activated. Carries the activated item's own `WidgetId` regardless
    /// of how deep it's nested under [`crate::ContextMenuItem::submenu`]
    /// parents — the same "nesting depth is transparent to the app"
    /// contract [`Self::MenuActivated`]'s own doc states. Distinct from
    /// [`Self::MenuActivated`] so apps can route menu-bar and
    /// context-menu activations through different handlers when needed.
    ContextMenuItemActivated(WidgetId),

    /// A native right-click context menu was dismissed — either after
    /// activation (immediately following the matching
    /// [`Self::ContextMenuItemActivated`]) or by cancel (Escape /
    /// click outside / second right-click). Apps that don't track
    /// open-menu state can ignore this variant.
    ContextMenuDismissed,

    // ── In-canvas modal overlays ─────────────────────────────────────────
    /// An in-canvas message/alert/confirm [`crate::Dialog`] opened via
    /// [`crate::compose::MessageDialog`] was resolved — the user
    /// activated one of its buttons by click, Enter, or Escape resolving to
    /// the cancel/default button. Carries that button's own `WidgetId`
    /// ([`crate::backend::MessageDialogChoice`]) — the same shape
    /// [`Self::ContextMenuItemActivated`] carries for a context-menu
    /// selection.
    MessageDialogResolved(WidgetId),

    /// An action button on an in-canvas [`crate::Toast`] (painted via a
    /// binding's `show_toast`-style surface, on the same anchored-overlay
    /// slot `MessageDialogResolved` uses) was clicked. Carries the
    /// action's own `WidgetId` ([`crate::ToastButton::id`]) — the same
    /// shape [`Self::ContextMenuItemActivated`] carries for a context-menu
    /// selection. [`Self::ToastDismissed`] is the dismiss `×`'s own event,
    /// not this one.
    ToastActionClicked(WidgetId),

    /// An in-canvas [`crate::Toast`]'s dismiss `×` affordance was clicked,
    /// closing it. Carries that toast's own `WidgetId` — lets an app drop
    /// whatever record it kept of the toast (e.g. to stop an auto-expire
    /// timer for it) without needing to poll whether it is still showing.
    /// Not dispatched for a toast closed programmatically (a binding's own
    /// `dismissOverlay`/`dismiss_toast`-style call): the caller that closed
    /// it already knows.
    ToastDismissed(WidgetId),

    /// A content-bearing float ("popover" — a [`crate::Float`] opened with
    /// a layout-tree subtree inside it rather than host-painted content)
    /// was dismissed on its own, by Escape (when nothing in its content
    /// subtree claimed the key first) or by a click outside its bounds.
    /// Carries that float's own [`crate::Float::id`]. Not
    /// dispatched for a popover closed programmatically (a binding's own
    /// `dismissOverlay`/`dismiss_float`-style call) — the caller that
    /// closed it already knows — nor for a plain, chrome-only float with
    /// no content: a host painting that content itself already learns
    /// its own Escape/outside-click through the normal event flow, the
    /// same "no event on plain cancel" shape [`Self::ContextMenuDismissed`]
    /// documents.
    PopoverDismissed(WidgetId),

    /// An item in an in-canvas [`crate::Completions`] popup was activated
    /// by a click or Enter. `.0` is the popup's own `WidgetId`
    /// ([`crate::Completions::id`]); `.1` is the index into
    /// [`crate::Completions::items`] that was chosen. Escape, or a click
    /// outside the popup, dismisses it without dispatching any event —
    /// mirroring [`Self::ContextMenuDismissed`]'s "no event on plain
    /// cancel" shape, except even the cancel notification is skipped here
    /// since a completions popup is reopened fresh on every keystroke
    /// anyway.
    CompletionItemActivated(WidgetId, usize),

    /// A clickable link inside an in-canvas [`crate::RichTextPopup`] was
    /// clicked. `.0` is the popup's own `WidgetId`
    /// ([`crate::RichTextPopup::id`]); `.1` is the activated
    /// [`crate::RichTextLink::url`]. Escape, or a click outside the
    /// popup, dismisses it without dispatching any event, same as
    /// [`Self::CompletionItemActivated`]'s dismissal shape.
    RichTextLinkClicked(WidgetId, String),

    // ── Tray / status-bar icon ──────────────────────────────────────────
    /// The user clicked the app's tray/status-bar icon
    /// ([`crate::backend::TrayService::set_icon`]) with no menu currently
    /// intercepting the click. Carries which mouse button was pressed —
    /// tray icons commonly bind left-click to "show/focus the main
    /// window" and right-click to something else, so apps need the
    /// distinction the way [`Self::MouseDown`] already carries one.
    ///
    /// **Does not fire while a menu is attached** via
    /// [`crate::backend::TrayService::set_menu`] on every backend that
    /// implements one today — clicking (either button) opens the menu
    /// instead, and menu selection arrives as
    /// [`Self::ContextMenuItemActivated`], the same variant a right-click
    /// context menu produces (see each backend's `impl TrayService` doc,
    /// e.g. `macos::tray`'s module doc, for the native platform
    /// behaviour this mirrors). Detach the menu (an empty
    /// [`ContextMenu`][crate::primitives::context_menu::ContextMenu]) to
    /// go back to receiving this variant.
    ///
    /// Routing: broadcast, like [`Self::TextCopied`] — a tray icon has no
    /// `WidgetId` of its own to route through.
    ///
    /// Not applicable to TUI: [`crate::backend::Backend::tray`] is
    /// permanently `None` there (a terminal has no notification-area
    /// concept — see that method's doc), so `TuiBackend` never produces
    /// this variant.
    TrayClicked {
        button: MouseButton,
    },

    // ── System notification activation ──────────────────────────────────
    /// The user activated a system notification sent through
    /// [`crate::backend::PlatformServices::send_notification`] — either
    /// the notification body itself (`action: None`) or one of the
    /// action buttons registered on it via
    /// [`crate::backend::Notification::with_action`] (`action:
    /// Some(id)`, the same `WidgetId` passed to that call).
    ///
    /// `tag` carries [`crate::backend::Notification::tag`]'s value
    /// through unchanged, so an app that fired several tagged
    /// notifications can tell which one this activation belongs to
    /// without inventing its own out-of-band id scheme. `None` when the
    /// firing `Notification` carried no tag.
    ///
    /// **Not every backend can produce this.** GTK's `gio::Notification`
    /// action/default-action `GAction`s (wired in `gtk::services`),
    /// macOS's bundled `.app` path (`UNUserNotificationCenter`'s delegate,
    /// wired in `macos::services`) and Win's WinRT
    /// `ToastNotificationManager` toast (wired in `win::services`,
    /// `ToastNotification::Activated`) all have a native click-through
    /// channel and emit this variant. macOS falls back to `osascript
    /// display notification` for an unbundled host (no
    /// `CFBundleIdentifier` to authorize against), and Win falls back to a
    /// `Shell_NotifyIconW` balloon when no AUMID/WinRT path is available;
    /// neither fallback can report an activation — see each backend's
    /// `send_notification` doc for what each path covers. TUI
    /// (and any other backend with `BackendCaps::notifications == false`)
    /// degrades notifications to the in-canvas `Toast` primitive instead
    /// (see `compose::notification::notify_or_toast`); a toast's own action
    /// button click resolves through
    /// [`crate::primitives::toast::ToastStackLayout::hit_test`] /
    /// [`crate::primitives::toast::ToastHit`] from an ordinary
    /// `MouseDown`/`MouseUp`, not through this variant.
    ///
    /// Routing: broadcast, like [`Self::TrayClicked`] — a notification
    /// has no `WidgetId` of its own to route through (its *action*
    /// does, carried in the payload instead).
    NotificationActivated {
        tag: Option<String>,
        action: Option<WidgetId>,
    },

    // ── Primitive-specific events bubble up by WidgetId ───────────────
    Tree(WidgetId, TreeEvent),
    List(WidgetId, ListViewEvent),
    Form(WidgetId, FormEvent),
    Palette(WidgetId, PaletteEvent),
    TabBar(WidgetId, TabBarEvent),
    StatusBar(WidgetId, StatusBarEvent),
    ActivityBar(WidgetId, ActivityBarEvent),
    Terminal(WidgetId, TerminalEvent),
    TextDisplay(WidgetId, TextDisplayEvent),
    Chart(WidgetId, ChartEvent),
    DataTable(WidgetId, DataTableEvent),
    /// An [`crate::IconGrid`] tile was selected, activated, or asked for
    /// its context menu — see [`IconGridEvent`]'s own variants.
    IconGrid(WidgetId, IconGridEvent),
    /// A [`crate::TreeTable`] chevron/row/header/column interaction — see
    /// [`TreeTableEvent`]'s own variants, in particular
    /// [`TreeTableEvent::ToggleExpanded`] for the branch-expand chevron
    /// click [`DataTableEvent`] has no counterpart for. Built by
    /// [`crate::TreeTableLayout::hit_test`] +
    /// [`crate::TreeTableLayout::chevron_toggle`], the same pure
    /// layout/hit-test API every pixel backend's `TreeTable` layout
    /// already returns — so a binding resolves this without duplicating
    /// chevron-bounds math.
    TreeTable(WidgetId, TreeTableEvent),
    /// A `TreeTableModel` (wire kind
    /// `"tree_table_controller"`) row, chevron or header interaction,
    /// naming rows by the app's node ids. Serialized as
    /// `{"TreeTableController": [id, event]}`.
    #[serde(rename = "TreeTableController")]
    TreeTableModel(WidgetId, crate::TreeTableModelEvent),
    /// A [`crate::CellGrid`] cell was clicked, moving the cursor to its
    /// absolute `(row, col)` — see [`CellGridEvent::CursorMoved`]. Built
    /// by [`crate::a11y::route_action`] for an assistive-technology
    /// `Click` against a `cell.{row}.{col}` node; a mouse-driven click
    /// produces the identical event through a host's own
    /// `CellGridPrimitiveLayout::hit_test`. Also carries
    /// [`CellGridEvent::CellsRequested`], which a host builds directly
    /// from [`crate::CellGrid::cells_requested`] once per frame rather
    /// than from any particular `UiEvent` — see that method's doc.
    CellGrid(WidgetId, CellGridEvent),
    /// A [`crate::Breadcrumbs`] crumb/overflow/empty-space click or
    /// keyboard-focus move — see [`BreadcrumbsEvent`]'s own variants.
    Breadcrumbs(WidgetId, BreadcrumbsEvent),
    /// A [`crate::MultiSectionView`] header, divider, scrollbar or aux
    /// input was used, or one of its section bodies reported an event —
    /// see [`crate::MultiSectionViewEvent`].
    MultiSectionView(
        WidgetId,
        crate::primitives::multi_section_view::MultiSectionViewEvent,
    ),
    /// A [`crate::Chat`] was submitted, cancelled or clicked, or one of
    /// its controlled fields changed — see [`crate::ChatEvent`].
    Chat(WidgetId, crate::compose::chat::ChatEvent),
    /// A [`crate::Sidebar`] section, row or form field was used, or one of
    /// its controlled fields changed — see [`crate::SidebarAction`].
    Sidebar(WidgetId, crate::compose::sidebar::SidebarAction),
    /// A [`crate::TabGroup`] tab, divider or pane was used — see
    /// [`crate::TabGroupEvent`].
    TabGroup(WidgetId, crate::compose::tab_group::TabGroupEvent),
    /// A [`crate::ScrollView`] resolved a wheel, key or scrollbar gesture
    /// to a new offset — see [`crate::ScrollViewEvent`].
    ScrollView(WidgetId, crate::primitives::scroll_view::ScrollViewEvent),
    /// A pointer or wheel gesture on a [`crate::Editor`], resolved against
    /// its layout — see [`crate::EditorEvent`].
    Editor(WidgetId, crate::primitives::editor::EditorEvent),
    /// A click or drag on a [`crate::Minimap`] — see
    /// [`crate::MinimapEvent`].
    Minimap(WidgetId, crate::primitives::minimap::MinimapEvent),
    /// A key, click or context-menu request on a [`crate::BoardModel`] —
    /// see [`crate::BoardAction`].
    Board(WidgetId, crate::primitives::board::BoardAction),
    /// A stage of a [`crate::PipelineView`] was focused, selected or
    /// activated — see [`crate::PipelineEvent`].
    PipelineView(WidgetId, crate::primitives::pipeline_view::PipelineEvent),
    /// A [`crate::DiffView`] scrolled or moved focus between its panes —
    /// see [`crate::DiffViewEvent`].
    DiffView(WidgetId, crate::primitives::diff_view::DiffViewEvent),
    /// A [`crate::MessageList`] scrolled — see
    /// [`crate::MessageListEvent`].
    MessageList(WidgetId, crate::primitives::message_list::MessageListEvent),
    /// A [`crate::FindReplacePanel`] field was edited, a switch flipped, or
    /// a match/replace/close action requested — see
    /// [`crate::FindReplaceEvent`].
    FindReplace(WidgetId, crate::primitives::find_replace::FindReplaceEvent),
    /// A [`crate::compose::HelpOverlay`] cheatsheet asked to open or
    /// close; the host writes it onto the overlay's `open`.
    HelpOverlay(WidgetId, crate::compose::HelpOverlayAction),
    /// A [`crate::compose::FilePicker`] or [`crate::compose::FolderPicker`]
    /// confirmed a path, was dismissed, or asked the host to apply a
    /// browsing change.
    PathPicker(WidgetId, crate::compose::PathPickerAction),
    /// A [`crate::compose::DualModePalette`] confirmed an item or text,
    /// was dismissed, or asked the host to apply a query, mode or
    /// highlight change.
    DualModePalette(WidgetId, crate::compose::DualModePaletteAction),
    /// A [`crate::compose::AppMenu`] opened, closed or moved within its
    /// cascade; the host applies the new view onto the menu.
    AppMenu(WidgetId, crate::compose::AppMenuEvent),
    /// An app shell ([`crate::ShellView`]) resolved a gesture on its own
    /// chrome — a panel switch, a sidebar or bottom-panel resize or hide,
    /// a bottom activity item click. The id is the shell's own.
    ShellView(WidgetId, crate::compose::app_shell::ShellEvent),
    /// A [`crate::BottomPanel`]'s tab strip activated or closed a tab, or
    /// toggled the panel maximised. The id is the panel's own.
    BottomPanel(WidgetId, crate::compose::bottom_panel::BottomPanelEvent),
    /// A [`crate::Workspace`] strip asked to activate, close or promote a
    /// document. The id is the workspace's own.
    Workspace(WidgetId, crate::compose::workspace::WorkspaceEvent),
    /// A [`crate::Toolbar`] button was clicked (mouse) or activated via
    /// Enter/Space while keyboard-focused — the id is the toolbar's own,
    /// matching every other chrome-bar variant above (`StatusBar`,
    /// `ActivityBar`); the clicked/activated button's own id and new
    /// `is_active` state are carried in the [`ToolbarEvent`] payload. Built
    /// by [`crate::Toolbar::click`]/[`crate::Toolbar::activate_focused`].
    Toolbar(WidgetId, ToolbarEvent),
    /// A [`crate::Canvas`]'s declared [`crate::CanvasRegion`] was clicked,
    /// double-clicked, or gained/lost pointer hover — the id is the
    /// canvas's own, matching every other primitive-specific variant above;
    /// which region (if any) is carried in the [`CanvasEvent`] payload. Only
    /// ever built against a hit resolved through
    /// [`crate::CanvasLayout::region_hit_test`] — see [`CanvasEvent`]'s own
    /// doc for when a `Canvas` click produces none of these at all.
    Canvas(WidgetId, CanvasEvent),

    // ── Escape hatch ───────────────────────────────────────────────────
    /// Backend-specific event the crate couldn't normalise. Apps ignore
    /// unless they want to special-case a platform.
    BackendNative(BackendNativeEvent),

    // ── Background-thread wake ──────────────────────────────────────────
    /// An app-defined value delivered from a background thread through
    /// [`crate::Backend::waker`].
    ///
    /// `waker()` returns a `Send + Sync` closure any thread can call
    /// with a [`UserPayload`]; the backend wakes its event loop and
    /// delivers the payload as `UiEvent::User` to
    /// [`crate::runner::AppLogic::handle`], the same way any other
    /// event reaches the app.
    ///
    /// Routing: broadcast — there is no widget to hit-test or focus to
    /// route through. Apps downcast the payload via
    /// [`UserPayload::downcast_ref`] against whatever concrete type they
    /// handed to [`UserPayload::new`] on the producing thread.
    User(UserPayload),
}

// ─── Shared constructors ────────────────────────────────────────────────────
//
// Every backend's `events.rs` translates native input into `UiEvent`.
// Only three things are genuinely backend-native: the keysym/keycode → `Key`
// table, the button-number → `MouseButton` map, and the modifier-mask →
// `Modifiers` map. The event *shape* — which fields `MouseDown` carries,
// that `widget` starts `None` pending hit-test, the scroll sign-flip
// convention — is shared across all backends. These free functions are the
// single place that shape lives; backends call them instead of writing the
// `UiEvent::MouseDown { .. }` struct literal themselves.

/// Build a [`UiEvent::MouseDown`]. `widget` always starts `None` — hit-test
/// resolution happens downstream in [`crate::dispatch`], not in the
/// translator.
pub fn mouse_down(button: MouseButton, x: f32, y: f32, modifiers: Modifiers) -> UiEvent {
    UiEvent::MouseDown {
        widget: None,
        button,
        position: Point::new(x, y),
        modifiers,
    }
}

/// Build a [`UiEvent::MouseUp`].
pub fn mouse_up(button: MouseButton, x: f32, y: f32) -> UiEvent {
    UiEvent::MouseUp {
        widget: None,
        button,
        position: Point::new(x, y),
    }
}

/// Build a [`UiEvent::MouseMoved`].
pub fn mouse_moved(x: f32, y: f32, buttons: ButtonMask) -> UiEvent {
    UiEvent::MouseMoved {
        position: Point::new(x, y),
        buttons,
    }
}

/// Build a [`UiEvent::Scroll`], owning the native-to-quadraui sign flip
/// once instead of every backend re-deriving (and re-commenting) it.
///
/// `dy_native_down_positive` is the caller's vertical delta using the
/// convention where **positive means scroll-down / content-forward** —
/// GTK `EventControllerScroll`'s `dy` and crossterm's `ScrollUp`/
/// `ScrollDown` (translated to the equivalent -1.0 / +1.0 notch) use
/// this convention natively. `UiEvent::Scroll::delta`'s convention is
/// the opposite — **positive `y` = up, toward the top of content** —
/// so this negates once, here, rather than in each caller.
///
/// `dx` is passed straight through unnegated: every native backend
/// quadraui supports already agrees with quadraui's positive-x-is-right
/// convention, so there is no flip to own.
///
/// Two native backends do *not* follow the positive-down convention on
/// their raw delta and so pre-negate before calling this constructor,
/// cancelling this function's negation back out: Win-GUI
/// (`win::events::win_wheel_to_uievent`'s doc explains why it skips
/// this constructor entirely) and Cocoa, whose `NSEvent.scrollingDeltaY`
/// already matches quadraui's "positive = up" sign natively
/// (`macos::events::ns_scroll` negates its `dy` before calling in, so
/// the two negations cancel).
pub fn scroll(dx: f32, dy_native_down_positive: f32, x: f32, y: f32) -> UiEvent {
    UiEvent::Scroll {
        widget: None,
        delta: ScrollDelta::new(dx, -dy_native_down_positive),
        position: Point::new(x, y),
    }
}

/// Build a [`UiEvent::WindowResized`].
pub fn window_resized(width: f32, height: f32, scale: f32) -> UiEvent {
    UiEvent::WindowResized {
        viewport: Viewport::new(width, height, scale),
    }
}

/// Build a [`UiEvent::FilesDropped`]. `x`/`y` are the drop
/// position in the backend's native units — already-scaled DIPs for
/// GTK/macOS/Win, matching every other pointer event's convention.
pub fn files_dropped(paths: Vec<PathBuf>, x: f32, y: f32) -> UiEvent {
    UiEvent::FilesDropped {
        paths,
        position: Point::new(x, y),
    }
}

/// Build a [`UiEvent::OpenRequested`] by classifying a flat
/// list of raw OS-provided strings — `argv`, or a decoded
/// `WM_COPYDATA`/single-instance-forwarding payload — into the variant's
/// `urls`/`files` buckets.
///
/// A string containing `"://"` is treated as a URL (`myapp://callback`,
/// `https://example.com/...`); everything else is treated as a
/// filesystem path. This is the same heuristic a shell already applies
/// when it decides whether to hand a bare command-line argument to a
/// URL-scheme handler or open it as a file.
///
/// Not every backend needs this: GTK's `gio::File` arrives
/// pre-classified (`File::path()` vs `File::uri()`) and macOS's Launch
/// Services delegate methods are already split into
/// `application:openURLs:` / `application:openFiles:`, so only Win's
/// plain-string `argv` and `WM_COPYDATA` payload actually call this.
pub fn classify_open_args(args: impl IntoIterator<Item = String>) -> UiEvent {
    let mut urls = Vec::new();
    let mut files = Vec::new();
    for arg in args {
        if arg.contains("://") {
            urls.push(arg);
        } else {
            files.push(PathBuf::from(arg));
        }
    }
    UiEvent::OpenRequested { urls, files }
}

#[cfg(test)]
mod named_key_tests {
    use super::*;

    #[test]
    fn f_key_name_is_not_truncated_above_f12() {
        assert_eq!(NamedKey::F(1).name(), "F1");
        assert_eq!(NamedKey::F(12).name(), "F12");
        assert_eq!(NamedKey::F(13).name(), "F13");
        assert_eq!(NamedKey::F(24).name(), "F24");
    }

    #[test]
    fn named_keys_keep_their_title_case_spelling() {
        assert_eq!(NamedKey::Escape.name(), "Escape");
        assert_eq!(NamedKey::Enter.name(), "Enter");
        assert_eq!(NamedKey::Up.name(), "Up");
        assert_eq!(NamedKey::Menu.name(), "Menu");
    }
}

#[cfg(test)]
mod user_payload_tests {
    use super::*;

    #[test]
    fn downcast_ref_recovers_the_original_type() {
        let payload = UserPayload::new(42_i32);
        assert_eq!(payload.downcast_ref::<i32>(), Some(&42));
        assert_eq!(payload.downcast_ref::<String>(), None);
    }

    #[test]
    fn clone_is_a_shallow_arc_clone_not_a_deep_copy() {
        let payload = UserPayload::new(String::from("hello"));
        let cloned = payload.clone();
        // Both point at the exact same allocation — cloning a `UserPayload`
        // must not require the erased inner type to implement `Clone`.
        assert_eq!(
            cloned.downcast_ref::<String>(),
            payload.downcast_ref::<String>()
        );
        assert_eq!(payload, cloned, "a clone must be `==` to its source");
    }

    #[test]
    fn partial_eq_is_pointer_identity_not_structural() {
        let a = UserPayload::new(1_i32);
        let b = UserPayload::new(1_i32);
        assert_ne!(
            a, b,
            "two payloads with equal contents but distinct allocations must not be equal — \
             there is no generic structural equality for an erased Any"
        );
        let a_clone = a.clone();
        assert_eq!(a, a_clone, "a clone of the same allocation must be equal");
    }

    #[test]
    fn debug_never_panics_and_never_exposes_raw_content() {
        let payload = UserPayload::new("do not leak me".to_string());
        let rendered = format!("{payload:?}");
        assert!(
            !rendered.contains("do not leak me"),
            "Debug must print a placeholder, not the erased payload's contents"
        );
    }

    #[test]
    fn serialize_fails_with_a_descriptive_error_instead_of_panicking() {
        let payload = UserPayload::new(1_i32);
        let err = serde_json::to_string(&payload)
            .expect_err("UiEvent::User payloads must not be serialisable");
        assert!(err.to_string().contains("cannot be serialised"));
    }

    #[test]
    fn deserialize_fails_with_a_descriptive_error_instead_of_panicking() {
        let err = serde_json::from_str::<UserPayload>("null")
            .expect_err("UiEvent::User must never be constructible from wire data");
        assert!(err.to_string().contains("cannot be deserialised"));
    }

    /// A `UserPayload` must round-trip through a `UiEvent::User` and back
    /// out through the crate's own `Clone`/`PartialEq`/`Debug` derives.
    #[test]
    fn user_event_clones_and_compares_via_the_wrapped_payload() {
        let ev = UiEvent::User(UserPayload::new(7_i32));
        let cloned = ev.clone();
        assert_eq!(ev, cloned);
        match &cloned {
            UiEvent::User(payload) => assert_eq!(payload.downcast_ref::<i32>(), Some(&7)),
            other => panic!("expected UiEvent::User, got {other:?}"),
        }
    }
}

#[cfg(test)]
mod shared_constructor_tests {
    use super::*;

    #[test]
    fn mouse_down_builds_expected_shape() {
        let mods = Modifiers {
            ctrl: true,
            ..Default::default()
        };
        let ev = mouse_down(MouseButton::Left, 1.0, 2.0, mods);
        match ev {
            UiEvent::MouseDown {
                widget,
                button,
                position,
                modifiers,
            } => {
                assert!(widget.is_none());
                assert_eq!(button, MouseButton::Left);
                assert_eq!(position, Point::new(1.0, 2.0));
                assert!(modifiers.ctrl);
            }
            other => panic!("expected MouseDown, got {other:?}"),
        }
    }

    #[test]
    fn mouse_up_builds_expected_shape() {
        let ev = mouse_up(MouseButton::Right, 3.0, 4.0);
        assert_eq!(
            ev,
            UiEvent::MouseUp {
                widget: None,
                button: MouseButton::Right,
                position: Point::new(3.0, 4.0),
            }
        );
    }

    #[test]
    fn mouse_moved_builds_expected_shape() {
        let buttons = ButtonMask {
            left: true,
            ..Default::default()
        };
        let ev = mouse_moved(5.0, 6.0, buttons);
        assert_eq!(
            ev,
            UiEvent::MouseMoved {
                position: Point::new(5.0, 6.0),
                buttons,
            }
        );
    }

    #[test]
    fn scroll_negates_native_down_positive_dy() {
        // Native wheel-down (dy = +1) becomes quadraui's "not up" (-1).
        let ev = scroll(0.0, 1.0, 10.0, 20.0);
        assert_eq!(
            ev,
            UiEvent::Scroll {
                widget: None,
                delta: ScrollDelta::new(0.0, -1.0),
                position: Point::new(10.0, 20.0),
            }
        );
    }

    #[test]
    fn scroll_leaves_dx_unflipped() {
        let ev = scroll(2.5, 0.0, 0.0, 0.0);
        match ev {
            UiEvent::Scroll { delta, .. } => {
                assert_eq!(delta.x, 2.5);
                assert_eq!(delta.y, 0.0);
            }
            other => panic!("expected Scroll, got {other:?}"),
        }
    }

    #[test]
    fn window_resized_builds_expected_shape() {
        let ev = window_resized(1920.0, 1080.0, 2.0);
        assert_eq!(
            ev,
            UiEvent::WindowResized {
                viewport: Viewport::new(1920.0, 1080.0, 2.0),
            }
        );
    }

    #[test]
    fn classify_open_args_splits_urls_from_files() {
        let ev = classify_open_args(vec![
            "myapp://callback?code=abc".to_string(),
            "/home/user/report.pdf".to_string(),
            "https://example.com/oauth".to_string(),
            "relative/path.txt".to_string(),
        ]);
        assert_eq!(
            ev,
            UiEvent::OpenRequested {
                urls: vec![
                    "myapp://callback?code=abc".to_string(),
                    "https://example.com/oauth".to_string(),
                ],
                files: vec![
                    PathBuf::from("/home/user/report.pdf"),
                    PathBuf::from("relative/path.txt"),
                ],
            }
        );
    }

    #[test]
    fn classify_open_args_handles_empty_input() {
        let ev = classify_open_args(Vec::<String>::new());
        assert_eq!(
            ev,
            UiEvent::OpenRequested {
                urls: vec![],
                files: vec![],
            }
        );
    }
}
