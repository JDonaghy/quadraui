//! Shared primitive types used across widgets: colours, icons, styled text,
//! widget identifiers, modifier flags, and tree paths.
//!
//! Design invariants (from `docs/UI_CRATE_DESIGN.md` §10, plugin-driven UI):
//! - Every type is owned (no `&'static` or borrowed data in public API).
//! - Every type is `Serialize + Deserialize` so Lua plugins can produce them
//!   via JSON → Rust struct conversion.
//! - No Rust closures cross the Rust/plugin boundary; events are plain data.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use std::sync::{OnceLock, RwLock};

/// Parse the two ASCII hex digits at byte offset `i..i+2` of `s` as a
/// `u8`. Shared by [`Color::from_hex`] and [`Color::try_from_hex_over`] so
/// neither repeats the same `from_str_radix` call four times. Callers must
/// already have verified `s` is all ASCII hex digits of sufficient length —
/// this only parses, it doesn't re-validate.
fn hex_byte(s: &str, i: usize) -> Option<u8> {
    u8::from_str_radix(&s[i..i + 2], 16).ok()
}

/// RGBA colour, 0-255 each channel.
///
/// Matches the shape of `vimcode::Color` conceptually. Adapter code in apps
/// (e.g. vimcode) maps app-specific colour types to this.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Parse `"#rrggbb"` or `"#rrggbbaa"`. Returns `None` on malformed input.
    pub fn from_hex(s: &str) -> Option<Self> {
        let s = s.strip_prefix('#')?;
        // Every byte must be an ASCII hex digit before we index into `s` by
        // byte offset below — this also guarantees `s` is all-ASCII, so
        // `s.len()` (bytes) matches char count and every `&s[i..j]` slice
        // below lands on a char boundary. A non-ASCII (or otherwise
        // non-hex) input like "#\u{20ac}abc" is rejected here instead of
        // panicking on the slice.
        if !s.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let (r, g, b, a) = match s.len() {
            6 => (hex_byte(s, 0)?, hex_byte(s, 2)?, hex_byte(s, 4)?, 255),
            8 => (
                hex_byte(s, 0)?,
                hex_byte(s, 2)?,
                hex_byte(s, 4)?,
                hex_byte(s, 6)?,
            ),
            _ => return None,
        };
        Some(Self { r, g, b, a })
    }

    /// Parse `"#rrggbbaa"` and alpha-composite it over `bg`, discarding the
    /// alpha channel in the result (`a` is always `255`). Falls back to
    /// [`Self::from_hex`] — including its 6-digit-only, no-alpha shape —
    /// when `s` carries no alpha channel, so this is a strict superset of
    /// `from_hex` for callers that always have a background to composite
    /// against. Returns `None` on malformed input, same rules as
    /// `from_hex`.
    ///
    /// Lifted from vimcode's `render::Color::try_from_hex_over`,
    /// where it exists because VS Code theme JSON commonly expresses
    /// translucent overlay colours (`editor.lineHighlightBackground`,
    /// diff backgrounds, bracket-match highlights) as `#rrggbbaa` meant
    /// to be composited over the editor background — a rasteriser that
    /// just took the raw (translucent) colour at face value would ignore
    /// the intended blend.
    pub fn try_from_hex_over(s: &str, bg: Self) -> Option<Self> {
        let stripped = s.strip_prefix('#')?;
        if stripped.len() != 8 {
            return Self::from_hex(s);
        }
        // Same ASCII-hex-digit guard as `from_hex`, for the same reason:
        // guarantees byte offsets below land on char boundaries.
        if !stripped.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let r = hex_byte(stripped, 0)?;
        let g = hex_byte(stripped, 2)?;
        let b = hex_byte(stripped, 4)?;
        let a = hex_byte(stripped, 6)?;
        let alpha = a as f64 / 255.0;
        // `blend`'s `self` is the base (weight `1 - alpha`) and `over` is
        // the overlay (weight `alpha`), so composite the parsed colour
        // over `bg` as `bg.blend(fg, alpha)` — `blend` already forces
        // `a: 255`, matching this method's "alpha channel is discarded"
        // contract.
        Some(bg.blend(Self::rgb(r, g, b), alpha))
    }

    /// Linearly interpolate each channel toward white by `amount`
    /// (clamped to `[0.0, 1.0]`). Used by primitives that derive a
    /// hover/highlight tint from a base background colour.
    ///
    /// Goes through [`Self::blend`], so every channel is rounded to the
    /// nearest byte by the one rounding rule `darken` and `blend` share.
    /// The caller's own alpha is preserved (`blend` forces `a: 255`).
    pub fn lighten(self, amount: f64) -> Self {
        Self {
            a: self.a,
            ..self.blend(Self::rgb(255, 255, 255), amount)
        }
    }

    /// Linearly interpolate each channel toward black by `amount`
    /// (clamped to `[0.0, 1.0]`). Symmetric counterpart of [`Self::lighten`],
    /// including its rounding rule and alpha handling.
    pub fn darken(self, amount: f64) -> Self {
        Self {
            a: self.a,
            ..self.blend(Self::rgb(0, 0, 0), amount)
        }
    }

    /// Return this colour with the alpha channel scaled to `alpha`
    /// (clamped to `[0.0, 1.0]`) on the `0..=255` byte scale, leaving
    /// `r`/`g`/`b` untouched.
    pub fn with_alpha(self, alpha: f64) -> Self {
        Self {
            a: (255.0 * alpha.clamp(0.0, 1.0)).round() as u8,
            ..self
        }
    }

    /// Alpha-blend `over` on top of `self` at `alpha` (clamped to
    /// `[0.0, 1.0]`), discarding both inputs' own alpha channels — the
    /// result is always fully opaque (`a: 255`).
    ///
    /// Used by rasterisers on backends whose fill/line primitives don't
    /// honour `Color::a`, as a CPU-side alpha pre-mix. Consolidates the
    /// byte-identical `win::text::blend` and
    /// `primitives::chart::native_surface_paint::blend` free functions
    pub fn blend(self, over: Self, alpha: f64) -> Self {
        let alpha = alpha.clamp(0.0, 1.0);
        let mix =
            |b: u8, o: u8| -> u8 { (b as f64 * (1.0 - alpha) + o as f64 * alpha).round() as u8 };
        Self::rgb(
            mix(self.r, over.r),
            mix(self.g, over.g),
            mix(self.b, over.b),
        )
    }

    /// Perceptual luminance (ITU-R BT.601), `0.0` (black) to `255.0`
    /// (white), ignoring alpha — enough to tell whether two colours read
    /// apart, without a colour-science dependency.
    pub fn luminance(self) -> f64 {
        0.299 * self.r as f64 + 0.587 * self.g as f64 + 0.114 * self.b as f64
    }
}

/// A contiguous run of text sharing a single style.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct StyledSpan {
    pub text: String,
    pub fg: Option<Color>,
    pub bg: Option<Color>,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    #[serde(default)]
    pub underline: bool,
}

impl StyledSpan {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            fg: None,
            bg: None,
            bold: false,
            italic: false,
            underline: false,
        }
    }

    pub fn with_fg(text: impl Into<String>, fg: Color) -> Self {
        Self {
            text: text.into(),
            fg: Some(fg),
            bg: None,
            bold: false,
            italic: false,
            underline: false,
        }
    }
}

/// A sequence of styled spans rendered inline on one line.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct StyledText {
    pub spans: Vec<StyledSpan>,
}

