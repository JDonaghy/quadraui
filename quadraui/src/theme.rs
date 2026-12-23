//! Backend-agnostic [`Theme`] struct consumed by the per-backend rasterisers
//! in [`crate::tui`] and [`crate::gtk`].
//!
//! `Theme` is intentionally small. Apps with rich theme systems (vimcode's
//! `render::Theme` carries dozens of LSP / git / markdown colours; kubeui
//! has its own palette) build a `quadraui::Theme` at the call site by
//! picking the relevant fields out of their app-specific theme. Adding a
//! field here means every primitive rasteriser can read it; field count
//! grows as more primitives migrate from vimcode-private rasterisers into
//! `quadraui::tui` / `quadraui::gtk`.
//!
//! This is the **first** field set — driven by the StatusBar pilot.
//! Future migrations (TabBar, ListView, TreeView, …) will
//! extend the struct.
//!
//! `Theme` carries colours only, never fonts: which font a widget paints
//! in is [`crate::Primitive::font_role`]'s job (policy in
//! [`crate::font_role`]), and which family a role resolves to is
//! [`crate::Backend::set_ui_font`]/[`crate::Backend::set_editor_font`]'s.
//! Neither belongs on this struct — a font is backend/session state, not
//! a themeable colour token.

use crate::types::Color;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Minimal backend-agnostic colour palette consumed by the public
/// `quadraui::tui` / `quadraui::gtk` rasterisers.
///
/// Apps that want the rasterisers to draw with their own colours
/// build a `Theme` at the call site (vimcode does this from
/// `render::Theme`; kubeui does it from its own palette). All fields
/// are required so every rasteriser has a reasonable fallback for
/// regions a primitive doesn't fully cover (e.g. the `StatusBar`
/// background fill when no segments are present).
///
/// **Field set is incremental.** Each migrated primitive adds the
/// fields it needs. The `Default` impl keeps a coherent dark palette
/// so apps can spread `..Default::default()` after specifying the
/// fields they care about. Building a *light* theme the same way?
/// Spread `..Theme::light_default()` instead — `Default::default()`
/// is dark, so every field a light theme leaves unmapped would
/// otherwise arrive dark.
///
/// # Adding a field here is a BREAKING change — prefer a method
///
/// The paragraph above describes how in-tree callers *should* build a
/// `Theme`. `Theme` is a plain struct (not `#[non_exhaustive]`, and it
/// must stay that way — `#[non_exhaustive]` would forbid
/// struct-literal syntax downstream, breaking both consumers harder
/// than any field ever could). A new field lands as `error[E0063]:
/// missing field` in downstream builds, and unlike a rename there is
/// no `#[deprecated]` shim that can soften a field *addition*.
///
/// So, before adding a `pub` field here:
///
/// 1. Can the value be **derived from an existing field**? Then add an
///    inherent method (`fn tab_active_border_top(&self) -> Color`),
///    which is purely additive and still themeable, since the field it
///    derives from is one the app already sets.
/// 2. If it genuinely needs independent storage, it is a real breaking
///    change: one field per PR, with a `## Downstream impact` section
///    naming each consumer literal that must gain the field.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Theme {
    // ── StatusBar pilot ─────────────────────────────────────────
    /// Default surface background. Used as a fallback fill when the
    /// primitive has no opinion (e.g. an empty `StatusBar`).
    pub background: Color,
    /// Default surface foreground. Available for primitives that need
    /// a generic text colour; consumed by `TabBar` for the dirty-tab
    /// `●` glyph.
    pub foreground: Color,

    // ── TabBar pilot ────────────────────────────────────────────
    /// Tab bar row background — also reused by inactive tab rows.
    pub tab_bar_bg: Color,
    /// Active tab background.
    pub tab_active_bg: Color,
    /// Active tab text colour.
    pub tab_active_fg: Color,
    /// Inactive tab text colour. Also used for right-segment text when
    /// the segment isn't `is_active`.
    pub tab_inactive_fg: Color,
    /// Active *preview* tab text colour (italicised in TUI).
    pub tab_preview_active_fg: Color,
    /// Inactive *preview* tab text colour.
    pub tab_preview_inactive_fg: Color,
    /// Window / panel separator colour. Used by `TabBar` for the
    /// close-button `×` on inactive tabs.
    pub separator: Color,

    // ── ListView pilot ──────────────────────────────────────────
    /// Background fill for surfaces drawn with a border (e.g. a
    /// bordered `ListView` modal). Distinct from `background` because
    /// modal-style panels typically tint slightly off the editor bg.
    pub surface_bg: Color,
    /// Default text colour on `surface_bg`.
    pub surface_fg: Color,
    /// Background of the selected row in a `ListView`.
    pub selected_bg: Color,
    /// Dimmed selection background for unfocused trees / lists. Indicates
    /// the selected row without implying keyboard focus (e.g. explorer
    /// tree highlighting the file matching the active editor tab).
    pub inactive_selected_bg: Color,
    /// Border-glyph colour for bordered surfaces.
    pub border_fg: Color,
    /// Title text colour drawn over a top border (bordered `ListView`).
    pub title_fg: Color,
    /// Background of a flat (non-bordered) header strip.
    pub header_bg: Color,
    /// Foreground of a flat (non-bordered) header strip.
    ///
    /// Doubles as the **on-selection foreground**: the text colour
    /// paired with `selected_bg` for a focused row, in any primitive
    /// (`Tree`, `Form`, …). There is no separate `selected_fg` field —
    /// `theme.foreground` has no guaranteed contrast against
    /// `selected_bg`, so every primitive's focused-row paint should
    /// pair `(header_fg, selected_bg)` the same way, not
    /// `(foreground, selected_bg)`.
    pub header_fg: Color,
    /// Dim / muted foreground for less-important text (line numbers,
    /// detail columns, `Decoration::Muted`).
    pub muted_fg: Color,
    /// Error / `Decoration::Error` foreground.
    pub error_fg: Color,
    /// Warning / `Decoration::Warning` foreground.
    pub warning_fg: Color,

    // ── Palette pilot ───────────────────────────────────────────
    /// Query-input text colour in a `Palette` modal, also the TUI
    /// block-cursor fg (GUI backends paint the query cursor as a bar in
    /// `cursor` instead). Distinct from `surface_fg` — the query line is
    /// emphasised, item rows are not.
    pub query_fg: Color,
    /// Per-character highlight colour for fuzzy-match positions in
    /// `Palette` items.
    pub match_fg: Color,

    // ── Form pilot ──────────────────────────────────────────────
    /// Accent foreground used by `Form` for active-state visual cues
    /// (toggle "[x]" when on, slider filled track, button frame when
    /// focused). Typically the editor cursor / caret colour.
    pub accent_fg: Color,

    // ── Tooltip pilot ───────────────────────────────────────────
    /// Background fill for `Tooltip` popups (LSP hover, signature help,
    /// diff peek). Distinct from `surface_bg` so apps can tint hover
    /// popups differently from modal lists.
    pub hover_bg: Color,
    /// Default text colour for `Tooltip` popups.
    pub hover_fg: Color,
    /// Border-glyph / stroke colour for `Tooltip` popups.
    pub hover_border: Color,

    // ── Dialog pilot ────────────────────────────────────────────
    /// Background of the input field in a `Dialog` (e.g. the rename
    /// prompt's text entry). Distinct from `surface_bg` so the input
    /// reads as a separate sub-region.
    pub input_bg: Color,

    // ── ActivityBar / Terminal lift (B5c.5) ────────────────────────────
    /// Foreground for inactive entries in dim-out-when-not-focused
    /// chrome (activity-bar inactive icons, similar surfaces). Distinct
    /// from `muted_fg` because activity-bar icons typically use the
    /// status-bar's inactive colour, not the line-number / detail tone.
    pub inactive_fg: Color,
    /// Selection-region background. Used by the `Terminal` rasteriser
    /// to highlight selected cells. Distinct from `selected_bg` (which
    /// is the listview row highlight).
    pub selection_bg: Color,

    // ── RichTextPopup / Completions lift ───────────────────────────────
    /// Link / focus accent foreground. Used by `RichTextPopup` for the
    /// focused-popup border colour and the scrollbar thumb when the
    /// popup has keyboard focus. Typically the editor's markdown link
    /// colour.
    pub link_fg: Color,
    /// Background fill for the `Completions` popup (and similar typeahead
    /// menus). Distinct from `surface_bg` so apps can tint completion
    /// menus differently from modal lists.
    pub completion_bg: Color,
    /// Default text colour for completion items.
    pub completion_fg: Color,
    /// Border-glyph / stroke colour for completion popup chrome.
    pub completion_border: Color,
    /// Background of the selected row in a completion popup.
    pub completion_selected_bg: Color,

    // ── FindReplace lift ───────────────────────────────────────────────
    /// Accent background used for "this toggle button is on" states
    /// (e.g. case-sensitive / regex / preserve-case toggles in the
    /// find-replace overlay). Typically the editor's tab-active-accent
    /// colour. Distinct from `selected_bg` (list highlight) and
    /// `accent_fg` (text-cursor accent).
    pub accent_bg: Color,

    // ── Scrollbar lift ─────────────────────────────────────────────────
    /// Track colour for `Scrollbar`. The TUI rasteriser draws this on
    /// the entire track (typically a dim shade visible against the
    /// editor background); the GTK rasteriser uses it with a low alpha
    /// for the overlay-style track on the right/bottom of the editor.
    pub scrollbar_track: Color,
    /// Thumb colour for `Scrollbar`. Both rasterisers use this for the
    /// thumb glyph / rectangle, with backend-specific brightness
    /// modulation when the scrollbar is hovered or being dragged.
    pub scrollbar_thumb: Color,

    // ── Editor lift ─────────────────────────────────────────────
    /// Slightly tinted background of the focused editor window when
    /// multiple windows are visible. Distinct from `background` so the
    /// active pane is visually distinguishable. Vimcode's
    /// `RenderedWindow.show_active_bg` selects between this and
    /// `background`.
    pub editor_active_background: Color,
    /// Background tint of the cursor's current line when the
    /// `cursorline` setting is on. Lower priority than diff backgrounds
    /// and the DAP-stopped highlight.
    pub cursorline_bg: Color,
    /// Background highlight of the line where the DAP adapter is
    /// currently stopped. Highest priority — overrides cursorline +
    /// diff backgrounds.
    pub dap_stopped_bg: Color,
    /// Background tint applied at colorcolumn positions
    /// (`settings.colorcolumn`).
    pub colorcolumn_bg: Color,

    // Diff backgrounds (two-way `:diffthis` mode).
    pub diff_added_bg: Color,
    pub diff_removed_bg: Color,
    /// Background of a row whose content changed on both sides (as
    /// opposed to one side being wholly added or removed) — paired with
    /// [`Self::git_modified`] the same way [`Self::diff_added_bg`]/
    /// [`Self::diff_removed_bg`] pair with [`Self::git_added`]/
    /// [`Self::git_deleted`].
    pub diff_changed_bg: Color,
    /// Background of synthetic alignment-padding rows (no buffer
    /// content) inserted to keep diff panes line-aligned.
    pub diff_padding_bg: Color,

    // Gutter line numbers.
    /// Foreground of inactive line numbers in the gutter.
    pub line_number_fg: Color,
    /// Foreground of the line number on the cursor's current line.
    pub line_number_active_fg: Color,

    // Diagnostic foregrounds (drive squiggle / underline + gutter icon).
    pub diagnostic_error: Color,
    pub diagnostic_warning: Color,
    pub diagnostic_info: Color,
    pub diagnostic_hint: Color,

    // Git diff gutter markers.
    pub git_added: Color,
    pub git_modified: Color,
    pub git_deleted: Color,

    // Code-action lightbulb + spell-checker.
    /// Foreground of the code-action lightbulb gutter glyph.
    pub lightbulb: Color,
    /// Foreground of the spell-checker underline.
    pub spell_error: Color,

    // Cursor / selection / yank flash.
    /// Editor cursor base colour. TUI inverts fg/bg at the cell using
    /// this; GTK paints a rect with `cursor_normal_alpha`.
    pub cursor: Color,
    /// Alpha (0.0..1.0) applied to the GTK cursor rectangle in Normal
    /// mode. TUI ignores (no alpha on cells).
    pub cursor_normal_alpha: f32,
    /// Selection background colour. Both backends mix this with the
    /// underlying line bg (TUI via cell bg overwrite, GTK via alpha
    /// rect).
    pub selection: Color,
    /// Alpha (0.0..1.0) applied to the GTK selection rectangles.
    pub selection_alpha: f32,
    /// Background flash painted briefly after a yank.
    pub yank_highlight_bg: Color,
    /// Alpha (0.0..1.0) applied to the GTK yank-flash rectangles.
    pub yank_highlight_alpha: f32,

    // Bracket-match + indent-guides.
    /// Background highlight on the cursor's bracket and its match.
    pub bracket_match_bg: Color,
    /// Foreground of inactive indent-guide rules.
    pub indent_guide_fg: Color,
    /// Foreground of the active indent-guide column (cursor's scope).
    pub indent_guide_active_fg: Color,

    // Inline annotations + AI ghost text.
    /// Foreground of inline annotations (Lua-plugin virtual text, git
    /// blame). Muted by convention.
    pub annotation_fg: Color,
    /// Foreground of AI-completion ghost text. Muted by convention.
    pub ghost_text_fg: Color,

    // Command line (`:`, `/`, `?` prompt + message output).
    /// Background of the command line bar.
    pub command_line_bg: Color,
    /// Text colour of the command line bar.
    pub command_line_fg: Color,

    // ── Board / kanban ─────────────────────────────────────────────────
    /// Background of the selected card in a `Board`.
    pub board_selected_card_bg: Color,
    /// Background of the focused column header in a `Board`.
    pub board_col_header_bg: Color,
    /// `BadgeStatus::Running` colour (typically accent yellow / orange).
    pub badge_running: Color,
    /// `BadgeStatus::Passed` colour (green).
    pub badge_passed: Color,
    /// `BadgeStatus::Warning` colour (warning orange).
    pub badge_warning: Color,
    /// `BadgeStatus::Blocked` colour (red).
    pub badge_blocked: Color,
    /// Background of the `BoardCard::hint` callout strip at the bottom of a card.
    pub card_hint_bg: Color,
    /// Text colour of the `BoardCard::hint` callout.
    pub card_hint_fg: Color,
}

