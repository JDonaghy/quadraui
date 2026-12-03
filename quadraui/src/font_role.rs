//! Chrome-vs-editor font classification.
//!
//! "Which font does this primitive paint in?" is a property of the
//! *primitive*, not of the rasteriser — a tree is chrome on every
//! backend, a menu bar is chrome on every backend, an editor is not.
//! Each backend consults this classification at its `draw_*` call sites.
//!
//! [`ChromePrimitive`] is an explicit allow-list of 13 primitives a
//! backend's `draw_*`/`*_layout` method consults directly
//! (`&self.chrome_font` et al. — see the tree paint's
//! own comment for the call-site convention).
//!
//! The shared paint seam, [`crate::PaintSurface::surface_draw_text_run`]
//! (and its `_styled`/measure twins), sits one layer below that allow-list
//! and governs every other primitive — DataTable, Form, Toast,
//! Tooltip, Palette, Progress, Spinner, and more — that paints through it
//! without an explicit role. On the backends where that seam has been
//! inverted (macOS so far; GTK and Win-GUI in their own follow-up work),
//! the rule is: **every primitive paints in [`FontRole::Chrome`] unless it
//! is editor-class**. [`EditorClassPrimitive`] is the opt-out list: the
//! handful of primitives that genuinely need [`FontRole::Editor`], because
//! they render the user's actual code/content rather than host UI. A
//! primitive absent from both [`ChromePrimitive::ALL`] and
//! [`EditorClassPrimitive::ALL`] is chrome by default on an inverted
//! backend; [`ChromePrimitive`]'s allow-list role stops mattering for it
//! once that backend inverts, though the 13 listed primitives remain
//! correctly [`FontRole::Chrome`] either way.
//!
//! TUI is deliberately absent from this picture — a terminal cell grid
//! has one font by definition, so `FontRole` has nothing to say there
//! (`quadraui::tui` has no `ui_font` concept at all, and correctly so).
//!
//! ## Why this module is not under `primitives/`
//!
//! It classifies primitives; it isn't one. There is no `FontRole`
//! widget struct, no `*Layout`, no `hit_test`, no `Backend::draw_*`
//! entry point — the same test `crate::A11yInfo` is held to. Its
//! module would otherwise be counted as a 41st widget primitive by
//! `readme_truth.rs`'s `lib_doc_states_the_real_primitive_count` /
//! `root_readme_states_the_real_primitive_count`, which derive the
//! crate's advertised primitive count from `primitives/mod.rs`'s
//! `pub mod` list — making both docs claim a primitive that ships no
//! widget. Keep new cross-cutting policy modules at the crate root.

/// Which font a primitive paints in.
///
/// `Serialize`/`Deserialize` and `Default` are derived because the role
/// is also a *descriptor* field on the primitives that carry one
/// ([`crate::RichTextPopup::font_role`]), and descriptors must round-trip
/// through serde (`PRIMITIVE_RULES.md` rule 8). [`Self::Chrome`] is the
/// `Default`, matching this module's chrome-unless-editor-class rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum FontRole {
    /// The host chrome / UI font — [`crate::Backend::set_ui_font`].
    #[default]
    Chrome,
    /// The user's configured editor font — [`crate::Backend::set_editor_font`].
    Editor,
    /// An icon glyph painted beside chrome text, such as a tab's file icon.
    /// A backend whose rasteriser paints icons in a font of their own
    /// (GTK appends a Nerd Font fallback family to the chrome font)
    /// measures this role in that font, so a layout sized through
    /// [`crate::Backend::measure_text`] reserves the width the icon
    /// actually paints at. Everywhere else it is the chrome font.
    Icon,
    /// The chrome font at bold weight, such as a status-bar segment
    /// flagged `bold`. A layout measures bold chrome text in this role so
    /// its box matches the width the rasteriser paints it at. A backend
    /// whose text measurement does not distinguish weights (macOS)
    /// measures it as [`Self::Chrome`].
    ChromeBold,
}