impl StyledText {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            spans: vec![StyledSpan::plain(text)],
        }
    }

    pub fn colored(text: impl Into<String>, fg: Color) -> Self {
        Self {
            spans: vec![StyledSpan::with_fg(text, fg)],
        }
    }

    /// Terminal display width of the concatenated span text, in cells.
    ///
    /// Sums each span's [`crate::text_util::display_width`] — CJK and
    /// wide-emoji glyphs count as 2, combining marks count as 0, so this
    /// is not the same as `chars().count()`.
    pub fn visible_width(&self) -> usize {
        self.spans
            .iter()
            .map(|s| crate::text_util::display_width(&s.text))
            .sum()
    }
}

/// Icon reference. Each app supplies both the glyph (for icon fonts) and
/// an ASCII/Unicode fallback (for TUI or when the icon font is unavailable).
///
/// Deserializes from either of two wire shapes — see the manual
/// [`Deserialize`] impl below:
/// - `{"glyph": "...", "fallback": "...", "color": ...}` — the shape this
///   type also [`Serialize`]s as.
/// - `{"codicon": "folder", "fallback": "DIR", "color": ...}` — a bundled
///   codicon name in place of a raw glyph string, resolved the same way
///   [`Icon::codicon`] resolves one in Rust. Lets a Python/JS app pass a
///   codicon icon in a descriptor dict without hand-encoding a PUA
///   codepoint.
///
/// A third source, [`Self::from_image`], carries a [`crate::ImageSource`]
/// instead of either of the above, for an icon the bundled codicon font
/// has no coverage for. Both wire shapes above also accept an optional
/// `image` key (the same [`crate::ImageSource`] wire form, e.g.
/// `{"Bytes": [...]}` / `{"Path": "..."}`) carrying [`Self::image`]; a
/// Python/JS caller sets it directly in the descriptor dict the same way
/// [`Self::from_image`] sets it in Rust.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Icon {
    /// Nerd Font / icon-font glyph string. Equal to [`Self::fallback`]
    /// for an [`Self::from_image`]-built icon — see that constructor's
    /// doc for why.
    pub glyph: String,
    /// ASCII or basic-Unicode fallback used when `glyph` cannot render.
    pub fallback: String,
    /// Glyph colour. `None` paints the icon in the surrounding row's
    /// default foreground. `Some` paints both the Nerd Font glyph and
    /// its ASCII fallback in this colour — honoured by tree renderers
    /// (see [`crate::TreeStyle::chevron_expanded`]). The TUI chrome-glyph
    /// override registries
    /// ([`crate::primitives::context_menu::ContextMenuGlyphs`],
    /// [`crate::primitives::data_table::DataTableGlyphs`],
    /// [`crate::primitives::tab_bar::TabBarGlyphs`]) resolve an `Icon`
    /// via [`Self::resolve`] but do not paint `color`: their glyph cells
    /// always use the surrounding theme foreground.
    /// [`crate::primitives::context_menu::ContextMenuItem::icon`] is the
    /// same: its glyph paints in the row's `label_fg` on GUI and
    /// `item_fg` on TUI, so `color` has no effect there either.
    #[serde(default)]
    pub color: Option<Color>,
    /// Decoded-image source backing this icon instead of a font glyph —
    /// set by [`Self::from_image`] in Rust, or by an `image` key in
    /// either wire shape (see the struct doc); `None` for every other
    /// constructor. A painter that honours this field (today:
    /// [`crate::primitives::button::native_surface_paint::paint`], a
    /// [`crate::primitives::button::ButtonSpec`]-backed
    /// [`crate::Button`]/[`crate::primitives::toolbar::ToolbarButton::Action`])
    /// draws through [`crate::PaintSurface::surface_draw_image`] at the
    /// icon's resolved rect instead of painting [`Self::glyph`] as text.
    /// A painter that doesn't (every other `Icon` consumer today) keeps
    /// painting [`Self::glyph`]/[`Self::fallback`] as text — harmless,
    /// since [`Self::from_image`] sets `glyph == fallback`.
    ///
    /// `skip_serializing_if`: omits the `image` key entirely when `None`,
    /// so a plain icon — every existing one — still round-trips through
    /// the exact two-field/three-field JSON shape it always has; the
    /// manual [`Deserialize`] impl below reads the key back via
    /// `#[serde(default)]` when it is present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<crate::ImageSource>,
}

impl Icon {
    pub fn new(glyph: impl Into<String>, fallback: impl Into<String>) -> Self {
        Self {
            glyph: glyph.into(),
            fallback: fallback.into(),
            color: None,
            image: None,
        }
    }

    /// Attach a glyph colour. Painted by tree renderers in place of
    /// the row's default foreground; see the `color` field docs.
    pub fn with_color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

    /// Build an [`Icon`] backed by a decoded image
    /// ([`crate::ImageSource::Bytes`] / [`crate::ImageSource::Path`])
    /// instead of a font glyph — for an icon outside the bundled codicon
    /// font's coverage (see `codicon_names`'s module doc for the audited
    /// gaps: underline, a dedicated paste icon, cell-border presets,
    /// most number-format glyphs, and more that a host's own SVG/PNG/
    /// JPEG set can cover instead).
    ///
    /// `glyph` is set equal to `fallback` rather than left empty: every
    /// `Icon` consumer that hasn't been taught to check [`Self::image`]
    /// (every one except
    /// [`crate::primitives::button::native_surface_paint::paint`] today)
    /// keeps measuring/painting [`Self::glyph`] as plain text, so an
    /// un-updated call site degrades to `fallback` text instead of
    /// rendering nothing. Pick a short `fallback` (one or two
    /// characters) for the best result there, the same convention any
    /// other `Icon`'s `fallback` already follows.
    #[must_use]
    pub fn from_image(source: crate::ImageSource, fallback: impl Into<String>) -> Self {
        let fallback = fallback.into();
        Self {
            glyph: fallback.clone(),
            fallback,
            color: None,
            image: Some(source),
        }
    }

    /// Build an [`Icon`] from one of the bundled codicon set's names
    /// instead of a raw glyph string. `None` if `name` isn't below — the
    /// crate's curated subset of codicon 0.0.46's ~500-icon set (browse
    /// the full upstream set at
    /// <https://microsoft.github.io/vscode-codicons/dist/codicon.html>;
    /// extend the table in `codicon_names.rs`, where each entry's own
    /// doc explains how it is verified, to add more):
    ///
    /// `"folder"`, `"folder-opened"`, `"root-folder"`,
    /// `"root-folder-opened"`, `"new-folder"`, `"symbol-folder"`,
    /// `"file"`, `"files"`, `"new-file"`, `"file-code"`, `"file-media"`,
    /// `"file-pdf"`, `"file-submodule"`, `"file-zip"`, `"symbol-file"`,
    /// `"json"`, `"markdown"`, `"gear"`, `"settings-gear"`, `"search"`,
    /// `"trash"`, `"edit"`, `"save"`, `"git-commit"`, `"git-branch"`,
    /// `"source-control"`, `"terminal"`, `"package"`, `"extensions"`,
    /// `"account"`, `"bug"`, `"debug-alt"`, `"circle-filled"`,
    /// `"warning"`, `"error"`, `"info"`, `"pass-filled"`, `"bold"`,
    /// `"italic"`, `"filter"`, `"link"`, `"link-external"`, `"clippy"`,
    /// `"paintcan"`, `"arrow-up"`, `"arrow-down"`, `"percentage"`,
    /// `"table"`, `"graph"`, `"graph-line"`, `"pie-chart"`.
    ///
    /// `glyph` resolves to the exact PUA codepoint the bundled codicon
    /// font (`codicon.rs`'s `FONT_BYTES`) maps that name to. No backend
    /// changes are needed to paint it: every GUI backend already appends
    /// the bundled codicon font last in its text-rendering fallback
    /// chain (see `codicon.rs`'s module doc), so this glyph renders from
    /// the bundled font automatically whenever [`Self::resolve`] picks it
    /// — the same path any other app-supplied glyph already goes
    /// through. `fallback` is the ASCII/Unicode text painted instead when
    /// nerd fonts are unavailable (TUI with `set_nerd_fonts(false)`, the
    /// default).
    ///
    /// A Python/JS app reaches the same table through the `{"codicon":
    /// "folder", "fallback": "DIR"}` wire shape this type's [`Deserialize`]
    /// impl also accepts, rather than this constructor — and there, an
    /// unknown name is a decode error rather than a silent `None`, since
    /// a binding's caller has no `Option` to inspect before the result
    /// lands on a widget.
    #[must_use]
    pub fn codicon(name: &str, fallback: impl Into<String>) -> Option<Self> {
        let glyph = crate::codicon_names::codepoint(name)?;
        Some(Self {
            glyph: glyph.to_string(),
            fallback: fallback.into(),
            color: None,
            image: None,
        })
    }