/// The six-colour categorical palette returned by
/// [`Theme::chart_series`] — the single in-crate definition used by
/// the chart backends.
///
/// `pub(crate)` so the backend rasteriser tests can name it as a
/// constant (a `const` can't call the accessor method); everything
/// that *paints* goes through [`Theme::chart_series`].
pub(crate) const CHART_SERIES: [Color; 6] = [
    Color::rgb(80, 160, 255),
    Color::rgb(255, 120, 80),
    Color::rgb(80, 220, 120),
    Color::rgb(220, 180, 60),
    Color::rgb(180, 100, 240),
    Color::rgb(240, 100, 180),
];

impl Theme {
    /// Parse a VS Code theme JSON (or JSONC — VS Code theme files commonly
    /// carry `//` / `/* */` comments) file and map its `colors` object
    /// onto a [`Theme`]. Keys the file doesn't set leave the corresponding
    /// [`Theme::default`] field untouched, so even a minimal theme (a
    /// handful of `colors` keys) produces a fully-populated, usable
    /// palette rather than a partially-black one. Returns `None` if the
    /// file cannot be read or does not parse as JSON.
    ///
    /// Lifted from vimcode's `render::Theme::from_vscode_json`.
    /// vimcode's own theme carries dozens of syntax/LSP/semantic-token
    /// fields (`keyword`, `string_lit`, `semantic_namespace`, …) that
    /// this crate's [`Theme`] has no equivalent for — those stay
    /// app-side, built by app-specific code from the same theme file's
    /// `tokenColors` array, which this function does not touch.
    ///
    /// Colours that VS Code themes commonly express as a translucent
    /// `#rrggbbaa` overlay (e.g. `editor.lineHighlightBackground`, diff
    /// backgrounds, bracket-match highlight) are alpha-composited over
    /// `editor.background` via [`Color::try_from_hex_over`] rather than
    /// taken at face value, so a rasteriser that draws an opaque rect
    /// still gets the intended blended colour.
    pub fn from_vscode_json(path: &Path) -> Option<Self> {
        let data = std::fs::read_to_string(path).ok()?;
        Self::from_vscode_json_str(&data)
    }

    /// The parsing half of [`Self::from_vscode_json`], split out so it
    /// can be driven directly by property tests without
    /// touching the filesystem for every case. No I/O, no `pub`
    /// surface added — same fallibility contract as the path-taking
    /// wrapper: `None` on anything that isn't valid JSONC or doesn't
    /// parse as a JSON object.
    fn from_vscode_json_str(data: &str) -> Option<Self> {
        let data = crate::text_util::strip_json_comments(data);
        let val: serde_json::Value = serde_json::from_str(&data).ok()?;
        let colors = val.get("colors");

        let mut theme = Self::default();

        // Plain (non-composited) colour lookup.
        let color =
            |key: &str| -> Option<Color> { colors?.get(key)?.as_str().and_then(Color::from_hex) };
        // Alpha-composited lookup, blended over `bg`.
        let color_over = |key: &str, bg: Color| -> Option<Color> {
            colors?
                .get(key)?
                .as_str()
                .and_then(|s| Color::try_from_hex_over(s, bg))
        };

        // ── Editor core ──────────────────────────────────────────────
        if let Some(c) = color("editor.background") {
            theme.background = c;
            theme.editor_active_background = c.lighten(0.02);
            theme.scrollbar_track = c;
            theme.command_line_bg = c;
        }
        if let Some(c) = color("editor.foreground") {
            theme.foreground = c;
            theme.command_line_fg = c;
        }

        // ── Selection / cursor ───────────────────────────────────────
        if let Some(c) = color("editor.selectionBackground") {
            theme.selection_bg = c;
            theme.selection = c;
        }
        if let Some(c) = color("editorCursor.foreground") {
            theme.cursor = c;
        }
        if let Some(c) = color_over("editor.lineHighlightBackground", theme.background) {
            theme.cursorline_bg = c;
        }
        if let Some(c) = color_over("editor.stackFrameHighlightBackground", theme.background) {
            theme.dap_stopped_bg = c;
        }

        // ── Tab bar ──────────────────────────────────────────────────
        if let Some(c) = color("editorGroupHeader.tabsBackground") {
            theme.tab_bar_bg = c;
        }
        if let Some(c) = color("tab.activeBackground") {
            theme.tab_active_bg = c;
        }
        if let Some(c) = color("tab.activeForeground") {
            theme.tab_active_fg = c;
        }
        if let Some(c) = color("tab.inactiveForeground") {
            theme.tab_inactive_fg = c;
            theme.tab_preview_active_fg = c.lighten(0.2);
            theme.tab_preview_inactive_fg = c.darken(0.3);
        }
        if let Some(c) = color("editorGroup.border") {
            theme.separator = c;
        }

        // ── Surfaces / lists (Palette, ListView) ────────────────────
        if let Some(c) = color("editorWidget.background") {
            theme.surface_bg = c;
        }
        if let Some(c) = color("editorWidget.foreground").or_else(|| color("editor.foreground")) {
            theme.surface_fg = c;
        }
        if let Some(c) = color("list.activeSelectionBackground") {
            theme.selected_bg = c;
        }
        if let Some(c) = color("list.inactiveSelectionBackground") {
            theme.inactive_selected_bg = c;
        }
        if let Some(c) = color("editorWidget.border") {
            theme.border_fg = c;
        }
        if let Some(c) = color("titleBar.activeForeground") {
            theme.title_fg = c;
        }
        if let Some(c) = color("sideBarSectionHeader.background") {
            theme.header_bg = c;
        }
        if let Some(c) = color("sideBarSectionHeader.foreground") {
            theme.header_fg = c;
        }
        if let Some(c) = color("descriptionForeground") {
            theme.muted_fg = c;
        }
        if let Some(c) = color("editorError.foreground") {
            theme.error_fg = c;
            theme.diagnostic_error = c;
        }
        if let Some(c) = color("editorWarning.foreground") {
            theme.warning_fg = c;
            theme.diagnostic_warning = c;
        }
        if let Some(c) = color("editorInfo.foreground") {
            theme.diagnostic_info = c;
        }
        if let Some(c) = color("editorHint.foreground") {
            theme.diagnostic_hint = c;
        }

        // ── Palette ──────────────────────────────────────────────────
        if let Some(c) = color("input.foreground") {
            theme.query_fg = c;
        }
        if let Some(c) = color("list.highlightForeground")
            .or_else(|| color("editorSuggestWidget.highlightForeground"))
        {
            theme.match_fg = c;
        }

        // ── Form / accent ────────────────────────────────────────────
        if let Some(c) = color("focusBorder") {
            theme.accent_fg = c;
        }
        if let Some(c) = color("button.background") {
            theme.accent_bg = c;
        }

        // ── Tooltip ──────────────────────────────────────────────────
        if let Some(c) =
            color("editorHoverWidget.background").or_else(|| color("editorWidget.background"))
        {
            theme.hover_bg = c;
        }
        if let Some(c) =
            color("editorHoverWidget.foreground").or_else(|| color("editor.foreground"))
        {
            theme.hover_fg = c;
        }
        if let Some(c) = color("editorHoverWidget.border").or_else(|| color("editorWidget.border"))
        {
            theme.hover_border = c;
        }

        // ── Dialog ───────────────────────────────────────────────────
        if let Some(c) = color("input.background") {
            theme.input_bg = c;
        }

        // ── ActivityBar ──────────────────────────────────────────────
        if let Some(c) =
            color("activityBar.inactiveForeground").or_else(|| color("descriptionForeground"))
        {
            theme.inactive_fg = c;
        }

        // ── Completions / links ──────────────────────────────────────
        if let Some(c) = color("textLink.foreground") {
            theme.link_fg = c;
        }
        if let Some(c) =
            color("editorSuggestWidget.background").or_else(|| color("editorWidget.background"))
        {
            theme.completion_bg = c;
        }
        if let Some(c) =
            color("editorSuggestWidget.foreground").or_else(|| color("editor.foreground"))
        {
            theme.completion_fg = c;
        }
        if let Some(c) =
            color("editorSuggestWidget.border").or_else(|| color("editorWidget.border"))
        {
            theme.completion_border = c;
        }
        if let Some(c) = color("editorSuggestWidget.selectedBackground") {
            theme.completion_selected_bg = c;
        }

        // ── Scrollbar ────────────────────────────────────────────────
        // VS Code doesn't have a separate track colour — the slider
        // itself is drawn translucent over the editor background, so
        // composite it the same way and reuse `editor.background` (set
        // above) as the track.
        if let Some(c) = color_over("scrollbarSlider.background", theme.background) {
            theme.scrollbar_thumb = c;
        }

        // ── Gutter line numbers ──────────────────────────────────────
        if let Some(c) = color("editorLineNumber.foreground") {
            theme.line_number_fg = c;
        }
        if let Some(c) = color("editorLineNumber.activeForeground") {
            theme.line_number_active_fg = c;
        }

        // ── Git gutter ───────────────────────────────────────────────
        if let Some(c) = color("gitDecoration.addedResourceForeground")
            .or_else(|| color("editorGutter.addedBackground"))
        {
            theme.git_added = c;
        }
        if let Some(c) = color("gitDecoration.modifiedResourceForeground")
            .or_else(|| color("editorGutter.modifiedBackground"))
        {
            theme.git_modified = c;
        }
        if let Some(c) = color("gitDecoration.deletedResourceForeground")
            .or_else(|| color("editorGutter.deletedBackground"))
        {
            theme.git_deleted = c;
        }

        // ── Code-action lightbulb ────────────────────────────────────
        if let Some(c) = color("editorLightBulb.foreground") {
            theme.lightbulb = c;
        }

        // ── Diff ─────────────────────────────────────────────────────
        if let Some(c) = color_over("diffEditor.insertedTextBackground", theme.background) {
            theme.diff_added_bg = c;
        }
        if let Some(c) = color_over("diffEditor.removedTextBackground", theme.background) {
            theme.diff_removed_bg = c;
        }

        // ── Bracket-match + indent guides ────────────────────────────
        if let Some(c) = color_over("editorBracketMatch.background", theme.background) {
            theme.bracket_match_bg = c;
        }
        if let Some(c) = color("editorIndentGuide.background") {
            theme.indent_guide_fg = c;
        }
        if let Some(c) = color("editorIndentGuide.activeBackground") {
            theme.indent_guide_active_fg = c;
        }

        // ── Annotations / ghost text ─────────────────────────────────
        if let Some(c) = color("editorCodeLens.foreground") {
            theme.annotation_fg = c;
        }
        if let Some(c) = color("editorGhostText.foreground") {
            theme.ghost_text_fg = c;
        }

        Some(theme)
    }