/// Every primitive family with a `Backend::draw_*` entry point that
/// paints in the **chrome** font, on every pixel backend, by definition.
///
/// A primitive with several `draw_*`/`*_layout` entry points (e.g. the
/// data table's state-carrying and glyph-override variants, all of which
/// paint the same cell text) still gets exactly one variant here — the
/// font-role question has one answer per primitive, not per method.
///
/// `#[non_exhaustive]`: adding a primitive here is exactly the kind of
/// change downstream consumers never need to match on (see
/// `CLAUDE.md`'s public-API rules), and it keeps this enum growable
/// without a breaking change every time a backend gains a new
/// chrome-painting primitive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ChromePrimitive {
    Tree,
    List,
    MenuBar,
    ContextMenu,
    Dialog,
    /// Chrome by default, via plain [`crate::Backend::draw_rich_text_popup`].
    /// The one primitive in this list with a per-call escape hatch:
    /// [`crate::Backend::draw_rich_text_popup_with_font_role`] lets a
    /// caller paint an individual popup instance in
    /// [`FontRole::Editor`] instead (editor-content hovers), without
    /// changing this primitive's default classification or breaking
    /// [`Self::font_role`]'s "every `ChromePrimitive` is `Chrome`"
    /// invariant for the plain entry point.
    RichTextPopup,
    CommandCenter,
    MultiSectionView,
    SidebarPanel,
    StatusBar,
    ActivityBar,
    Toolbar,
    TabBar,
}

impl ChromePrimitive {
    /// Every classified chrome primitive.
    pub const ALL: [ChromePrimitive; 13] = [
        ChromePrimitive::Tree,
        ChromePrimitive::List,
        ChromePrimitive::MenuBar,
        ChromePrimitive::ContextMenu,
        ChromePrimitive::Dialog,
        ChromePrimitive::RichTextPopup,
        ChromePrimitive::CommandCenter,
        ChromePrimitive::MultiSectionView,
        ChromePrimitive::SidebarPanel,
        ChromePrimitive::StatusBar,
        ChromePrimitive::ActivityBar,
        ChromePrimitive::Toolbar,
        ChromePrimitive::TabBar,
    ];

    /// Every [`ChromePrimitive`] is [`FontRole::Chrome`] by construction
    /// — membership in this enum *is* the classification (see the
    /// module doc). This accessor exists so call sites read intent
    /// (`primitive.font_role() == FontRole::Chrome`) instead of an
    /// unnamed fact, and so a future primitive whose role needs to be
    /// context-dependent has a real match arm to grow instead of a new
    /// backend reinventing the question from scratch.
    pub const fn font_role(self) -> FontRole {
        FontRole::Chrome
    }

    /// Short, stable name for diagnostics (conformance-test failure
    /// messages, debug output) — not for parsing.
    pub const fn name(self) -> &'static str {
        match self {
            ChromePrimitive::Tree => "tree",
            ChromePrimitive::List => "list",
            ChromePrimitive::MenuBar => "menu_bar",
            ChromePrimitive::ContextMenu => "context_menu",
            ChromePrimitive::Dialog => "dialog",
            ChromePrimitive::RichTextPopup => "rich_text_popup",
            ChromePrimitive::CommandCenter => "command_center",
            ChromePrimitive::MultiSectionView => "multi_section_view",
            ChromePrimitive::SidebarPanel => "sidebar_panel",
            ChromePrimitive::StatusBar => "status_bar",
            ChromePrimitive::ActivityBar => "activity_bar",
            ChromePrimitive::Toolbar => "toolbar",
            ChromePrimitive::TabBar => "tab_bar",
        }
    }
}