    /// The Nerd Font glyph when `nerd_fonts_enabled` is set, otherwise
    /// the ASCII/Unicode fallback. Centralises the
    /// `if nerd_fonts_enabled { &self.glyph } else { &self.fallback }`
    /// choice every rasteriser otherwise repeats inline; see
    /// [`crate::Backend::nerd_fonts_enabled`].
    #[must_use]
    pub fn resolve(&self, nerd_fonts_enabled: bool) -> &str {
        if nerd_fonts_enabled {
            &self.glyph
        } else {
            &self.fallback
        }
    }
}

/// [`Icon`]'s two accepted wire shapes. `serde` tries an
/// `#[serde(untagged)]` enum's variants in declaration order, so `Codicon`
/// (the only shape with a `codicon` field) is listed first. Both shapes
/// accept an optional `image` key carrying [`Self::image`]'s wire form —
/// see [`Icon::image`]'s doc for why a `None` icon still round-trips
/// through its original two-/three-field JSON.
#[derive(Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(untagged)]
enum IconWire {
    Codicon {
        codicon: String,
        fallback: String,
        #[serde(default)]
        color: Option<Color>,
        #[serde(default)]
        image: Option<crate::ImageSource>,
    },
    Glyph {
        glyph: String,
        fallback: String,
        #[serde(default)]
        color: Option<Color>,
        #[serde(default)]
        image: Option<crate::ImageSource>,
    },
}

#[cfg(feature = "schema")]
crate::schema_as!(Icon, "Icon", IconWire);

/// Accepts both of [`Icon`]'s wire shapes — see that type's doc. `serde`
/// tries an `#[serde(untagged)]` enum's variants in declaration order and
/// commits to the first one whose required fields are all present, so
/// `Codicon` (which needs a `codicon` field absent from the other shape)
/// is listed first with no risk of swallowing a plain `{"glyph": ...}`
/// payload.
impl<'de> Deserialize<'de> for Icon {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        match IconWire::deserialize(deserializer)? {
            IconWire::Glyph {
                glyph,
                fallback,
                color,
                image,
            } => Ok(Icon {
                glyph,
                fallback,
                color,
                image,
            }),
            IconWire::Codicon {
                codicon,
                fallback,
                color,
                image,
            } => {
                let glyph = crate::codicon_names::codepoint(&codicon).ok_or_else(|| {
                    serde::de::Error::custom(format!(
                        "unknown codicon name {codicon:?} — see codicon_names::NAMES"
                    ))
                })?;
                Ok(Icon {
                    glyph: glyph.to_string(),
                    fallback,
                    color,
                    image,
                })
            }
        }
    }
}

/// Collapse a bare string into an [`Icon`] with `glyph == fallback` —
/// the common case when the glyph and plain-text fallback are the same.
impl From<&str> for Icon {
    fn from(s: &str) -> Self {
        Self::new(s, s)
    }
}

/// See [`impl From<&str> for Icon`] — same collapse, owned-`String` input.
impl From<String> for Icon {
    fn from(s: String) -> Self {
        Self::new(s.clone(), s)
    }
}

/// Process-global string interner backing [`WidgetId`].
///
/// A widget's label is looked up once per distinct string and then shared:
/// every `WidgetId::new("same-label")` call after the first returns a
/// `Copy` handle into this table instead of allocating again. Interned
/// strings are leaked (never freed) for the process lifetime, which is the
/// standard trade-off for this pattern — apps generate widget IDs from a
/// bounded set of labels (one per widget, maybe with a handful of runtime
/// suffixes), not an unbounded one per frame.
struct WidgetIdTable {
    strings: Vec<&'static str>,
    index: HashMap<&'static str, u32>,
}

impl WidgetIdTable {
    fn new() -> Self {
        Self {
            strings: Vec::new(),
            index: HashMap::new(),
        }
    }
}

impl Default for WidgetIdTable {
    fn default() -> Self {
        Self::new()
    }
}

fn widget_id_table() -> &'static RwLock<WidgetIdTable> {
    static TABLE: OnceLock<RwLock<WidgetIdTable>> = OnceLock::new();
    TABLE.get_or_init(|| RwLock::new(WidgetIdTable::new()))
}

fn intern_widget_id(label: impl Into<String>) -> u32 {
    let label = label.into();
    {
        let table = widget_id_table()
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(&idx) = table.index.get(label.as_str()) {
            return idx;
        }
    }
    let mut table = widget_id_table()
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    // Re-check: another thread may have interned the same label while we
    // were waiting for the write lock.
    if let Some(&idx) = table.index.get(label.as_str()) {
        return idx;
    }
    let leaked: &'static str = Box::leak(label.into_boxed_str());
    let idx = table.strings.len() as u32;
    table.strings.push(leaked);
    table.index.insert(leaked, idx);
    idx
}

fn resolve_widget_id(idx: u32) -> &'static str {
    widget_id_table()
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .strings[idx as usize]
}

/// Stable identifier for a widget across frames.
///
/// `Copy` and cheap to pass around: the label lives once in a process-global
/// interning table (see [`WidgetIdTable`]) and a `WidgetId` is just an index
/// into it. Construct one from any string — `WidgetId::new("my-id")` or
/// `"my-id".into()` — and read the label back with [`WidgetId::as_str`].
/// Apps should namespace labels (e.g. `"plugin:my-ext:main-form"`) to avoid
/// collisions with core widget IDs.
///
/// Serializes and deserializes as its plain string label — the wire form is
/// unchanged by interning, so JSON/plugin boundaries that produce or consume
/// a `WidgetId` keep working unmodified.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct WidgetId(u32);

impl WidgetId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(intern_widget_id(id.into()))
    }

    /// The label this handle was interned from.
    pub fn as_str(&self) -> &'static str {
        resolve_widget_id(self.0)
    }
}

impl fmt::Debug for WidgetId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("WidgetId").field(&self.as_str()).finish()
    }
}

impl fmt::Display for WidgetId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Serialize for WidgetId {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

#[cfg(feature = "schema")]
crate::schema_as!(WidgetId, "WidgetId", String);

impl<'de> Deserialize<'de> for WidgetId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        String::deserialize(deserializer).map(WidgetId::new)
    }
}

impl From<&str> for WidgetId {
    fn from(s: &str) -> Self {
        Self::new(s)
    }
}

impl From<String> for WidgetId {
    fn from(s: String) -> Self {
        Self::new(s)
    }
}

impl From<&String> for WidgetId {
    fn from(s: &String) -> Self {
        Self::new(s.as_str())
    }
}

/// Keyboard modifier state carried alongside input events.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Modifiers {
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub cmd: bool,
}

/// Path to a row in a tree-structured widget.
///
/// `vec![]` is the root; `vec![3, 1]` is the second child of the fourth
/// top-level row. Indices are `u16` to fit comfortably in small fixed-size
/// arrays while still accommodating trees with thousands of siblings.
pub type TreePath = Vec<u16>;