    /// Colour of the 1 px accent line along the top edge of the active
    /// tab — VS Code Dark Modern's `tab.activeBorderTop`.
    ///
    /// Never applied automatically. A caller opts in per bar by passing
    /// `active_accent: Some(theme.tab_active_border_top())`, mirroring VS
    /// Code's own split between `tab.activeBorderTop` (focused group) and
    /// `tab.unfocusedActiveBorderTop` (typically unset). Leaving
    /// [`crate::TabBar::active_accent`] as `None` paints no accent at all
    /// on every backend (TUI, GTK, macOS) — e.g. for a bottom-panel tab
    /// strip, a terminal toolbar, or an unfocused split's tab bar.
    ///
    /// **This is a method, not a `Theme` field, on purpose** — deriving
    /// it from [`Self::accent_fg`] loses nothing: a palette that already
    /// sets its accent colour gets a matching tab accent for free, and
    /// the built-in dark default is unchanged (`accent_fg` defaults to
    /// `rgb(140, 200, 240)`). A method with a hardcoded literal or
    /// derived value is purely additive: it adds no new field for
    /// downstream consumers' exhaustive palette literals to miss.
    pub fn tab_active_border_top(&self) -> Color {
        self.accent_fg
    }

    /// Stroke colour for a keyboard-focus ring (the border
    /// [`crate::Backend::draw_focus_ring`] paints, and the border a
    /// shared `native_surface_paint` module paints for a focused
    /// [`crate::Button`]/row/field that isn't routed through the
    /// runner-owned [`crate::focus::FocusTree`] overlay).
    ///
    /// **A method, not a field** — the same reasoning as
    /// [`Self::tab_active_border_top`]: every palette that already sets
    /// [`Self::accent_fg`] gets a matching ring for free, and no new
    /// field exists for a downstream consumer's exhaustive palette
    /// literal to miss.
    pub fn focus_ring_color(&self) -> Color {
        self.accent_fg
    }

    // ── Hover / pressed state lift ───────────────────────────────────────
    //
    // `Self::hover_bg`/`hover_fg`/`hover_border` above are the `Tooltip`
    // popup's own fill, not a generic "something is hovered" tint — using
    // them for e.g. a hovered `Button` would mean every palette that
    // retints its tooltip (to make LSP hover popups stand out) also,
    // unintentionally, retints every hovered button. These methods are
    // the dedicated, derived alternative: no new field, and no borrowed
    // meaning from an unrelated primitive.

    /// Background tint for a hovered [`crate::Button`], blended from
    /// `base` (the button's own resting background — `accent_bg` for
    /// [`crate::ButtonVariant::Primary`], `surface_bg` otherwise) toward
    /// [`Self::accent_fg`] at a low alpha.
    ///
    /// Taking `base` as a parameter, rather than returning one fixed
    /// colour, is what makes this work for every variant: blending
    /// toward the accent colour lightens a dark `Secondary` button and
    /// still visibly shifts an already-accent-coloured `Primary` one,
    /// where one hardcoded hover colour would either clash with or
    /// disappear into the resting fill.
    pub fn button_hover_bg(&self, base: Color) -> Color {
        base.blend(self.accent_fg, 0.14)
    }

    /// Background tint for a pressed [`crate::Button`] — like
    /// [`Self::button_hover_bg`], but blended at a higher alpha so a
    /// press reads as visibly deeper than a hover.
    pub fn button_pressed_bg(&self, base: Color) -> Color {
        base.blend(self.accent_fg, 0.26)
    }

    /// Resting fill for a [`crate::ButtonVariant::Danger`] button — the
    /// full-strength colour a backend that paints a solid fill uses in
    /// place of [`Self::accent_bg`], tracking [`Self::error_fg`] so a
    /// palette that already themes its error colour gets a matching
    /// danger button for free.
    ///
    /// **Not** [`Self::danger_bg`]: that accessor is a *subtle tint* of
    /// [`Self::background`] for a banner/toast/validation strip, the
    /// same low-alpha "surface, not solid colour" treatment
    /// [`Self::success_bg`]'s own doc describes. A button's resting
    /// fill reads as a solid block of colour the same way
    /// [`crate::ButtonVariant::Primary`]'s `accent_bg` already does, so
    /// this accessor returns `error_fg` itself rather than a background
    /// blend.
    ///
    /// **A method, not a field** — the same reasoning as
    /// [`Self::button_hover_bg`]: purely additive, so it costs nothing
    /// in a downstream exhaustive palette literal.
    pub fn button_danger_bg(&self) -> Color {
        self.error_fg
    }

    /// Resting fill for a [`crate::ButtonVariant::Warning`] button —
    /// like [`Self::button_danger_bg`], but tracking [`Self::warning_fg`]
    /// instead of [`Self::error_fg`]. See that method's doc for why this
    /// is a solid fill rather than [`Self::warning_bg`]'s subtle tint.
    pub fn button_warning_bg(&self) -> Color {
        self.warning_fg
    }

    /// Resting fill for a "success"-intent [`crate::Button`] — like
    /// [`Self::button_danger_bg`], but tracking [`Self::success_fg`]
    /// (itself derived from [`Self::git_added`]) instead of
    /// [`Self::error_fg`]. See [`Self::button_danger_bg`]'s doc for why
    /// this is a solid fill rather than [`Self::success_bg`]'s subtle
    /// tint.
    pub fn button_success_bg(&self) -> Color {
        self.success_fg()
    }

    // ── Title bar band fill ──────────────────────────────────────────────

    /// Fill for the title-bar band
    /// ([`crate::compose::app_shell::ShellLayout::title_bar_bounds`])
    /// behind macOS's native traffic-light controls — the strip a
    /// [`crate::shell::ShellConfig::client_side_titlebar`] app's own
    /// content skips (see
    /// [`crate::compose::app_shell::ShellLayout::title_bar_content_bounds`])
    /// so it doesn't paint under the buttons, which otherwise shows
    /// through as a default system-grey patch that clashes with the rest
    /// of a themed title bar.
    ///
    /// **A method, not a field** — the same reasoning as
    /// [`Self::tab_active_border_top`]: derives from [`Self::tab_bar_bg`],
    /// since a title bar conventionally reads as one continuous strip with
    /// the tab bar directly below it (VS Code's own `titleBar.activeBackground`
    /// commonly matches `editorGroupHeader.tabsBackground`). A palette that
    /// already themes its tab bar gets a matching title-bar band for free,
    /// and this costs nothing in `exhaustive_theme_literal_still_compiles`.
    pub fn title_bar_band_fill(&self) -> Color {
        self.tab_bar_bg
    }

    /// Label colour for a [`crate::ButtonVariant::Primary`] button —
    /// near-black or near-white, whichever reads clearly against
    /// [`Self::accent_bg`]'s own [`Color::luminance`].
    ///
    /// **Not** [`Self::foreground`]: that's a fixed colour tuned for
    /// [`Self::background`], the window-level backdrop every other button
    /// variant rests on (`Secondary`/`Icon`'s `surface_bg`, `Danger`'s
    /// `button_danger_bg`'s and `Warning`'s `button_warning_bg`'s own
    /// already-themed intent colour reads fine against `foreground` on
    /// both built-in palettes). `Primary` is the one variant whose fill is
    /// a free-standing accent colour a palette can set to anything —
    /// including something bright enough (a gold, a lime) that
    /// `foreground`'s light text disappears into it. Deriving straight
    /// from `accent_bg` instead of adding a field means a palette that
    /// already themes its accent gets a legible `Primary` label for free.
    pub fn button_primary_fg(&self) -> Color {
        if self.accent_bg.luminance() > 140.0 {
            Color::rgb(20, 20, 20)
        } else {
            Color::rgb(245, 245, 245)
        }
    }

    /// Background tint for a hovered [`crate::ListView`] row, blended
    /// from `base` (the row's own resting background — `selected_bg`,
    /// `header_bg`, or the list's base fill) toward [`Self::foreground`]
    /// at a low alpha.
    ///
    /// Blends toward `foreground` rather than [`Self::accent_fg`] like
    /// [`Self::button_hover_bg`] does: a row hover is a neutral "under
    /// the cursor" cue (VS Code's own list hover is a flat grey, not an
    /// accent tint), reserving accent colouring for the row that's
    /// actually selected.
    pub fn list_hover_bg(&self, base: Color) -> Color {
        base.blend(self.foreground, 0.08)
    }