impl std::fmt::Display for ChromePrimitive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// Every primitive that paints in [`FontRole::Editor`] on a backend where
/// chrome is the default for everything else (see the module doc) — the
/// opt-out list. Each of these renders the user's actual code or terminal
/// content, not host UI chrome, so it has to track
/// [`crate::Backend::set_editor_font`] rather than
/// [`crate::Backend::set_ui_font`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum EditorClassPrimitive {
    Editor,
    Terminal,
    DiffView,
    /// Unlike every other member of this list, [`crate::TextDisplay`]'s
    /// editor-font painting is **opt-in**, not unconditional:
    /// [`crate::TextDisplay::monospace`] defaults to `false`, so a plain
    /// display paints in [`FontRole::Chrome`] like prose, and only a
    /// `monospace: true` instance paints through the editor-font surface
    /// this list otherwise names unconditionally. This variant still
    /// names the call site (`macos::backend`'s `EditorSurface`
    /// construction for `TextDisplay`), not a claim that every instance
    /// paints [`FontRole::Editor`] — see [`crate::TextDisplay::font_role`].
    TextDisplay,
    Minimap,
    CommandLine,
}

impl EditorClassPrimitive {
    /// Every editor-class primitive.
    ///
    /// Intended to be walked by the same cross-backend conformance
    /// scenario [`ChromePrimitive::ALL`]'s doc describes — asserting
    /// [`FontRole::Editor`] for each of these and [`FontRole::Chrome`]
    /// for everything else a backend paints.
    pub const ALL: [EditorClassPrimitive; 6] = [
        EditorClassPrimitive::Editor,
        EditorClassPrimitive::Terminal,
        EditorClassPrimitive::DiffView,
        EditorClassPrimitive::TextDisplay,
        EditorClassPrimitive::Minimap,
        EditorClassPrimitive::CommandLine,
    ];

    /// Every [`EditorClassPrimitive`] is [`FontRole::Editor`] by
    /// construction — the editor-class twin of
    /// [`ChromePrimitive::font_role`].
    pub const fn font_role(self) -> FontRole {
        FontRole::Editor
    }

    /// Short, stable name for diagnostics — not for parsing. Mirrors
    /// [`ChromePrimitive::name`].
    pub const fn name(self) -> &'static str {
        match self {
            EditorClassPrimitive::Editor => "editor",
            EditorClassPrimitive::Terminal => "terminal",
            EditorClassPrimitive::DiffView => "diff_view",
            EditorClassPrimitive::TextDisplay => "text_display",
            EditorClassPrimitive::Minimap => "minimap",
            EditorClassPrimitive::CommandLine => "command_line",
        }
    }
}

impl std::fmt::Display for EditorClassPrimitive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_chrome_primitive_is_chrome() {
        for p in ChromePrimitive::ALL {
            assert_eq!(p.font_role(), FontRole::Chrome, "{p}");
        }
    }

    #[test]
    fn all_has_no_duplicates() {
        let mut seen = std::collections::HashSet::new();
        for p in ChromePrimitive::ALL {
            assert!(
                seen.insert(p),
                "duplicate entry in ChromePrimitive::ALL: {p}"
            );
        }
    }

    #[test]
    fn name_round_trips_through_display() {
        for p in ChromePrimitive::ALL {
            assert_eq!(p.to_string(), p.name());
        }
    }

    #[test]
    fn every_editor_class_primitive_is_editor() {
        for p in EditorClassPrimitive::ALL {
            assert_eq!(p.font_role(), FontRole::Editor, "{p}");
        }
    }

    #[test]
    fn editor_class_all_has_no_duplicates() {
        let mut seen = std::collections::HashSet::new();
        for p in EditorClassPrimitive::ALL {
            assert!(
                seen.insert(p),
                "duplicate entry in EditorClassPrimitive::ALL: {p}"
            );
        }
    }

    #[test]
    fn editor_class_name_round_trips_through_display() {
        for p in EditorClassPrimitive::ALL {
            assert_eq!(p.to_string(), p.name());
        }
    }
}