/// Selection behaviour for row-oriented widgets (`TreeView`, `ListView`,
/// `DataTable`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum SelectionMode {
    /// Rows cannot be selected.
    None,
    /// At most one row is selected at a time.
    #[default]
    Single,
    /// Multiple rows may be selected (shift/ctrl click).
    Multi,
}

/// How a click or keyboard-extension input should combine with the current
/// multi-selection, derived from the modifier keys held at the time.
///
/// Row-oriented widgets (`ListView`, `TreeView`, `DataTable`) stay purely
/// declarative: they do not own selection state. The backend/app layer
/// tracks the selected-index set and an "anchor" (the index of the last
/// non-extending selection), calls [`SelectionGesture::from_modifiers`] on
/// the incoming click/key `Modifiers`, then feeds both into
/// [`apply_selection_gesture`] to compute the next selection set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionGesture {
    /// Plain click / move: the new selection is just the target index.
    Replace,
    /// Ctrl (or Cmd on macOS) held: flip the target index's membership,
    /// leaving every other selected index untouched.
    Toggle,
    /// Shift held: select the contiguous range between the anchor and the
    /// target index (inclusive), replacing any prior selection.
    Range,
}

impl SelectionGesture {
    /// Derives the gesture a click or keyboard-extension input should use
    /// from its modifier state. Shift takes priority over Ctrl/Cmd when
    /// both are held: the result is always [`SelectionGesture::Range`], the
    /// same as Shift alone. This matches Shift-only and Ctrl/Cmd-only
    /// conventions on every major desktop platform; the combined
    /// Ctrl/Cmd+Shift chord has no single cross-platform convention (some
    /// apps use it for an *additive* range that preserves the existing
    /// selection, which this function does not model), so treat that case
    /// as an intentional simplification rather than a claim of parity with
    /// any specific app.
    pub fn from_modifiers(modifiers: Modifiers) -> Self {
        if modifiers.shift {
            SelectionGesture::Range
        } else if modifiers.ctrl || modifiers.cmd {
            SelectionGesture::Toggle
        } else {
            SelectionGesture::Replace
        }
    }
}

/// Computes the next multi-selection set for a row-oriented widget.
///
/// `current` is the selection before this input, `anchor` is the index the
/// current range gesture should extend from (typically the last `Replace`
/// or `Toggle` target), and `index` is the row the click/key targeted.
///
/// The result is always sorted and de-duplicated so callers can compare it
/// directly or render it without extra bookkeeping.
pub fn apply_selection_gesture(
    current: &[usize],
    anchor: usize,
    index: usize,
    gesture: SelectionGesture,
) -> Vec<usize> {
    let mut next: Vec<usize> = match gesture {
        SelectionGesture::Replace => vec![index],
        SelectionGesture::Toggle => {
            let mut set = current.to_vec();
            if let Some(pos) = set.iter().position(|&i| i == index) {
                set.remove(pos);
            } else {
                set.push(index);
            }
            set
        }
        SelectionGesture::Range => {
            let (lo, hi) = if anchor <= index {
                (anchor, index)
            } else {
                (index, anchor)
            };
            (lo..=hi).collect()
        }
    };
    next.sort_unstable();
    next.dedup();
    next
}

/// The multi-selection a row widget grows with Ctrl/Cmd and Shift
/// gestures: the selected index set and the anchor a Shift range extends
/// from. A widget keeps one in its `Interactive::State`; its own cursor
/// row (and whatever the app echoes back as the single selected row)
/// stays the widget's business.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SelectionCore {
    /// The index a [`SelectionGesture::Range`] grows from — the last
    /// `Replace` or `Toggle` target. `None` until the first gesture.
    pub anchor: Option<usize>,
    /// The selected set, sorted and de-duplicated. Empty until the first
    /// gesture.
    pub selected: Vec<usize>,
    /// The descriptor's painted set (`selected_indices`) as of the last
    /// [`Self::sync_painted`] — what tells a change the app made apart
    /// from the app echoing this core's own set back.
    pub painted: Vec<usize>,
}

/// What one pointer press on a row of a row-oriented widget (`DataTable`,
/// `ListView`, `TreeView`, `TreeTable`) means — resolved by
/// [`SelectionCore::press`] for every widget and every binding alike.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowPress {
    /// A primary press that selects this row alone: a plain click, or any
    /// primary click outside [`SelectionMode::Multi`].
    Select,
    /// A Ctrl/Cmd or Shift primary press in [`SelectionMode::Multi`]: the
    /// complete new selection.
    Set(Vec<usize>),
    /// A secondary (right) press: the row's context menu.
    ContextMenu,
    /// Any other button — middle, back/forward (`X1`/`X2`), or a
    /// backend-specific one — reported with that button so an app can bind
    /// "open in new tab" or history navigation to it.
    Click(crate::event::MouseButton),
}

impl SelectionCore {
    /// Adopts `painted`, the set the widget's descriptor paints, when it
    /// differs from the set the last call saw: an app that selects or
    /// clears rows itself is followed, while an app that never paints a
    /// set (or echoes this core's own set back) leaves it alone.
    pub fn sync_painted(&mut self, painted: &[usize]) {
        if self.painted != painted {
            self.painted = painted.to_vec();
            self.selected = painted.to_vec();
        }
    }

    /// Resolves a press of `button` with `mods` on row `idx`. `current` is
    /// the widget's cursor row before the press. A primary press updates
    /// the set (to `[idx]` for [`RowPress::Select`]); every other button
    /// leaves it alone.
    pub fn press(
        &mut self,
        mode: SelectionMode,
        current: Option<usize>,
        idx: usize,
        button: crate::event::MouseButton,
        mods: Modifiers,
    ) -> RowPress {
        use crate::event::MouseButton;
        match button {
            MouseButton::Left => {}
            MouseButton::Right => return RowPress::ContextMenu,
            other => return RowPress::Click(other),
        }
        let gesture = SelectionGesture::from_modifiers(mods);
        if mode == SelectionMode::Multi && gesture != SelectionGesture::Replace {
            return RowPress::Set(self.on_gesture(current, idx, gesture));
        }
        self.on_gesture(current, idx, SelectionGesture::Replace);
        RowPress::Select
    }

    /// Shift+Up/Down with no cursor of the widget's own to move: grows the
    /// range from the anchor by `delta` rows past its moving end — the end
    /// of the set opposite the anchor, or `current` before any range —
    /// clamped to `total` rows, and returns the complete new set.
    pub fn extend_by(&mut self, current: Option<usize>, delta: isize, total: usize) -> Vec<usize> {
        let end = match (self.anchor, self.selected.first(), self.selected.last()) {
            (Some(anchor), Some(&lo), Some(&hi)) => {
                if lo == anchor {
                    hi
                } else {
                    lo
                }
            }
            _ => current.unwrap_or(0),
        };
        let target = end
            .saturating_add_signed(delta)
            .min(total.saturating_sub(1));
        self.on_gesture(current, target, SelectionGesture::Range)
    }