    /// Background tint for a pressed [`crate::ListView`] row — like
    /// [`Self::list_hover_bg`], but blended at a higher alpha so a
    /// press reads as visibly deeper than a hover.
    pub fn list_pressed_bg(&self, base: Color) -> Color {
        base.blend(self.foreground, 0.16)
    }

    /// Background tint for an alternate ("zebra-striped") row in a
    /// [`crate::DataTable`] or [`crate::ListView`], blended from `base`
    /// (the row's own resting background — the table/list's plain fill;
    /// callers never stripe a header, footer, or already-coloured row)
    /// toward [`Self::foreground`] at a low alpha.
    ///
    /// Deliberately a much smaller alpha than [`Self::list_hover_bg`]'s
    /// `0.08` — a persistent stripe only needs to read as a faint tonal
    /// shift, not a hover-strength highlight, and a stronger blend would
    /// fight with [`Self::selection_bg`]/[`Self::selected_bg`] painted on
    /// top of it. On a terminal quantised to [`crate::backend::ColorDepth::Ansi16`]
    /// this blend rounds back to the same nearest ANSI colour as `base`
    /// (see `crate::tui::color::quantize`), which is exactly how a
    /// low-colour terminal "drops" the stripe without any caller having
    /// to special-case it.
    ///
    /// **A method, not a field** — the same purely-additive reasoning as
    /// [`Self::list_hover_bg`], and why a caller selects striping at all
    /// via a paint-state flag (`DataTablePaintState`/`ListPaintState`)
    /// rather than a new field on the declarative descriptor.
    pub fn row_alt_bg(&self, base: Color) -> Color {
        base.blend(self.foreground, 0.04)
    }

    /// Background tint for a hovered [`crate::TreeView`] row. Same
    /// derivation as [`Self::list_hover_bg`] — `ListView` and `TreeView`
    /// are both flat, vertically-stacked row primitives, so they share
    /// one hover/pressed visual language rather than each growing its
    /// own slightly different tint.
    pub fn tree_hover_bg(&self, base: Color) -> Color {
        self.list_hover_bg(base)
    }

    /// Background tint for a pressed [`crate::TreeView`] row. See
    /// [`Self::tree_hover_bg`].
    pub fn tree_pressed_bg(&self, base: Color) -> Color {
        self.list_pressed_bg(base)
    }

    /// Background tint for a hovered row in a popup menu surface —
    /// [`crate::ContextMenu`] item, [`crate::MenuBar`] top-level item, or
    /// [`crate::Palette`]'s pinned create-action row. Same derivation as
    /// [`Self::list_hover_bg`] (blend toward [`Self::foreground`] at a low
    /// alpha): all three are flat rows under a cursor, the same visual
    /// language `ListView`/`TreeView` already use, rather than growing a
    /// third near-identical tint.
    pub fn menu_item_hover_bg(&self, base: Color) -> Color {
        self.list_hover_bg(base)
    }

    /// Background tint for a pressed row in a popup menu surface. See
    /// [`Self::menu_item_hover_bg`].
    pub fn menu_item_pressed_bg(&self, base: Color) -> Color {
        self.list_pressed_bg(base)
    }

    // ── Generic leaf state lift ───────────────────────────────────────
    //
    // Every hover/pressed derivation above (`button_hover_bg`,
    // `list_hover_bg`, `tree_hover_bg`, `menu_item_hover_bg`, ...) picks
    // one specific primitive family's own resting fill as `base`. A
    // per-node style override — a `"style"` wire key's `hover`/
    // `pressed`/`focus` branch, resolved through a binding's own
    // `StyleOverride::resolve` — names whatever leaf it's attached to,
    // not a specific primitive family, so it has no family-specific
    // derivation to pick. These three accessors are the family-agnostic
    // fallback such a resolver reaches for.

    /// Generic background tint for a hovered leaf with no
    /// primitive-specific derivation of its own — the same blend
    /// [`Self::list_hover_bg`] uses.
    pub fn leaf_hover_bg(&self, base: Color) -> Color {
        self.list_hover_bg(base)
    }

    /// Generic background tint for a pressed leaf — the same blend
    /// [`Self::list_pressed_bg`] uses.
    pub fn leaf_pressed_bg(&self, base: Color) -> Color {
        self.list_pressed_bg(base)
    }

    /// Generic foreground accent for a focused leaf — [`Self::accent_fg`],
    /// the same colour [`Self::focus_ring_color`] already uses for the
    /// keyboard-focus ring, so a focused leaf's accent always matches its
    /// own ring.
    pub fn leaf_focus_fg(&self) -> Color {
        self.accent_fg
    }

    // ── Terminal find-highlight lift ────────────────────────────
    //
    // `tui/terminal.rs`, `gtk/terminal.rs`, and `macos/terminal.rs`
    // each hardcoded the same two RGB literals for the find-match
    // overlay. The shared ladder in
    // `crate::terminal_style::resolve_cell_style` reads them from here
    // instead.
    //
    // **These are methods, not `Theme` fields, on purpose** — purely
    // additive, so they cost nothing in downstream exhaustive palette
    // literals. Promote to real fields only if a consumer asks to theme
    // these independently.

    /// Background painted over the currently-active find match —
    /// terminal find-highlight convention (bright orange).
    pub fn find_active_bg(&self) -> Color {
        Color::rgb(255, 165, 0)
    }

    /// Foreground painted over [`Self::find_active_bg`] (black, for
    /// contrast against the bright orange).
    pub fn find_active_fg(&self) -> Color {
        Color::rgb(0, 0, 0)
    }

    /// Background painted over non-active find matches (dim highlight).
    pub fn find_match_bg(&self) -> Color {
        Color::rgb(100, 80, 20)
    }

    // ── Chart series lift ───────────────────────────────────────────────

    /// Default per-series palette for `Chart`, used when a `Series`
    /// doesn't set its own `color`. Callers cycle by index:
    /// `theme.chart_series()[idx % 6]`.
    ///
    /// This six-colour table has one definition here, and every
    /// rasteriser resolves through this accessor, so the backends stay
    /// consistent.
    ///
    /// **This is a method, not a `Theme` field, on purpose** — purely
    /// additive, so it costs nothing in downstream exhaustive palette
    /// literals. Unlike some other methods, this can't derive from an
    /// existing field: a chart legend needs six *mutually distinct*
    /// categorical colours, and `Theme` has no six semantically-unrelated
    /// hues to borrow. Per-`Series` `color: Some(..)` remains the
    /// supported way for an app to choose its own chart colours.
    pub fn chart_series(&self) -> [Color; 6] {
        CHART_SERIES
    }

    // ── Text-selection highlight lift ───────────────────────────────────

    /// Translucent-blue fill painted over the active drag-selected range
    /// of a [`crate::dispatch::TextRegion`] — the generic, cross-widget
    /// text-selection mechanism every `text_selection: true` backend
    /// embeds via `crate::text_selection::TextSelectionState`. **Not**
    /// the same concept as [`Self::selection`]/
    /// [`Self::selection_alpha`], which tint the *editor primitive's own*
    /// in-buffer selection — the two were already visually distinct
    /// before this method existed and stay that way here.
    ///
    /// This method reproduces the exact shared value; GTK/macOS paint
    /// `rgba(0.39, 0.58, 1.0, 0.30)` (float, `round(x*255)` per channel),
    /// and all backends now read it from here instead of hard-coding it.
    ///
    /// **A method, not a `Theme` field, on purpose** — purely additive,
    /// so it costs nothing in downstream exhaustive palette literals.
    pub fn text_selection_highlight(&self) -> Color {
        Color::rgba(99, 148, 255, 77)
    }

    // ── Success / warning / danger / info roles ──────────────────────────
    //
    // `Theme` has `error_fg` / `warning_fg` (text-ish foregrounds) and
    // `git_added` (a green already themed per-palette), but no "success"
    // role and no fill colours a `Toast`/banner/validation strip can paint
    // a tinted background with. Every accessor below derives from a field
    // that already exists, so it costs nothing in a downstream exhaustive
    // palette literal (`exhaustive_theme_literal_still_compiles` below) —
    // same reasoning as [`Self::tab_active_border_top`].
    //
    // **Overriding one of these in an app**: there is no independent
    // field to set, by design — recolour the field it derives from
    // instead. `success_fg`/`success_bg` track [`Self::git_added`];
    // `danger_bg` tracks [`Self::error_fg`]; `warning_bg` tracks
    // [`Self::warning_fg`]; `info_bg` tracks [`Self::accent_bg`]. A host
    // embedding this crate (vimcode, kubeui, or a `quadraui-py`/
    // `quadraui-node` script via `set_theme`) that wants its own
    // "success" colour independent of its git-added colour sets
    // `git_added` to that colour — there is no separate
    // `ThemeOverrides` map; the existing field *is* the override point.
    //
    // **Known limitation**: every `*_bg` accessor blends against
    // [`Self::background`] (the window-level backdrop), but every
    // current consumer (`Toast`, `Form`'s validation strip) paints its
    // banner onto a *surface* on top of that backdrop
    // ([`Self::surface_bg`]/a panel fill), not onto `background`
    // directly. A host that recolours only `surface_bg` and leaves
    // `background` unchanged gets a banner tint computed against the
    // wrong base colour. Blending against `background` rather than
    // `surface_bg` matches [`Self::success_bg`]'s own doc and the rest
    // of this family; a future change deriving from `surface_bg`
    // instead would need to re-verify every existing consumer's
    // contrast.

    /// Foreground for a "success" indicator (a passed check, a saved
    /// confirmation). Tracks [`Self::git_added`] — both default palettes
    /// already carry a themed green there, and an app that recolours its
    /// git-added marker gets a matching success colour for free.
    pub fn success_fg(&self) -> Color {
        self.git_added
    }

    /// Background fill for a "success" banner/toast/validation strip — a
    /// subtle tint of [`Self::background`] toward [`Self::success_fg`],
    /// rather than an opaque, saturated green: VS Code's own
    /// notification/banner backgrounds are a low-alpha tint over the
    /// editor surface, not a solid colour block.
    pub fn success_bg(&self) -> Color {
        self.background.blend(self.success_fg(), 0.25)
    }

    /// Background fill for a "danger"/destructive banner/toast/validation
    /// strip — a subtle tint of [`Self::background`] toward
    /// [`Self::error_fg`]. Same "tint, not solid fill" shape as
    /// [`Self::success_bg`].
    pub fn danger_bg(&self) -> Color {
        self.background.blend(self.error_fg, 0.25)
    }

    /// Background fill for a "warning" banner/toast/validation strip — a
    /// subtle tint of [`Self::background`] toward [`Self::warning_fg`].
    /// Same "tint, not solid fill" shape as [`Self::success_bg`].
    pub fn warning_bg(&self) -> Color {
        self.background.blend(self.warning_fg, 0.25)
    }

