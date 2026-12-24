//! [`View`]: the per-viewport state for displaying a [`crate::Document`] —
//! selections, scroll position, viewport size and the [`crate::Keymap`]
//! currently driving it — plus [`Editor`], which owns every document and
//! view by id so several views can show the same document and stay
//! consistent under edits made through any of them.
//!
//! Modelled on vimcode's `Window { buffer_id, view }` (`src/core/window.rs`,
//! `src/core/view.rs`): a window there is a `View` here, and
//! `Window::buffer_id` is [`View::document`].
//!
//! [`folds`] and [`wrap`] carry vimcode's fold-region and soft-wrap
//! bookkeeping onto `View` — per-viewport display state, same as scroll
//! position, that several views on one document don't have to share.

mod editor;
pub mod folds;
pub mod wrap;

pub use editor::Editor;
pub use folds::FoldRegion;
pub use wrap::{row_index_for, VisualRow};

use quadraui_text::Selections;

use crate::keymap::Keymap;

/// Opaque id for one open [`crate::Document`], unique within the
/// [`Editor`] that minted it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DocumentId(pub(crate) u64);

/// Opaque id for one [`View`], unique within the [`Editor`] that minted
/// it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ViewId(pub(crate) u64);

/// A viewport onto one [`crate::Document`]: its own [`Selections`], scroll
/// position, viewport size, and the [`Keymap`] currently driving it.
///
/// Several `View`s may name the same [`DocumentId`] — [`Editor::handle_key`]
/// re-maps every other view on the same document by the edits one view's
/// keymap just made, so each keeps pointing at the same text.
pub struct View {
    pub(crate) document: DocumentId,
    pub(crate) selections: Selections,
    /// First row shown in the viewport, as an index into
    /// [`wrap::visible_rows`] — a display row, not a buffer line. The two
    /// coincide exactly while nothing is wrapped or folded.
    pub(crate) scroll_top: usize,
    pub(crate) scroll_left: usize,
    pub(crate) viewport_rows: usize,
    pub(crate) viewport_cols: usize,
    pub(crate) keymap: Box<dyn Keymap>,
    /// The engine's own name for its current mode (vim's `"Normal"`,
    /// `"Insert"`, …), reflected here by [`quadraui_text::Effect::ModeChanged`]'s
    /// default handling — a host reads it without knowing which keymap
    /// produced it. Empty until the keymap reports a mode at least once.
    pub(crate) mode_label: String,
    /// Closed fold regions, sorted by `start` — see the [`folds`] module.
    pub(crate) folds: Vec<FoldRegion>,
    /// Every fold region ever defined for this view, open or closed — see
    /// [`Self::close_fold`].
    pub(crate) fold_defs: Vec<FoldRegion>,
    /// `'wrap'`/`editor.wordWrap`: soft-wrap lines longer than
    /// [`Self::viewport_cols`] instead of scrolling horizontally.
    pub(crate) wrap: bool,
    /// `'linebreak'`: when [`Self::wrap`] is also on, prefer breaking a
    /// soft-wrapped line at a word boundary at or before the wrap column
    /// over splitting mid-word. No-op when `wrap` is off.
    pub(crate) linebreak: bool,
}

impl View {
    pub(crate) fn new(document: DocumentId, keymap: Box<dyn Keymap>) -> Self {
        Self {
            document,
            selections: Selections::default(),
            scroll_top: 0,
            scroll_left: 0,
            viewport_rows: 24,
            viewport_cols: 80,
            keymap,
            mode_label: String::new(),
            folds: Vec::new(),
            fold_defs: Vec::new(),
            wrap: false,
            linebreak: false,
        }
    }

    pub fn document(&self) -> DocumentId {
        self.document
    }

    pub fn selections(&self) -> &Selections {
        &self.selections
    }

    pub fn set_selections(&mut self, selections: Selections) {
        self.selections = selections;
    }

    /// First display row shown in the viewport — an index into
    /// [`Self::visible_rows`], equal to a buffer line only while nothing
    /// is wrapped or folded.
    pub fn scroll_top(&self) -> usize {
        self.scroll_top
    }

    pub fn scroll_left(&self) -> usize {
        self.scroll_left
    }

    /// Sets the first visible display row ([`Self::scroll_top`]) and
    /// column directly — a host's own scrollbar drag or mouse wheel,
    /// outside any keymap's own grammar.
    pub fn set_scroll(&mut self, top: usize, left: usize) {
        self.scroll_top = top;
        self.scroll_left = left;
    }

    pub fn viewport_size(&self) -> (usize, usize) {
        (self.viewport_rows, self.viewport_cols)
    }

    /// Sets the viewport size in (rows, cols) — a host calls this on
    /// resize; motions that read it (`PageUp`/`PageDown`, …) see the new
    /// size on their next call.
    pub fn set_viewport_size(&mut self, rows: usize, cols: usize) {
        self.viewport_rows = rows;
        self.viewport_cols = cols;
    }

    /// The keymap currently driving this view, by its [`Keymap::name`] —
    /// `"vim"` or `"vscode"` for this crate's own adapters.
    pub fn keymap_name(&self) -> &'static str {
        self.keymap.name()
    }

    /// Swaps which [`Keymap`] drives this view, keeping [`Self::selections`]
    /// exactly as it was — the vim <-> VS Code runtime switch. The new
    /// keymap starts with no chord/count/mode state of its own; it reads
    /// this view's current selections on its very first [`Keymap::handle_key`]
    /// call.
    ///
    /// This swap alone never calls the outgoing keymap's [`Keymap::detach`],
    /// since a bare `View` has no [`crate::Document`] to apply its closing
    /// effects to. A caller driving this view through a document (almost
    /// every host) should swap through [`crate::Editor::set_keymap`]
    /// instead, which does call it — otherwise a vim Insert session's open
    /// undo group is left open for good.
    pub fn set_keymap(&mut self, keymap: Box<dyn Keymap>) {
        self.keymap = keymap;
    }

    /// The active keymap's own name for its current mode, as last
    /// reported by [`quadraui_text::Effect::ModeChanged`] — empty until it
    /// reports one.
    pub fn mode_label(&self) -> &str {
        &self.mode_label
    }

    /// Whether the active keymap's next key would continue an
    /// in-progress multi-key command or count prefix rather than start a
    /// fresh one — see [`Keymap::has_pending_normal_input`].
    pub fn has_pending_normal_input(&self) -> bool {
        self.keymap.has_pending_normal_input()
    }

    /// `name`'s current content in the active keymap's own register
    /// store — see [`Keymap::register`].
    pub fn register(&self, name: char) -> Option<(String, bool)> {
        self.keymap.register(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::VsCodeKeymap;
    use quadraui_edit::HostContext;

    #[test]
    fn a_fresh_view_starts_at_a_single_cursor() {
        let view = View::new(
            DocumentId(0),
            Box::new(VsCodeKeymap::new(HostContext::default())),
        );
        assert_eq!(view.selections().len(), 1);
        assert!(view.selections().primary().is_cursor());
        assert_eq!(view.keymap_name(), "vscode");
    }

    #[test]
    fn register_delegates_to_the_active_keymap() {
        let view = View::new(
            DocumentId(0),
            Box::new(VsCodeKeymap::new(HostContext::default())),
        );
        assert_eq!(view.register('"'), None);
    }
}