    /// The keyboard multi-select chords of a focused row widget in
    /// [`SelectionMode::Multi`]: Ctrl/Cmd+A selects all `total` rows, and
    /// Ctrl+Space or Insert toggles the `cursor` row. Returns the complete
    /// new set, or `None` for any other key, outside `Multi`, or with no
    /// row to act on. Plain Space is deliberately not a toggle: apps bind
    /// it to activation or preview, and type-ahead text can contain it.
    pub fn key(
        &mut self,
        mode: SelectionMode,
        key: &crate::event::Key,
        mods: Modifiers,
        cursor: Option<usize>,
        total: usize,
    ) -> Option<Vec<usize>> {
        use crate::event::{Key, NamedKey};
        if mode != SelectionMode::Multi || total == 0 {
            return None;
        }
        match key {
            Key::Char('a' | 'A') if mods.ctrl || mods.cmd => {
                self.selected = (0..total).collect();
                self.anchor = Some(total - 1);
                Some(self.selected.clone())
            }
            Key::Char(' ') if mods.ctrl => {
                Some(self.on_gesture(cursor, cursor?, SelectionGesture::Toggle))
            }
            Key::Named(NamedKey::Insert) => {
                Some(self.on_gesture(cursor, cursor?, SelectionGesture::Toggle))
            }
            _ => None,
        }
    }

    /// Apply `gesture` targeting row `index` and return the new selection
    /// set. `current` is the widget's cursor row before the gesture: it
    /// seeds the set and the anchor when no gesture has grown them yet, so
    /// the first Ctrl/Cmd or Shift click keeps the row already selected.
    pub fn on_gesture(
        &mut self,
        current: Option<usize>,
        index: usize,
        gesture: SelectionGesture,
    ) -> Vec<usize> {
        let seed: Vec<usize> = if self.selected.is_empty() {
            current.into_iter().collect()
        } else {
            self.selected.clone()
        };
        match gesture {
            SelectionGesture::Replace => {
                self.anchor = Some(index);
                self.selected = vec![index];
            }
            SelectionGesture::Toggle => {
                self.selected = apply_selection_gesture(&seed, index, index, gesture);
                self.anchor = Some(index);
            }
            SelectionGesture::Range => {
                let anchor = *self.anchor.get_or_insert(current.unwrap_or(index));
                self.selected = apply_selection_gesture(&seed, anchor, index, gesture);
            }
        }
        self.selected.clone()
    }
}

/// Optional visual decoration applied to a row beyond its text colour.
///
/// Backends map each variant to an appropriate visual treatment. For row
/// widgets like `TreeView`, `Header` typically gets a distinct background
/// (section-header styling); `Muted` dims the foreground; `Error` /
/// `Warning` override the foreground with theme error/warning colours;
/// `Modified` implies italic but otherwise normal colouring.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Decoration {
    /// Rendered with default foreground and background.
    #[default]
    Normal,
    /// Section-header styling: distinct (typically darker or accent) background,
    /// often with bold text. Use for rows that group others rather than
    /// represent a leaf entity. Row tree-hierarchy status (`is_expanded`
    /// Some vs. None) is orthogonal: not all branches are headers, and a
    /// leaf row can be a header.
    Header,
    /// Dimmed (e.g. gitignored file, stale git log entry).
    Muted,
    /// Red / error-toned (e.g. lint error, merge conflict).
    Error,
    /// Amber / warning-toned (e.g. unsaved changes badge).
    Warning,
    /// Italicised, typically unchanged foreground colour.
    Modified,
}

/// Right-aligned status indicator on a row: short text plus optional
/// foreground/background colouring. Used by `TreeView` / `ListView` /
/// `DataTable` for git-status letters, item counts, conflict markers, etc.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Badge {
    pub text: String,
    pub fg: Option<Color>,
    pub bg: Option<Color>,
}

impl Badge {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            fg: None,
            bg: None,
        }
    }

    pub fn colored(text: impl Into<String>, fg: Color) -> Self {
        Self {
            text: text.into(),
            fg: Some(fg),
            bg: None,
        }
    }
}

/// Visual style configuration for a `TreeView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct TreeStyle {
    /// Cells / pixels per visual indent level.
    pub indent: u16,
    /// Draw expand/collapse chevrons on branches.
    pub show_chevrons: bool,
    /// Chevron drawn for an expanded branch. Painted verbatim on TUI.
    /// On GTK / macOS / Win-GUI, the *default* value (`"▾"`) is instead
    /// painted as a sharper codicon glyph
    /// (`crate::codicon::CHEVRON_DOWN`); any non-default override an
    /// app sets here is still honoured and painted verbatim on every
    /// backend, GUI included.
    pub chevron_expanded: String,
    /// Chevron drawn for a collapsed branch. Painted verbatim on TUI.
    /// On GTK / macOS / Win-GUI, the *default* value (`"▸"`) is instead
    /// painted as a sharper codicon glyph
    /// (`crate::codicon::CHEVRON_RIGHT`); any non-default override an
    /// app sets here is still honoured and painted verbatim on every
    /// backend, GUI included.
    pub chevron_collapsed: String,
    /// Host override for non-header row height, in the backend's native
    /// unit (pixels for GTK / macOS / Win-GUI). `Some(22)` by default,
    /// matching VS Code's tree row pitch, independent of editor font size.
    /// Header rows (`Decoration::Header`) are unaffected; they stay pitched
    /// off `line_height`. Set to `None` to derive the pitch from
    /// `line_height` instead (`line_height * 1.4` for leaves and
    /// branches).
    ///
    /// **TUI ignores this field** — a cell grid has no literal pixels, so
    /// rows there stay a fixed 1 cell regardless of this override.
    ///
    /// Integral because both GUI rasterisers `.round()` the row pitch
    /// to whole native units before painting.
    ///
    /// Both `gtk_tree_layout` / `mac_tree_layout` (hit-test) and
    /// `TreeView`'s paint (paint) read this same field, so paint and hit-test
    /// stay in sync by construction.
    #[serde(default = "TreeStyle::default_row_height")]
    pub row_height: Option<u16>,
    /// Reserve a 1-cell/pixel margin on every edge of the tree's viewport
    /// for a decorative frame, mirroring [`crate::primitives::list::ListView::bordered`].
    ///
    /// `TreeView::layout` insets `visible_rows`/`hit_regions` by this
    /// margin when set, so row 0's content never shares a cell with
    /// whatever chrome a host paints around the widget — most notably
    /// the generic focus-ring convention (`crate::tui::draw_focus_ring`
    /// and its GTK/macOS/Win counterparts), which overlays the widget's
    /// full tab-stop rect and would otherwise overwrite the tree's own
    /// first row and outer columns. Set this when the tree can receive
    /// that ring.
    ///
    /// **Currently only the TUI rasteriser (`TreeView::paint_cells`)
    /// paints the reserved margin as a border** — same opt-in-per-backend
    /// precedent as `row_height` above. GTK/macOS/Win rasterisers don't
    /// yet draw a frame in the reserved space; setting this on those
    /// backends only shrinks the content area.
    #[serde(default)]
    pub bordered: bool,
    /// Treat an unmodified `j` / `k` as Down / Up in the tree's own key
    /// handling. Off by default, so those letters reach type-to-jump
    /// like every other printable key.
    #[serde(default)]
    pub vim_keys: bool,
    /// Paint a vertical scrollbar when the rows overflow the viewport. On
    /// by default. Off, a cell grid gives every column to the rows instead
    /// of taking the rightmost one for the track, and a pixel backend
    /// paints no overlay scrollbar.
    #[serde(default = "TreeStyle::default_show_scrollbar")]
    pub show_scrollbar: bool,
}

impl TreeStyle {
    fn default_row_height() -> Option<u16> {
        Some(22)
    }

    fn default_show_scrollbar() -> bool {
        true
    }
}