    /// Background fill for an "info" banner/toast — a subtle tint of
    /// [`Self::background`] toward [`Self::accent_bg`]. Same "tint, not
    /// solid fill" shape as [`Self::success_bg`]; `accent_bg` is this
    /// crate's existing "this is an accent/highlighted surface" colour
    /// (reused from the find-replace toggle lift), so an info banner
    /// tracks whatever accent colour the app already set.
    pub fn info_bg(&self) -> Color {
        self.background.blend(self.accent_bg, 0.25)
    }

    // ── Light default palette ───────────────────────────────────────────

    /// A coherent **light** palette, structured field-for-field like
    /// [`Theme::default`]'s dark one.
    ///
    /// [`Theme::default`] is dark, so an app that spreads
    /// `..Theme::default()` after picking its own light `background` /
    /// `foreground` gets every *unmapped* field — including any field
    /// this crate adds later — at its dark value.
    ///
    /// `light_default()` is a **separate associated function, not a
    /// change to `Default`** — flipping `Default` itself would be just
    /// as one-sided a trap in the other direction, and `Default::default()`
    /// can't take a caller-supplied background anyway. An app building a
    /// light theme spreads `..Theme::light_default()` instead of
    /// `..Theme::default()`; an app building a dark theme keeps
    /// `..Theme::default()` unchanged. Being a plain function it is
    /// purely additive — nothing downstream can miss it.
    pub fn light_default() -> Self {
        let bg = Color::rgb(250, 250, 248);
        let fg = Color::rgb(30, 30, 35);
        let muted = Color::rgb(120, 122, 130);
        Self {
            background: bg,
            foreground: fg,
            tab_bar_bg: Color::rgb(238, 238, 235),
            tab_active_bg: Color::rgb(255, 255, 255),
            tab_active_fg: fg,
            tab_inactive_fg: Color::rgb(110, 110, 120),
            tab_preview_active_fg: Color::rgb(70, 70, 85),
            tab_preview_inactive_fg: Color::rgb(150, 150, 160),
            separator: Color::rgb(210, 210, 215),
            surface_bg: Color::rgb(255, 255, 255),
            surface_fg: fg,
            selected_bg: Color::rgb(200, 220, 250),
            inactive_selected_bg: Color::rgb(225, 230, 240),
            border_fg: Color::rgb(180, 190, 200),
            title_fg: Color::rgb(40, 55, 80),
            header_bg: Color::rgb(235, 235, 232),
            header_fg: fg,
            muted_fg: muted,
            error_fg: Color::rgb(180, 30, 30),
            warning_fg: Color::rgb(170, 110, 10),
            query_fg: fg,
            match_fg: Color::rgb(180, 120, 0),
            accent_fg: Color::rgb(20, 110, 190),
            hover_bg: Color::rgb(250, 250, 240),
            hover_fg: fg,
            hover_border: Color::rgb(190, 195, 205),
            input_bg: Color::rgb(255, 255, 255),
            inactive_fg: Color::rgb(140, 142, 150),
            selection_bg: Color::rgb(190, 215, 245),
            link_fg: Color::rgb(20, 100, 180),
            completion_bg: Color::rgb(255, 255, 255),
            completion_fg: fg,
            completion_border: Color::rgb(190, 195, 205),
            completion_selected_bg: Color::rgb(200, 220, 250),
            accent_bg: Color::rgb(30, 120, 215),
            scrollbar_track: Color::rgb(235, 235, 232),
            scrollbar_thumb: Color::rgb(180, 180, 190),

            // Light-theme defaults for editor backgrounds.
            editor_active_background: Color::rgb(255, 255, 255),
            cursorline_bg: Color::rgb(240, 240, 222),
            dap_stopped_bg: Color::rgb(255, 235, 190),
            colorcolumn_bg: Color::rgb(240, 240, 236),
            diff_added_bg: Color::rgb(220, 245, 220),
            diff_removed_bg: Color::rgb(250, 220, 220),
            // A pale wash of `git_modified` below (`rgb(220, 180, 80)`),
            // the same lightening `diff_added_bg`/`diff_removed_bg` give
            // their own `git_added`/`git_deleted` markers.
            diff_changed_bg: Color::rgb(245, 232, 205),
            diff_padding_bg: Color::rgb(240, 240, 236),
            line_number_fg: muted,
            line_number_active_fg: Color::rgb(40, 40, 50),
            diagnostic_error: Color::rgb(180, 30, 30),
            diagnostic_warning: Color::rgb(170, 110, 10),
            diagnostic_info: Color::rgb(20, 100, 180),
            diagnostic_hint: Color::rgb(20, 110, 190),
            git_added: Color::rgb(30, 140, 30),
            git_modified: Color::rgb(170, 110, 10),
            git_deleted: Color::rgb(180, 30, 30),
            lightbulb: Color::rgb(180, 140, 0),
            spell_error: Color::rgb(0, 130, 130),
            cursor: Color::rgb(20, 20, 25),
            cursor_normal_alpha: 0.40,
            selection: Color::rgb(190, 215, 245),
            selection_alpha: 0.50,
            yank_highlight_bg: Color::rgb(255, 230, 120),
            yank_highlight_alpha: 0.30,
            bracket_match_bg: Color::rgb(210, 215, 225),
            indent_guide_fg: Color::rgb(222, 222, 218),
            indent_guide_active_fg: Color::rgb(170, 170, 180),
            annotation_fg: Color::rgb(150, 150, 160),
            ghost_text_fg: Color::rgb(150, 150, 160),
            command_line_bg: bg,
            command_line_fg: fg,

            // Board / kanban
            board_selected_card_bg: Color::rgb(200, 220, 250),
            board_col_header_bg: Color::rgb(235, 235, 232),
            badge_running: Color::rgb(170, 110, 10),
            badge_passed: Color::rgb(30, 140, 30),
            badge_warning: Color::rgb(190, 110, 20),
            badge_blocked: Color::rgb(180, 30, 30),
            card_hint_bg: Color::rgb(225, 230, 240),
            card_hint_fg: Color::rgb(60, 70, 90),
        }
    }
}

impl Default for Theme {
    /// Neutral dark palette so the rasterisers produce something visible
    /// when an app forgets to populate the theme. Apps almost always
    /// override this.
    ///
    /// **This is a dark palette.** An app building a *light* theme that
    /// spreads `..Theme::default()` after setting its own `background`
    /// / `foreground` will get every other, unmapped field at its dark
    /// value — see [`Theme::light_default`] for a base
    /// that doesn't have that failure mode.
    fn default() -> Self {
        let bg = Color::rgb(20, 22, 30);
        let fg = Color::rgb(220, 220, 220);
        let muted = Color::rgb(120, 122, 135);
        Self {
            background: bg,
            foreground: fg,
            tab_bar_bg: bg,
            tab_active_bg: Color::rgb(40, 44, 56),
            tab_active_fg: fg,
            tab_inactive_fg: Color::rgb(140, 140, 150),
            tab_preview_active_fg: Color::rgb(180, 180, 200),
            tab_preview_inactive_fg: Color::rgb(110, 110, 125),
            separator: Color::rgb(60, 62, 72),
            surface_bg: Color::rgb(28, 32, 44),
            surface_fg: fg,
            selected_bg: Color::rgb(50, 60, 90),
            inactive_selected_bg: Color::rgb(35, 40, 58),
            border_fg: Color::rgb(120, 160, 200),
            title_fg: Color::rgb(180, 200, 230),
            header_bg: Color::rgb(40, 44, 56),
            header_fg: fg,
            muted_fg: muted,
            error_fg: Color::rgb(220, 80, 80),
            warning_fg: Color::rgb(220, 180, 80),
            query_fg: fg,
            match_fg: Color::rgb(255, 200, 80),
            accent_fg: Color::rgb(140, 200, 240),
            hover_bg: Color::rgb(36, 40, 52),
            hover_fg: fg,
            hover_border: Color::rgb(120, 140, 175),
            input_bg: Color::rgb(48, 52, 64),
            inactive_fg: Color::rgb(120, 122, 135),
            selection_bg: Color::rgb(60, 80, 120),
            link_fg: Color::rgb(110, 175, 230),
            completion_bg: Color::rgb(36, 40, 52),
            completion_fg: fg,
            completion_border: Color::rgb(120, 140, 175),
            completion_selected_bg: Color::rgb(50, 60, 90),
            accent_bg: Color::rgb(80, 160, 240),
            scrollbar_track: Color::rgb(40, 44, 56),
            scrollbar_thumb: Color::rgb(110, 115, 130),

            // Neutral defaults for editor backgrounds.
            editor_active_background: bg,
            cursorline_bg: Color::rgb(30, 33, 45),
            dap_stopped_bg: Color::rgb(80, 70, 30),
            colorcolumn_bg: Color::rgb(30, 32, 42),
            diff_added_bg: Color::rgb(28, 50, 32),
            diff_removed_bg: Color::rgb(60, 30, 30),
            // A dark wash of `git_modified` below (`rgb(170, 110, 10)`),
            // the same darkening `diff_added_bg`/`diff_removed_bg` give
            // their own `git_added`/`git_deleted` markers.
            diff_changed_bg: Color::rgb(48, 40, 18),
            diff_padding_bg: Color::rgb(28, 30, 38),
            line_number_fg: muted,
            line_number_active_fg: Color::rgb(200, 200, 210),
            diagnostic_error: Color::rgb(220, 80, 80),
            diagnostic_warning: Color::rgb(220, 180, 80),
            diagnostic_info: Color::rgb(110, 175, 230),
            diagnostic_hint: Color::rgb(140, 200, 240),
            git_added: Color::rgb(120, 200, 120),
            git_modified: Color::rgb(220, 180, 80),
            git_deleted: Color::rgb(220, 80, 80),
            lightbulb: Color::rgb(220, 200, 80),
            spell_error: Color::rgb(110, 200, 200),
            cursor: Color::rgb(220, 220, 220),
            cursor_normal_alpha: 0.40,
            selection: Color::rgb(60, 80, 120),
            selection_alpha: 0.50,
            yank_highlight_bg: Color::rgb(220, 200, 80),
            yank_highlight_alpha: 0.30,
            bracket_match_bg: Color::rgb(80, 90, 110),
            indent_guide_fg: Color::rgb(50, 54, 66),
            indent_guide_active_fg: Color::rgb(110, 115, 130),
            annotation_fg: Color::rgb(110, 115, 130),
            ghost_text_fg: Color::rgb(110, 115, 130),
            command_line_bg: bg,
            command_line_fg: fg,

            // Board / kanban
            board_selected_card_bg: Color::rgb(50, 60, 90),
            board_col_header_bg: Color::rgb(40, 44, 56),
            badge_running: Color::rgb(220, 180, 80),
            badge_passed: Color::rgb(120, 200, 120),
            badge_warning: Color::rgb(220, 140, 60),
            badge_blocked: Color::rgb(220, 80, 80),
            card_hint_bg: Color::rgb(35, 40, 55),
            card_hint_fg: Color::rgb(180, 190, 210),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_theme_json(dir: &std::path::Path, name: &str, contents: &str) -> std::path::PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, contents).expect("write fixture theme json");
        path
    }

    // `strip_json_comments` moved to `crate::text_util`; its
    // unit tests moved with it.

    #[test]
    fn from_vscode_json_maps_colors_onto_theme_fields() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = write_theme_json(
            dir.path(),
            "sample.json",
            r##"{
                "colors": {
                    "editor.background": "#101820",
                    "editor.foreground": "#f0f0f0",
                    "tab.activeBackground": "#202830",
                    "tab.activeForeground": "#ffffff",
                    "editorError.foreground": "#ff0000",
                    "editorLineNumber.foreground": "#808080"
                }
            }"##,
        );
        let theme = Theme::from_vscode_json(&path).expect("parse fixture theme");
        assert_eq!(theme.background, Color::from_hex("#101820").unwrap());
        assert_eq!(theme.foreground, Color::from_hex("#f0f0f0").unwrap());
        assert_eq!(theme.tab_active_bg, Color::from_hex("#202830").unwrap());
        assert_eq!(theme.tab_active_fg, Color::from_hex("#ffffff").unwrap());
        assert_eq!(theme.error_fg, Color::from_hex("#ff0000").unwrap());
        assert_eq!(theme.diagnostic_error, Color::from_hex("#ff0000").unwrap());
        assert_eq!(theme.line_number_fg, Color::from_hex("#808080").unwrap());
    }

    /// Keys the theme file doesn't set must leave `Theme::default()`'s
    /// value in place — a minimal theme should still be fully usable,
    /// not partially black/undefined.
    #[test]
    fn from_vscode_json_leaves_unset_fields_at_default() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = write_theme_json(
            dir.path(),
            "minimal.json",
            r##"{ "colors": { "editor.background": "#000000" } }"##,
        );
        let theme = Theme::from_vscode_json(&path).expect("parse fixture theme");
        let default = Theme::default();
        assert_eq!(theme.background, Color::rgb(0, 0, 0));
        // Untouched field keeps the default's value.
        assert_eq!(theme.badge_passed, default.badge_passed);
        assert_eq!(theme.accent_fg, default.accent_fg);
    }

    /// VS Code theme files are JSONC — comments must not break parsing.
    #[test]
    fn from_vscode_json_strips_comments_before_parsing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = write_theme_json(
            dir.path(),
            "commented.json",
            "{\n  // top-level comment\n  \"colors\": {\n    \"editor.background\": \"#123456\" /* trailing */\n  }\n}",
        );
        let theme = Theme::from_vscode_json(&path).expect("parse commented fixture theme");
        assert_eq!(theme.background, Color::from_hex("#123456").unwrap());
    }

    /// `editor.lineHighlightBackground` is commonly a translucent
    /// `#rrggbbaa` overlay in real VS Code themes — it must be
    /// alpha-composited over `editor.background`, not taken at face
    /// value with its original (translucent) alpha.
    #[test]
    fn from_vscode_json_composites_translucent_line_highlight_over_background() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = write_theme_json(
            dir.path(),
            "translucent.json",
            r##"{
                "colors": {
                    "editor.background": "#000000",
                    "editor.lineHighlightBackground": "#ffffff80"
                }
            }"##,
        );
        let theme = Theme::from_vscode_json(&path).expect("parse fixture theme");
        let bg = Color::from_hex("#000000").unwrap();
        let expected = Color::try_from_hex_over("#ffffff80", bg).unwrap();
        assert_eq!(theme.cursorline_bg, expected);
        // Fully opaque against black should be pure white, and fully
        // transparent should stay black — sanity-check the direction of
        // the blend rather than just re-deriving the same computation.
        assert_ne!(theme.cursorline_bg, Color::rgb(255, 255, 255));
        assert_ne!(theme.cursorline_bg, Color::rgb(0, 0, 0));
    }

    #[test]
    fn from_vscode_json_returns_none_for_missing_file() {
        let path = std::path::Path::new("/nonexistent/path/does-not-exist.json");
        assert_eq!(Theme::from_vscode_json(path), None);
    }

    #[test]
    fn from_vscode_json_returns_none_for_malformed_json() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = write_theme_json(dir.path(), "broken.json", "{ not json at all");
        assert_eq!(Theme::from_vscode_json(&path), None);
    }

    /// The active-tab top accent is exposed as a *method* derived
    /// from `accent_fg`, not as its own `Theme` field — a field addition
    /// is `error[E0063]` in coord-tui's three exhaustive palette literals
    /// (`tui/src/settings.rs`), which is exactly what reddened the
    /// `downstream consumers (compile truth)` gate. The default value is
    /// unchanged from the field version it replaced.
    #[test]
    fn tab_active_border_top_defaults_to_the_accent_colour() {
        let theme = Theme::default();
        assert_eq!(
            theme.tab_active_border_top(),
            theme.accent_fg,
            "the tab accent line must track the palette's accent colour"
        );
        assert_eq!(
            theme.tab_active_border_top(),
            Color::rgb(140, 200, 240),
            "default accent must match the value #620 originally shipped as a field"
        );
    }

    /// The terminal find-highlight colours are exposed as
    /// *methods*, not `Theme` fields, for the same reason as
    /// `tab_active_border_top` above — see
    /// `exhaustive_theme_literal_still_compiles` below.
    #[test]
    fn terminal_find_highlight_colours_match_the_pre_shared_literals() {
        let theme = Theme::default();
        // Same RGB literals all backends hardcoded independently
        // before being moved here — the shared ladder must not change
        assert_eq!(theme.find_active_bg(), Color::rgb(255, 165, 0));
        assert_eq!(theme.find_active_fg(), Color::rgb(0, 0, 0));
        assert_eq!(theme.find_match_bg(), Color::rgb(100, 80, 20));
    }

    /// The accent stays *themeable* despite not having its own field: an
    /// app that recolours `accent_fg` recolours the tab accent with it,
    /// which is what makes the method a lossless replacement rather than
    /// a hardcoded constant.
    #[test]
    fn tab_active_border_top_follows_a_custom_accent() {
        let theme = Theme {
            accent_fg: Color::rgb(255, 100, 0),
            ..Theme::default()
        };
        assert_eq!(theme.tab_active_border_top(), Color::rgb(255, 100, 0));
    }

    /// Same derived-from-`accent_fg` contract as `tab_active_border_top`:
    /// the default value tracks the palette's accent, and a custom
    /// palette's focus ring follows it with no new field.
    #[test]
    fn focus_ring_color_tracks_accent_fg() {
        let theme = Theme::default();
        assert_eq!(theme.focus_ring_color(), theme.accent_fg);

        let theme = Theme {
            accent_fg: Color::rgb(255, 100, 0),
            ..Theme::default()
        };
        assert_eq!(theme.focus_ring_color(), Color::rgb(255, 100, 0));
    }

    /// The regression this whole change is about: a `Theme` built with an
    /// **exhaustive literal and no `..Default::default()` spread** — the
    /// shape coord-tui's `light_palette` / `high_contrast_palette` /
    /// `solarized_palette` (`tui/src/settings.rs`) use — must keep
    /// compiling. This test is that consumer shape in miniature, and it
    /// is deliberately verbose: the `..` spread is the one thing it must
    /// NOT have, because the spread is exactly what would let a new
    /// `pub` field slip through here and surface as `error[E0063]` in a
    /// consumer's CI instead.
    ///
    /// **If you added a field to `Theme` and this stopped compiling,
    /// that is the test working.** Re-read [`Theme`]'s "adding a field
    /// here is a BREAKING change" section before adding the field below:
    /// a value derivable from an existing field belongs in a method (see
    /// [`Theme::tab_active_border_top`]), and a field that genuinely
    /// needs its own storage needs consumer migrations landed alongside.
    #[test]
    fn exhaustive_theme_literal_still_compiles() {
        // Values come from `Default` so this asserts the struct's
        // *shape*, not ~80 hardcoded colours.
        let d = Theme::default();
        let exhaustive = Theme {
            background: d.background,
            foreground: d.foreground,
            tab_bar_bg: d.tab_bar_bg,
            tab_active_bg: d.tab_active_bg,
            tab_active_fg: d.tab_active_fg,
            tab_inactive_fg: d.tab_inactive_fg,
            tab_preview_active_fg: d.tab_preview_active_fg,
            tab_preview_inactive_fg: d.tab_preview_inactive_fg,
            separator: d.separator,
            surface_bg: d.surface_bg,
            surface_fg: d.surface_fg,
            selected_bg: d.selected_bg,
            inactive_selected_bg: d.inactive_selected_bg,
            border_fg: d.border_fg,
            title_fg: d.title_fg,
            header_bg: d.header_bg,
            header_fg: d.header_fg,
            muted_fg: d.muted_fg,
            error_fg: d.error_fg,
            warning_fg: d.warning_fg,
            query_fg: d.query_fg,
            match_fg: d.match_fg,
            accent_fg: d.accent_fg,
            hover_bg: d.hover_bg,
            hover_fg: d.hover_fg,
            hover_border: d.hover_border,
            input_bg: d.input_bg,
            inactive_fg: d.inactive_fg,
            selection_bg: d.selection_bg,
            link_fg: d.link_fg,
            completion_bg: d.completion_bg,
            completion_fg: d.completion_fg,
            completion_border: d.completion_border,
            completion_selected_bg: d.completion_selected_bg,
            accent_bg: d.accent_bg,
            scrollbar_track: d.scrollbar_track,
            scrollbar_thumb: d.scrollbar_thumb,
            editor_active_background: d.editor_active_background,
            cursorline_bg: d.cursorline_bg,
            dap_stopped_bg: d.dap_stopped_bg,
            colorcolumn_bg: d.colorcolumn_bg,
            diff_added_bg: d.diff_added_bg,
            diff_removed_bg: d.diff_removed_bg,
            diff_changed_bg: d.diff_changed_bg,
            diff_padding_bg: d.diff_padding_bg,
            line_number_fg: d.line_number_fg,
            line_number_active_fg: d.line_number_active_fg,
            diagnostic_error: d.diagnostic_error,
            diagnostic_warning: d.diagnostic_warning,
            diagnostic_info: d.diagnostic_info,
            diagnostic_hint: d.diagnostic_hint,
            git_added: d.git_added,
            git_modified: d.git_modified,
            git_deleted: d.git_deleted,
            lightbulb: d.lightbulb,
            spell_error: d.spell_error,
            cursor: d.cursor,
            cursor_normal_alpha: d.cursor_normal_alpha,
            selection: d.selection,
            selection_alpha: d.selection_alpha,
            yank_highlight_bg: d.yank_highlight_bg,
            yank_highlight_alpha: d.yank_highlight_alpha,
            bracket_match_bg: d.bracket_match_bg,
            indent_guide_fg: d.indent_guide_fg,
            indent_guide_active_fg: d.indent_guide_active_fg,
            annotation_fg: d.annotation_fg,
            ghost_text_fg: d.ghost_text_fg,
            command_line_bg: d.command_line_bg,
            command_line_fg: d.command_line_fg,
            board_selected_card_bg: d.board_selected_card_bg,
            board_col_header_bg: d.board_col_header_bg,
            badge_running: d.badge_running,
            badge_passed: d.badge_passed,
            badge_warning: d.badge_warning,
            badge_blocked: d.badge_blocked,
            card_hint_bg: d.card_hint_bg,
            card_hint_fg: d.card_hint_fg,
        };
        assert_eq!(exhaustive, d);
    }

    /// The chart series palette must be reachable off any `Theme`,
    /// including one an app built field-by-field rather than by
    /// spreading `..Default::default()`. It is an accessor, not a
    /// field, precisely so that call shape keeps compiling —
    /// `exhaustive_literal_is_still_valid` above is the compile-time
    /// half of that guarantee (it is the literal `coord-tui`'s
    /// `light_palette` / `high_contrast_palette` / `solarized_palette`
    /// use, and a new `pub` field would fail it with `E0063`); this is
    /// the runtime half.
    #[test]
    fn chart_series_is_reachable_off_a_non_default_theme() {
        let themed = Theme {
            background: Color::rgb(250, 250, 250),
            foreground: Color::rgb(10, 10, 10),
            ..Theme::default()
        };

        assert_eq!(themed.chart_series(), Theme::default().chart_series());
        assert_eq!(themed.chart_series().len(), 6);
    }

    /// The six series colours must be mutually distinct — they are
    /// a *categorical* palette, so two equal entries would render two
    /// different chart series indistinguishable in the legend.
    #[test]
    fn chart_series_colours_are_mutually_distinct() {
        let series = Theme::default().chart_series();
        for (i, a) in series.iter().enumerate() {
            for (j, b) in series.iter().enumerate() {
                if i != j {
                    assert_ne!(
                        a, b,
                        "chart_series[{i}] and chart_series[{j}] are identical"
                    );
                }
            }
        }
    }

    // ── Text-selection highlight lift ───────────────────────────────────

    /// Reproduces the exact pre-shared literal — GTK/macOS painted
    /// `rgba(0.39, 0.58, 1.0, 0.30)` (float), and this is the one value
    /// every backend now reads instead of three independently hard-coded
    /// copies.
    #[test]
    fn text_selection_highlight_matches_the_pre_shared_literal() {
        assert_eq!(
            Theme::default().text_selection_highlight(),
            Color::rgba(99, 148, 255, 77)
        );
    }

    /// Translucent, like every other adopter of this shared look — a
    /// fully opaque highlight would hide the selected text underneath.
    #[test]
    fn text_selection_highlight_is_translucent() {
        let a = Theme::default().text_selection_highlight().a;
        assert!(a > 0 && a < 255);
    }

    /// A method, not a field (see the doc comment) — reachable off any
    /// `Theme` value, not just the default one, same shape as
    /// [`chart_series_is_reachable_off_a_non_default_theme`].
    #[test]
    fn text_selection_highlight_is_reachable_off_a_non_default_theme() {
        let themed = Theme {
            background: Color::rgb(250, 250, 250),
            foreground: Color::rgb(10, 10, 10),
            ..Theme::default()
        };
        assert_eq!(
            themed.text_selection_highlight(),
            Theme::default().text_selection_highlight()
        );
    }

    // ── Light default palette ───────────────────────────────────────────

    /// Every background-type field on [`Theme::light_default`] must read
    /// as light. This is the failure mode a dark `Theme::default()` leak
    /// produces: an app spreads `..Theme::default()` over a
    /// light `background`/`foreground` pair and every *other*
    /// background-type key stays dark. Asserting this on
    /// `light_default()` is what makes it a safe base for that spread.
    #[test]
    fn light_default_background_type_keys_are_light() {
        let t = Theme::light_default();
        let backgrounds = [
            ("background", t.background),
            ("tab_bar_bg", t.tab_bar_bg),
            ("tab_active_bg", t.tab_active_bg),
            ("surface_bg", t.surface_bg),
            ("selected_bg", t.selected_bg),
            ("inactive_selected_bg", t.inactive_selected_bg),
            ("header_bg", t.header_bg),
            ("hover_bg", t.hover_bg),
            ("input_bg", t.input_bg),
            ("selection_bg", t.selection_bg),
            ("completion_bg", t.completion_bg),
            ("completion_selected_bg", t.completion_selected_bg),
            ("scrollbar_track", t.scrollbar_track),
            ("editor_active_background", t.editor_active_background),
            ("cursorline_bg", t.cursorline_bg),
            ("colorcolumn_bg", t.colorcolumn_bg),
            ("diff_added_bg", t.diff_added_bg),
            ("diff_removed_bg", t.diff_removed_bg),
            ("diff_padding_bg", t.diff_padding_bg),
            ("command_line_bg", t.command_line_bg),
            ("board_selected_card_bg", t.board_selected_card_bg),
            ("board_col_header_bg", t.board_col_header_bg),
            ("card_hint_bg", t.card_hint_bg),
        ];
        for (name, c) in backgrounds {
            let l = c.luminance();
            assert!(
                l > 180.0,
                "{name} = {c:?} reads as dark (luminance {l:.1}) in the light palette"
            );
        }
    }

    /// Symmetric check on the text-ish fields: they must stay dark
    /// enough to read against the light backgrounds asserted above.
    #[test]
    fn light_default_foreground_type_keys_are_dark() {
        let t = Theme::light_default();
        let foregrounds = [
            ("foreground", t.foreground),
            ("tab_active_fg", t.tab_active_fg),
            ("surface_fg", t.surface_fg),
            ("header_fg", t.header_fg),
            ("muted_fg", t.muted_fg),
            ("query_fg", t.query_fg),
            ("hover_fg", t.hover_fg),
            ("completion_fg", t.completion_fg),
            ("line_number_fg", t.line_number_fg),
            ("line_number_active_fg", t.line_number_active_fg),
            ("command_line_fg", t.command_line_fg),
            ("cursor", t.cursor),
        ];
        for (name, c) in foregrounds {
            let l = c.luminance();
            assert!(
                l < 140.0,
                "{name} = {c:?} reads as light (luminance {l:.1}) — too low \
                 contrast against a light background"
            );
        }
    }

    /// Verifies that a light theme built from `light_default()` produces
    /// light colours for all selection and background-type keys, not dark
    /// leaks from spreading `..Theme::default()`.
    #[test]
    fn light_theme_built_from_light_default_does_not_leak_dark_keys() {
        let light = Theme {
            background: Color::rgb(255, 255, 255),
            foreground: Color::rgb(30, 30, 30),
            ..Theme::light_default()
        };
        assert!(
            light.inactive_selected_bg.luminance() > 180.0,
            "inactive_selected_bg leaked a dark default: {:?}",
            light.inactive_selected_bg
        );
        assert!(
            light.selected_bg.luminance() > 180.0,
            "selected_bg leaked a dark default: {:?}",
            light.selected_bg
        );

        // Negative control: the *old* dark `Theme::default()` spread
        // must still fail the same assertion — proving this test
        // actually distinguishes the two palettes rather than passing
        // unconditionally.
        let dark_leak = Theme {
            background: Color::rgb(255, 255, 255),
            foreground: Color::rgb(30, 30, 30),
            ..Theme::default()
        };
        assert!(
            dark_leak.inactive_selected_bg.luminance() < 180.0,
            "negative control: Theme::default()'s inactive_selected_bg should \
             still be dark ({:?}) — if this fails, the fixture changed",
            dark_leak.inactive_selected_bg
        );
    }

    /// `light_default()` is a genuinely distinct palette from
    /// `default()`, not an accidental alias — otherwise it would fix
    /// nothing.
    #[test]
    fn light_default_differs_from_dark_default() {
        assert_ne!(
            Theme::light_default().background,
            Theme::default().background
        );
        assert_ne!(
            Theme::light_default().inactive_selected_bg,
            Theme::default().inactive_selected_bg
        );
    }

    #[test]
    fn button_hover_bg_shifts_toward_accent_without_new_field() {
        let theme = Theme::default();
        let base = theme.surface_bg;
        let hovered = theme.button_hover_bg(base);
        assert_ne!(
            hovered, base,
            "hovering a button should visibly tint its resting background"
        );
    }

    #[test]
    fn button_pressed_bg_is_a_deeper_tint_than_hover() {
        let theme = Theme::default();
        let base = theme.surface_bg;
        let hovered = theme.button_hover_bg(base);
        let pressed = theme.button_pressed_bg(base);
        assert_ne!(pressed, hovered, "pressed must read differently from hover");
        // Both blend toward the same accent colour — pressed just goes
        // further, so its distance from `base` is strictly larger.
        let dist = |c: Color| -> i32 {
            (c.r as i32 - base.r as i32).abs()
                + (c.g as i32 - base.g as i32).abs()
                + (c.b as i32 - base.b as i32).abs()
        };
        assert!(
            dist(pressed) > dist(hovered),
            "pressed ({pressed:?}) should sit further from the resting colour \
             ({base:?}) than hover ({hovered:?})"
        );
    }

    #[test]
    fn button_danger_bg_tracks_error_fg_as_a_solid_fill_not_a_tint() {
        let theme = Theme::default();
        assert_eq!(theme.button_danger_bg(), theme.error_fg);
        assert_ne!(
            theme.button_danger_bg(),
            theme.danger_bg(),
            "a button's resting fill is a solid colour, not the subtle \
             background tint `danger_bg` blends for a banner/toast"
        );
    }

    #[test]
    fn button_warning_bg_tracks_warning_fg_as_a_solid_fill_not_a_tint() {
        let theme = Theme::default();
        assert_eq!(theme.button_warning_bg(), theme.warning_fg);
        assert_ne!(
            theme.button_warning_bg(),
            theme.warning_bg(),
            "a button's resting fill is a solid colour, not the subtle \
             background tint `warning_bg` blends for a banner/toast"
        );
    }

    #[test]
    fn button_danger_and_warning_bg_follow_a_custom_theme_override() {
        let theme = Theme {
            error_fg: Color::rgb(200, 10, 10),
            warning_fg: Color::rgb(200, 150, 10),
            ..Theme::default()
        };
        assert_eq!(theme.button_danger_bg(), Color::rgb(200, 10, 10));
        assert_eq!(theme.button_warning_bg(), Color::rgb(200, 150, 10));
    }

    #[test]
    fn button_success_bg_tracks_success_fg_as_a_solid_fill_not_a_tint() {
        let theme = Theme::default();
        assert_eq!(theme.button_success_bg(), theme.success_fg());
        assert_ne!(
            theme.button_success_bg(),
            theme.success_bg(),
            "a button's resting fill is a solid colour, not the subtle \
             background tint `success_bg` blends for a banner/toast"
        );
    }

    #[test]
    fn button_success_bg_follows_a_custom_git_added_override() {
        let theme = Theme {
            git_added: Color::rgb(10, 200, 10),
            ..Theme::default()
        };
        assert_eq!(theme.button_success_bg(), Color::rgb(10, 200, 10));
    }

    #[test]
    fn list_hover_bg_shifts_toward_foreground_without_new_field() {
        let theme = Theme::default();
        let base = theme.background;
        let hovered = theme.list_hover_bg(base);
        assert_ne!(
            hovered, base,
            "hovering a list row should visibly tint its resting background"
        );
        assert_ne!(
            hovered,
            theme.button_hover_bg(base),
            "a list row's hover tint is its own derivation, not a Button alias"
        );
    }

    #[test]
    fn list_pressed_bg_is_a_deeper_tint_than_hover() {
        let theme = Theme::default();
        let base = theme.background;
        let hovered = theme.list_hover_bg(base);
        let pressed = theme.list_pressed_bg(base);
        assert_ne!(pressed, hovered, "pressed must read differently from hover");
    }

    /// The family-agnostic fallback must match `list_hover_bg` exactly —
    /// it is the same derivation under a different name, not an
    /// independent (and therefore driftable) tint.
    #[test]
    fn leaf_hover_bg_matches_list_hover_bg() {
        let theme = Theme::default();
        let base = theme.background;
        assert_eq!(theme.leaf_hover_bg(base), theme.list_hover_bg(base));
    }

    /// Same proof as `leaf_hover_bg_matches_list_hover_bg`, for the
    /// pressed variant.
    #[test]
    fn leaf_pressed_bg_matches_list_pressed_bg() {
        let theme = Theme::default();
        let base = theme.background;
        assert_eq!(theme.leaf_pressed_bg(base), theme.list_pressed_bg(base));
    }

    /// `leaf_focus_fg` must track `focus_ring_color` (both derive from
    /// `accent_fg`) so a focused leaf's own accent never clashes with
    /// the keyboard-focus ring drawn around it.
    #[test]
    fn leaf_focus_fg_matches_focus_ring_color() {
        let theme = Theme::default();
        assert_eq!(theme.leaf_focus_fg(), theme.focus_ring_color());

        let theme = Theme {
            accent_fg: Color::rgb(255, 100, 0),
            ..Theme::default()
        };
        assert_eq!(theme.leaf_focus_fg(), Color::rgb(255, 100, 0));
    }

    #[test]
    fn row_alt_bg_tints_but_stays_weaker_than_hover() {
        let theme = Theme::default();
        let base = theme.background;
        let striped = theme.row_alt_bg(base);
        let hovered = theme.list_hover_bg(base);
        assert_ne!(
            striped, base,
            "a zebra-striped row should visibly tint its resting background"
        );
        assert_ne!(
            striped, hovered,
            "the stripe is a fainter, independent tint from the hover highlight \
             that paints on top of it"
        );
        let channel_delta = |c: Color| -> u32 {
            (c.r as i32 - base.r as i32).unsigned_abs()
                + (c.g as i32 - base.g as i32).unsigned_abs()
                + (c.b as i32 - base.b as i32).unsigned_abs()
        };
        assert!(
            channel_delta(striped) < channel_delta(hovered),
            "the stripe's tint away from the resting background must be weaker \
             than the hover tint's, not just a different colour"
        );
    }

    #[test]
    fn tree_hover_and_pressed_bg_match_list_s_derivation() {
        // `ListView` and `TreeView` share one row hover/pressed visual
        // language — see `Theme::tree_hover_bg`'s doc.
        let theme = Theme::default();
        let base = theme.background;
        assert_eq!(theme.tree_hover_bg(base), theme.list_hover_bg(base));
        assert_eq!(theme.tree_pressed_bg(base), theme.list_pressed_bg(base));
    }

    #[test]
    fn menu_item_hover_and_pressed_bg_match_list_s_derivation() {
        // `ContextMenu`/`MenuBar`/`Palette` popup rows share the same
        // hover/pressed visual language as `ListView` — see
        // `Theme::menu_item_hover_bg`'s doc.
        let theme = Theme::default();
        let base = theme.background;
        assert_eq!(theme.menu_item_hover_bg(base), theme.list_hover_bg(base));
        assert_eq!(
            theme.menu_item_pressed_bg(base),
            theme.list_pressed_bg(base)
        );
        assert_ne!(
            theme.menu_item_hover_bg(base),
            theme.menu_item_pressed_bg(base),
            "pressed must read differently from hover"
        );
    }

    // ── Success / warning / danger / info roles ──────────────────────────

    /// `success_fg` is a lossless alias for `git_added` — both default
    /// palettes already carry a themed green there, and a method with no
    /// backing field costs nothing in `exhaustive_theme_literal_still_compiles`.
    #[test]
    fn success_fg_tracks_git_added_on_both_default_themes() {
        for theme in [Theme::default(), Theme::light_default()] {
            assert_eq!(theme.success_fg(), theme.git_added);
        }
    }

    /// Every `*_bg` role is a visible tint of `background`, not an
    /// identical or fully-opaque-foreground colour — the "banner", not
    /// "solid block", shape every accessor's doc promises.
    #[test]
    fn severity_bg_roles_are_visible_tints_of_background_on_both_default_themes() {
        for theme in [Theme::default(), Theme::light_default()] {
            for (name, bg) in [
                ("success_bg", theme.success_bg()),
                ("danger_bg", theme.danger_bg()),
                ("warning_bg", theme.warning_bg()),
                ("info_bg", theme.info_bg()),
            ] {
                assert_ne!(
                    bg, theme.background,
                    "{name} must visibly tint the background, not equal it"
                );
            }
        }
    }

    /// `danger_bg`/`warning_bg`/`info_bg` each track a *different*
    /// existing field (`error_fg`/`warning_fg`/`accent_bg`) — asserting
    /// them mutually distinct on both default palettes catches an
    /// accessor accidentally wired to the wrong source field.
    #[test]
    fn severity_bg_roles_are_mutually_distinct() {
        for theme in [Theme::default(), Theme::light_default()] {
            let roles = [
                theme.success_bg(),
                theme.danger_bg(),
                theme.warning_bg(),
                theme.info_bg(),
            ];
            for (i, a) in roles.iter().enumerate() {
                for (j, b) in roles.iter().enumerate() {
                    if i != j {
                        assert_ne!(a, b, "severity bg role {i} and {j} must not collide");
                    }
                }
            }
        }
    }

    /// No new `Theme` field — every role is reachable off a value built
    /// with a `..Theme::default()` spread after overriding the fields it
    /// derives from, same shape as
    /// `chart_series_is_reachable_off_a_non_default_theme`. `success_fg`
    /// derives only from `git_added` (untouched below), so it must match
    /// the default exactly; `danger_bg` also derives from `background`
    /// (changed below), so it is checked against the hand-computed blend
    /// instead of the default's own value.
    #[test]
    fn severity_roles_are_reachable_off_a_non_default_theme() {
        let themed = Theme {
            background: Color::rgb(250, 250, 250),
            foreground: Color::rgb(10, 10, 10),
            ..Theme::default()
        };
        assert_eq!(themed.success_fg(), Theme::default().success_fg());
        assert_eq!(
            themed.danger_bg(),
            themed.background.blend(themed.error_fg, 0.25)
        );
    }

    /// An app that wants its own "success" colour, independent of its
    /// git-added marker, recolours `git_added` itself — there is no
    /// separate storage for `success_fg`/`success_bg` to miss. This is
    /// the override mechanism the module doc above describes.
    #[test]
    fn success_roles_follow_a_custom_git_added_override() {
        let theme = Theme {
            git_added: Color::rgb(10, 200, 10),
            ..Theme::default()
        };
        assert_eq!(theme.success_fg(), Color::rgb(10, 200, 10));
        assert_ne!(theme.success_bg(), Theme::default().success_bg());
    }

    /// Same override contract as `success_roles_follow_a_custom_git_added_override`,
    /// for `danger_bg`/`error_fg`.
    #[test]
    fn danger_bg_follows_a_custom_error_fg_override() {
        let theme = Theme {
            error_fg: Color::rgb(255, 0, 0),
            ..Theme::default()
        };
        assert_ne!(theme.danger_bg(), Theme::default().danger_bg());
    }

    // ── Title bar band fill ──────────────────────────────────────────────

    /// `title_bar_band_fill` is a lossless alias for `tab_bar_bg` on both
    /// built-in palettes — same derived-method contract as
    /// `tab_active_border_top`.
    #[test]
    fn title_bar_band_fill_tracks_tab_bar_bg_on_both_default_themes() {
        for theme in [Theme::default(), Theme::light_default()] {
            assert_eq!(theme.title_bar_band_fill(), theme.tab_bar_bg);
        }
    }

    /// A palette that recolours its tab bar gets a matching title-bar
    /// band for free — there is no independent storage to miss.
    #[test]
    fn title_bar_band_fill_follows_a_custom_tab_bar_bg_override() {
        let theme = Theme {
            tab_bar_bg: Color::rgb(10, 20, 30),
            ..Theme::default()
        };
        assert_eq!(theme.title_bar_band_fill(), Color::rgb(10, 20, 30));
    }

    /// Reachable off a value built field-by-field rather than via
    /// `..Default::default()` — same shape as
    /// `chart_series_is_reachable_off_a_non_default_theme`.
    #[test]
    fn title_bar_band_fill_is_reachable_off_a_non_default_theme() {
        let themed = Theme {
            background: Color::rgb(250, 250, 250),
            foreground: Color::rgb(10, 10, 10),
            ..Theme::default()
        };
        assert_eq!(themed.title_bar_band_fill(), themed.tab_bar_bg);
    }
}