impl Default for TreeStyle {
    fn default() -> Self {
        Self {
            indent: 2,
            show_chevrons: true,
            chevron_expanded: "▾".into(),
            chevron_collapsed: "▸".into(),
            row_height: Self::default_row_height(),
            bordered: false,
            vim_keys: false,
            show_scrollbar: Self::default_show_scrollbar(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_alpha_scales_a_leaves_rgb_untouched() {
        let c = Color::rgb(10, 20, 30).with_alpha(0.5);
        assert_eq!((c.r, c.g, c.b, c.a), (10, 20, 30, 128));
    }

    #[test]
    fn with_alpha_clamps_out_of_range_input() {
        assert_eq!(Color::rgb(1, 2, 3).with_alpha(-1.0).a, 0);
        assert_eq!(Color::rgb(1, 2, 3).with_alpha(2.0).a, 255);
    }

    #[test]
    fn blend_zero_alpha_is_base_one_alpha_is_over() {
        let base = Color::rgb(0, 0, 0);
        let over = Color::rgb(200, 100, 50);
        assert_eq!(base.blend(over, 0.0), Color::rgb(0, 0, 0));
        assert_eq!(base.blend(over, 1.0), Color::rgb(200, 100, 50));
    }

    #[test]
    fn blend_midpoint_averages_channels_and_is_opaque() {
        let base = Color::rgba(0, 0, 0, 10);
        let over = Color::rgba(200, 100, 50, 20);
        let mixed = base.blend(over, 0.5);
        assert_eq!((mixed.r, mixed.g, mixed.b, mixed.a), (100, 50, 25, 255));
    }

    /// `darken(0.5)` of 255 rounds to 128 (`255 * 0.5 = 127.5`), the same
    /// value `blend` toward black at 0.5 produces: both round half away
    /// from zero, so neither truncates the midpoint down to 127.
    #[test]
    fn darken_half_matches_blend_toward_black_rounding() {
        let c = Color::rgb(255, 255, 255);
        assert_eq!(c.darken(0.5), Color::rgb(0, 0, 0).blend(c, 0.5));
        assert_eq!(c.darken(0.5), Color::rgb(128, 128, 128));
    }

    /// `lighten(0.5)` of 0 rounds to 128 (`255 * 0.5 = 127.5`), matching
    /// `blend` toward white at 0.5 — the same round-half-away-from-zero
    /// rule, not a truncation down to 127.
    #[test]
    fn lighten_half_matches_blend_toward_white_rounding() {
        let c = Color::rgb(0, 0, 0);
        assert_eq!(c.lighten(0.5), c.blend(Color::rgb(255, 255, 255), 0.5));
        assert_eq!(c.lighten(0.5), Color::rgb(128, 128, 128));
    }

    /// `lighten`/`darken` preserve the caller's own alpha, even though the
    /// `blend` they delegate to always discards it to 255.
    #[test]
    fn lighten_and_darken_preserve_alpha() {
        let c = Color::rgba(10, 20, 30, 77);
        assert_eq!(c.lighten(0.5).a, 77);
        assert_eq!(c.darken(0.5).a, 77);
    }

    #[test]
    fn from_hex_parses_rgb() {
        assert_eq!(
            Color::from_hex("#ff0080"),
            Some(Color::rgb(0xff, 0x00, 0x80))
        );
    }

    #[test]
    fn from_hex_parses_rgba() {
        assert_eq!(
            Color::from_hex("#ff008040"),
            Some(Color::rgba(0xff, 0x00, 0x80, 0x40))
        );
    }

    #[test]
    fn from_hex_rejects_missing_prefix() {
        assert_eq!(Color::from_hex("ff0080"), None);
    }

    #[test]
    fn from_hex_rejects_wrong_length() {
        assert_eq!(Color::from_hex("#ff008"), None);
    }

    #[test]
    fn from_hex_rejects_non_hex_ascii() {
        assert_eq!(Color::from_hex("#zzzzzz"), None);
    }

    /// A multibyte character inside the hex digits used to make `s.len()`
    /// (byte length) satisfy the `6`/`8` length check while slicing
    /// mid-character, panicking instead of returning `None`.
    #[test]
    fn from_hex_multibyte_char_returns_none_instead_of_panicking() {
        // "\u{20ac}abc" ('€' + "abc") is 3 + 3 = 6 bytes, matching the RGB
        // length branch by byte count alone.
        assert_eq!(Color::from_hex("#\u{20ac}abc"), None);
    }

    #[test]
    fn visible_width_ascii_matches_char_count() {
        assert_eq!(StyledText::plain("hello").visible_width(), 5);
        assert_eq!(StyledText::plain("").visible_width(), 0);
    }

    /// CJK/emoji glyphs occupy two terminal cells each, so `visible_width`
    /// must account for double-width characters, not just count `chars()`.
    #[test]
    fn visible_width_cjk_counts_double_width() {
        let text = StyledText::plain("日本語");
        assert_eq!(text.visible_width(), 6);
        assert_ne!(text.visible_width(), text.spans[0].text.chars().count());
    }

    #[test]
    fn visible_width_sums_across_spans() {
        let text = StyledText {
            spans: vec![
                StyledSpan::plain("中"),
                StyledSpan::plain("a"),
                StyledSpan::plain("文"),
            ],
        };
        // "中" (2) + "a" (1) + "文" (2) = 5, vs. a char count of 3.
        assert_eq!(text.visible_width(), 5);
    }

    #[test]
    fn visible_width_combining_mark_counts_zero() {
        // "e" + U+0301 COMBINING ACUTE ACCENT renders as one visual
        // column even though it is two `char`s.
        let text = StyledText::plain("e\u{0301}");
        assert_eq!(text.visible_width(), 1);
    }

    #[test]
    fn color_from_hex_rgb() {
        let c = Color::from_hex("#1a2b3c").unwrap();
        assert_eq!(c, Color::rgb(0x1a, 0x2b, 0x3c));
    }

    #[test]
    fn color_from_hex_rgba() {
        let c = Color::from_hex("#1a2b3c80").unwrap();
        assert_eq!(c, Color::rgba(0x1a, 0x2b, 0x3c, 0x80));
    }

    #[test]
    fn color_from_hex_invalid() {
        assert!(Color::from_hex("not a hex").is_none());
        assert!(Color::from_hex("#xyz").is_none());
        assert!(Color::from_hex("#12345").is_none()); // wrong length
    }

    #[test]
    fn try_from_hex_over_blends_alpha_against_background() {
        let bg = Color::rgb(0, 0, 0);
        // Full alpha (`ff`) over black should equal the opaque colour.
        let c = Color::try_from_hex_over("#ff008040", bg).unwrap();
        // alpha byte 0x40 = 64/255 ≈ 0.251
        let alpha = 0x40 as f64 / 255.0;
        let blend = |fg: u8| -> u8 { (fg as f64 * alpha).round() as u8 };
        assert_eq!(c, Color::rgba(blend(0xff), blend(0x00), blend(0x80), 255));
    }

    #[test]
    fn try_from_hex_over_full_alpha_ignores_background() {
        let bg = Color::rgb(10, 20, 30);
        let c = Color::try_from_hex_over("#ff0080ff", bg).unwrap();
        assert_eq!(c, Color::rgba(0xff, 0x00, 0x80, 255));
    }

    #[test]
    fn try_from_hex_over_zero_alpha_equals_background() {
        let bg = Color::rgb(10, 20, 30);
        let c = Color::try_from_hex_over("#ff008000", bg).unwrap();
        assert_eq!(c, Color::rgba(10, 20, 30, 255));
    }

    #[test]
    fn try_from_hex_over_falls_back_to_from_hex_without_alpha() {
        let bg = Color::rgb(10, 20, 30);
        assert_eq!(
            Color::try_from_hex_over("#1a2b3c", bg),
            Color::from_hex("#1a2b3c")
        );
    }

    #[test]
    fn try_from_hex_over_rejects_malformed_input() {
        let bg = Color::rgb(0, 0, 0);
        assert_eq!(Color::try_from_hex_over("not a hex", bg), None);
        assert_eq!(Color::try_from_hex_over("#zzzzzzzz", bg), None);
        assert_eq!(Color::try_from_hex_over("#12345", bg), None);
    }

    #[test]
    fn widget_id_roundtrip() {
        let id = WidgetId::new("sc-tree");
        assert_eq!(id.as_str(), "sc-tree");
        let id2: WidgetId = "sc-tree".into();
        assert_eq!(id, id2);
    }

    #[test]
    fn widget_id_is_copy_not_just_clone() {
        // `WidgetId` derives `Copy`; this compiles only because passing
        // `id` by value to the first `as_str()` call doesn't move it out
        // from under the second.
        let id = WidgetId::new("copy-check");
        assert_eq!(id.as_str(), "copy-check");
        assert_eq!(id.as_str(), "copy-check");
    }

    #[test]
    fn widget_id_serializes_as_plain_string() {
        let id = WidgetId::new("wire-format-check");
        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(json, "\"wire-format-check\"");
        let back: WidgetId = serde_json::from_str(&json).unwrap();
        assert_eq!(back, id);
    }

    #[test]
    fn widget_id_interns_equal_labels_to_equal_handles() {
        // Two handles built from the same label are `==` and share the
        // same resolved label, whether or not they came from the same
        // `intern_widget_id` call — the interning table is process-global.
        let a = WidgetId::new("shared-label");
        let b = WidgetId::new("shared-label".to_string());
        assert_eq!(a, b);
        assert_eq!(a.as_str(), b.as_str());
    }

    #[test]
    fn widget_id_from_borrowed_string_matches_from_str() {
        // `&String` (an owned id borrowed through a closure/field access,
        // not a literal) resolves to the same handle as `&str`/`String` —
        // needed so an `impl Into<WidgetId>` parameter stays a drop-in
        // replacement for a pre-existing `&str` one.
        let owned = String::from("borrowed-label");
        let from_ref: WidgetId = (&owned).into();
        let from_str: WidgetId = "borrowed-label".into();
        assert_eq!(from_ref, from_str);
    }

    #[test]
    fn styled_text_visible_width() {
        let text = StyledText {
            spans: vec![
                StyledSpan::plain("hello "),
                StyledSpan::with_fg("world", Color::rgb(255, 0, 0)),
            ],
        };
        assert_eq!(text.visible_width(), 11);
    }

    #[test]
    fn selection_gesture_from_modifiers_prefers_shift_over_ctrl() {
        let mut m = Modifiers::default();
        assert_eq!(
            SelectionGesture::from_modifiers(m),
            SelectionGesture::Replace
        );
        m.ctrl = true;
        assert_eq!(
            SelectionGesture::from_modifiers(m),
            SelectionGesture::Toggle
        );
        m.shift = true;
        assert_eq!(SelectionGesture::from_modifiers(m), SelectionGesture::Range);
        let cmd_only = Modifiers {
            cmd: true,
            ..Default::default()
        };
        assert_eq!(
            SelectionGesture::from_modifiers(cmd_only),
            SelectionGesture::Toggle
        );
    }

    #[test]
    fn selection_core_first_toggle_keeps_the_cursor_row_and_range_extends_from_it() {
        let mut core = SelectionCore::default();
        assert_eq!(
            core.on_gesture(Some(2), 4, SelectionGesture::Toggle),
            vec![2, 4]
        );
        assert_eq!(core.anchor, Some(4));
        assert_eq!(
            core.on_gesture(Some(4), 6, SelectionGesture::Range),
            vec![4, 5, 6]
        );
        assert_eq!(
            core.on_gesture(Some(6), 1, SelectionGesture::Replace),
            vec![1]
        );
        assert_eq!(core.anchor, Some(1));
    }

    #[test]
    fn selection_core_first_range_anchors_at_the_cursor_row() {
        let mut core = SelectionCore::default();
        assert_eq!(
            core.on_gesture(Some(3), 1, SelectionGesture::Range),
            vec![1, 2, 3]
        );
        assert_eq!(core.anchor, Some(3));
    }

    #[test]
    fn selection_core_press_resolves_each_button() {
        use crate::event::MouseButton;
        let ctrl = Modifiers {
            ctrl: true,
            ..Default::default()
        };
        let mut core = SelectionCore::default();
        let multi = SelectionMode::Multi;
        assert_eq!(
            core.press(multi, None, 1, MouseButton::Left, Modifiers::default()),
            RowPress::Select
        );
        assert_eq!(
            core.press(multi, Some(1), 3, MouseButton::Left, ctrl),
            RowPress::Set(vec![1, 3])
        );
        assert_eq!(
            core.press(multi, Some(1), 2, MouseButton::Right, ctrl),
            RowPress::ContextMenu
        );
        assert_eq!(
            core.press(multi, Some(1), 2, MouseButton::Middle, ctrl),
            RowPress::Click(MouseButton::Middle)
        );
        assert_eq!(
            core.selected,
            vec![1, 3],
            "only a left press changes the set"
        );
        assert_eq!(
            core.press(SelectionMode::Single, Some(1), 2, MouseButton::Left, ctrl),
            RowPress::Select
        );
    }

    #[test]
    fn selection_core_follows_a_set_the_app_changes() {
        let mut core = SelectionCore::default();
        core.sync_painted(&[]);
        core.on_gesture(None, 2, SelectionGesture::Replace);
        core.sync_painted(&[]);
        assert_eq!(
            core.selected,
            vec![2],
            "an unchanged empty paint keeps the set"
        );
        core.sync_painted(&[4, 5]);
        assert_eq!(core.selected, vec![4, 5]);
        core.sync_painted(&[]);
        assert!(
            core.selected.is_empty(),
            "an app clearing its set clears it"
        );
    }

    #[test]
    fn selection_core_keys_and_extension() {
        use crate::event::{Key, NamedKey};
        let ctrl = Modifiers {
            ctrl: true,
            ..Default::default()
        };
        let multi = SelectionMode::Multi;
        let mut core = SelectionCore::default();
        assert_eq!(
            core.key(multi, &Key::Char('a'), ctrl, Some(0), 3),
            Some(vec![0, 1, 2])
        );
        assert_eq!(
            core.key(multi, &Key::Char(' '), ctrl, Some(1), 3),
            Some(vec![0, 2])
        );
        assert_eq!(
            core.key(
                multi,
                &Key::Named(NamedKey::Insert),
                Modifiers::default(),
                Some(1),
                3
            ),
            Some(vec![0, 1, 2])
        );
        assert_eq!(
            core.key(multi, &Key::Char(' '), Modifiers::default(), Some(1), 3),
            None
        );
        assert_eq!(
            core.key(SelectionMode::Single, &Key::Char('a'), ctrl, Some(0), 3),
            None
        );

        let mut core = SelectionCore::default();
        core.on_gesture(None, 1, SelectionGesture::Replace);
        assert_eq!(core.extend_by(Some(1), 1, 4), vec![1, 2]);
        assert_eq!(core.extend_by(Some(1), 1, 4), vec![1, 2, 3]);
        assert_eq!(
            core.extend_by(Some(1), 1, 4),
            vec![1, 2, 3],
            "clamped to the last row"
        );
        assert_eq!(core.extend_by(Some(1), -1, 4), vec![1, 2]);
    }

    #[test]
    fn apply_selection_gesture_replace_ignores_current_selection() {
        let next = apply_selection_gesture(&[1, 2, 3], 1, 5, SelectionGesture::Replace);
        assert_eq!(next, vec![5]);
    }

    #[test]
    fn apply_selection_gesture_toggle_adds_and_removes() {
        let added = apply_selection_gesture(&[1, 3], 1, 2, SelectionGesture::Toggle);
        assert_eq!(added, vec![1, 2, 3]);

        let removed = apply_selection_gesture(&[1, 2, 3], 1, 2, SelectionGesture::Toggle);
        assert_eq!(removed, vec![1, 3]);
    }

    #[test]
    fn apply_selection_gesture_range_spans_anchor_to_index_inclusive() {
        let forward = apply_selection_gesture(&[], 2, 5, SelectionGesture::Range);
        assert_eq!(forward, vec![2, 3, 4, 5]);

        let backward = apply_selection_gesture(&[9], 5, 2, SelectionGesture::Range);
        assert_eq!(backward, vec![2, 3, 4, 5]);
    }

    #[test]
    fn apply_selection_gesture_result_is_sorted_and_deduped() {
        let next = apply_selection_gesture(&[5, 5, 1], 1, 1, SelectionGesture::Toggle);
        // Toggling an index already present (even if duplicated in input)
        // removes every occurrence and leaves the rest sorted.
        assert_eq!(next, vec![5]);
    }

    #[test]
    fn icon_codicon_resolves_a_known_name_to_its_bundled_glyph() {
        let icon = Icon::codicon("folder", "DIR").expect("\"folder\" is a known codicon name");
        assert_eq!(icon.glyph, "\u{ea83}");
        assert_eq!(icon.fallback, "DIR");
        assert_eq!(icon.color, None);
        // The resolved glyph goes through the same two-sided path as any
        // other app-supplied `Icon` — nerd-fonts-on paints the glyph,
        // nerd-fonts-off paints the caller's own fallback text.
        assert_eq!(icon.resolve(true), "\u{ea83}");
        assert_eq!(icon.resolve(false), "DIR");
    }

    #[test]
    fn icon_codicon_rejects_an_unknown_name() {
        assert_eq!(Icon::codicon("not-a-real-codicon-name", "?"), None);
    }

    /// The wire shape a Python/JS app sends: `{"codicon": "...", ...}`
    /// in place of a raw `glyph` string. This is the shape
    /// `quadraui-py`/`quadraui-node` descriptor decoding exercises
    /// (both crates deserialize `Icon` through this same `Deserialize`
    /// impl, not a copy of it).
    #[test]
    fn icon_deserializes_the_codicon_wire_shape() {
        let icon: Icon =
            serde_json::from_str(r#"{"codicon": "folder", "fallback": "DIR", "color": null}"#)
                .expect("codicon wire shape should deserialize");
        assert_eq!(icon, Icon::codicon("folder", "DIR").unwrap());
    }

    /// The `color` field is optional on the codicon wire shape too, the
    /// same as on the plain `glyph` shape.
    #[test]
    fn icon_deserializes_the_codicon_wire_shape_without_color() {
        let icon: Icon = serde_json::from_str(r#"{"codicon": "folder", "fallback": "DIR"}"#)
            .expect("codicon wire shape without color should deserialize");
        assert_eq!(icon, Icon::codicon("folder", "DIR").unwrap());
    }

    /// The pre-existing `{"glyph": ..., "fallback": ...}` wire shape still
    /// deserializes unchanged — the codicon shape is additive, not a
    /// replacement.
    #[test]
    fn icon_deserializes_the_glyph_wire_shape_unchanged() {
        let icon: Icon = serde_json::from_str(r#"{"glyph": "", "fallback": "R"}"#)
            .expect("glyph wire shape should deserialize");
        assert_eq!(icon, Icon::new("\u{f021}", "R"));
    }

    /// An unknown codicon name is a deserialize error, not a silently
    /// icon-less `Icon` — unlike [`Icon::codicon`]'s `Option`-returning
    /// Rust API, the wire path has nowhere to hide a `None` result inside
    /// `Icon` itself, so it surfaces as a decode failure a binding can
    /// turn into a raised `InvalidDescriptorError`/`TypeError`.
    #[test]
    fn icon_deserialize_rejects_an_unknown_codicon_name() {
        let result: Result<Icon, _> =
            serde_json::from_str(r#"{"codicon": "not-a-real-codicon-name", "fallback": "?"}"#);
        assert!(result.is_err());
    }

    /// `Icon`'s `Serialize` output is unaffected by the new `Deserialize`
    /// shim — it always emits the `glyph` shape, round-tripping through
    /// both.
    #[test]
    fn icon_round_trips_through_serialize_and_deserialize() {
        let icon = Icon::codicon("markdown", "MD")
            .unwrap()
            .with_color(Color::rgb(1, 2, 3));
        let json = serde_json::to_string(&icon).unwrap();
        assert!(json.contains("\"glyph\""));
        assert!(!json.contains("\"codicon\""));
        let round_tripped: Icon = serde_json::from_str(&json).unwrap();
        assert_eq!(round_tripped, icon);
    }

    /// [`Icon::from_image`] sets `glyph == fallback` — see that
    /// constructor's doc — so an un-updated painter that still reads
    /// [`Icon::resolve`]/[`Icon::glyph`] as plain text degrades to the
    /// fallback text rather than painting an empty glyph.
    #[test]
    fn from_image_sets_glyph_equal_to_fallback() {
        let source = crate::ImageSource::Path("/tmp/bold.svg".into());
        let icon = Icon::from_image(source.clone(), "B");
        assert_eq!(icon.glyph, "B");
        assert_eq!(icon.fallback, "B");
        assert_eq!(icon.image, Some(source));
        assert_eq!(icon.resolve(true), "B");
        assert_eq!(icon.resolve(false), "B");
    }

    /// A `None` `image` (every icon built before this field existed)
    /// still serializes to the exact pre-existing two-field shape — the
    /// `skip_serializing_if` on `Icon::image` keeps a plain glyph icon's
    /// wire form byte-for-byte unchanged.
    #[test]
    fn glyph_icon_wire_form_is_unchanged_by_the_image_field() {
        let icon = Icon::new("\u{eb4b}", "S");
        let json = serde_json::to_string(&icon).unwrap();
        assert!(!json.contains("\"image\""), "got {json}");
    }

    /// [`Icon::image`] round-trips through both wire shapes — `IconWire`
    /// carries an `image` key alongside `glyph`/`codicon` — so a
    /// Python/JS caller can set it directly in a descriptor dict without
    /// going through [`Icon::from_image`] in Rust.
    #[test]
    fn from_image_icon_round_trips_through_wire_json() {
        let source = crate::ImageSource::Path("/tmp/bold.svg".into());
        let icon = Icon::from_image(source, "B");
        let json = serde_json::to_string(&icon).unwrap();
        assert!(json.contains("\"image\""));
        let round_tripped: Icon = serde_json::from_str(&json).unwrap();
        assert_eq!(round_tripped, icon);
    }

    /// The exact wire payload a Python/JS binding sends for an
    /// image-backed icon — `image: {"Bytes": [...]}` alongside
    /// `glyph`/`fallback` — decodes `Icon::image` rather than silently
    /// dropping the key.
    #[test]
    fn icon_deserializes_the_image_wire_key_from_the_glyph_shape() {
        let icon: Icon = serde_json::from_str(
            r#"{"glyph": "\ueb17", "fallback": "V", "image": {"Bytes": [1, 2, 3]}}"#,
        )
        .unwrap();
        assert_eq!(icon.image, Some(crate::ImageSource::Bytes(vec![1, 2, 3])));
    }

    /// Same wire key, on the `codicon` shape instead of `glyph`.
    #[test]
    fn icon_deserializes_the_image_wire_key_from_the_codicon_shape() {
        let icon: Icon = serde_json::from_str(
            r#"{"codicon": "folder", "fallback": "DIR", "image": {"Path": "/tmp/x.png"}}"#,
        )
        .unwrap();
        assert_eq!(
            icon.image,
            Some(crate::ImageSource::Path("/tmp/x.png".into()))
        );
    }
}