/// Property tests: `from_vscode_json_str` parses arbitrary (foreign,
/// untrusted) file content — a VS Code theme is just a JSON file someone
/// downloaded — so it must degrade to `None` rather than panic on any
/// input whatsoever, not just the hand-picked fixtures above.
#[cfg(test)]
mod proptests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        /// No input string, however malformed, may panic — this is the
        /// crate's only exposure to a VS Code theme file, and a theme
        /// file is exactly the kind of thing a user downloads from a
        /// marketplace and hands to us without vetting it first.
        #[test]
        fn from_vscode_json_str_never_panics(s in ".{0,2000}") {
            let _ = Theme::from_vscode_json_str(&s);
        }

        /// Same, but seeded from bytes reinterpreted with `from_utf8_lossy`
        /// rather than `proptest`'s own (valid-UTF8-only) string strategy,
        /// so invalid/truncated multi-byte sequences — the shape a
        /// genuinely hostile or corrupted file would take — are covered
        /// too, not just well-formed-but-weird Unicode.
        #[test]
        fn from_vscode_json_str_never_panics_on_lossy_bytes(bytes in prop::collection::vec(any::<u8>(), 0..2000)) {
            let s = String::from_utf8_lossy(&bytes);
            let _ = Theme::from_vscode_json_str(&s);
        }

        /// A well-formed JSON object whose `colors` values are arbitrary
        /// strings (not necessarily valid `#rrggbb[aa]` hex) must still
        /// parse without panicking — `Color::from_hex` /
        /// `Color::try_from_hex_over` reject anything malformed by
        /// returning `None`, which `from_vscode_json_str` must tolerate
        /// per-key rather than aborting the whole theme.
        #[test]
        fn from_vscode_json_str_tolerates_garbage_colour_values(
            bg in ".{0,20}",
            fg in ".{0,20}",
            sel in ".{0,20}",
        ) {
            let json = serde_json::json!({
                "colors": {
                    "editor.background": bg,
                    "editor.foreground": fg,
                    "editor.selectionBackground": sel,
                }
            })
            .to_string();
            let _ = Theme::from_vscode_json_str(&json);
        }
    }
}
