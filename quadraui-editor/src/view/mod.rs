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

use std::cell::RefCell;

use quadraui_text::{Pos, Selections};

use crate::keymap::Keymap;
use wrap::WrapCache;

/// Opaque id for one open [`crate::Document`], unique within the
/// [`Editor`] that minted it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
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
    /// The keymap [`Self::set_keymap`] most recently displaced, kept so a
    /// later switch back to a keymap of the same [`Keymap::name`] resumes
    /// its own cross-call state (a vim macro recording, local/global
    /// marks, the dot-repeat register) instead of starting over fresh —
    /// see [`Self::set_keymap`]. `None` until the first switch.
    pub(crate) parked_keymap: Option<Box<dyn Keymap>>,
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
    /// Whether this view has an undo group open that spans more than the
    /// one `handle_key_stepped`/`step_replay` call that opened it — held
    /// across a `has_pending_replay` stretch (a macro or dot-repeat
    /// replay) in `crate::view::Editor` so every key it plays back commits
    /// as one undo step instead of one per key. `false` once that
    /// stretch's last step closes it, or once nothing is replaying.
    pub(crate) replay_undo_open: bool,
    /// [`wrap::visible_rows`]'s own memo of the plan it last built for
    /// this view — see the [`wrap`] module's own doc comment. Interior
    /// mutability: every caller only ever holds `&View`, never `&mut
    /// View`, to build this (it sits alongside reading the cursor
    /// position/scroll for a paint or a motion, not a state change of
    /// its own).
    pub(crate) wrap_cache: RefCell<WrapCache>,
    /// Every key chord [`Keymap::last_key_outcome`] reported as
    /// [`quadraui_text::KeyOutcome::Unhandled`] for this view since
    /// [`Editor::take_unhandled_keys`] was last called, in the order
    /// they were dispatched — [`Editor::drive_view_keymap`] is the one
    /// place that appends to this, so a typed key, a mapping's own
    /// `Rhs::Keys` replay and a macro/dot-repeat replay step all report
    /// here the same way.
    pub(crate) unhandled_keys: Vec<Vec<(quadraui_text::Key, quadraui_text::Modifiers)>>,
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
            parked_keymap: None,
            mode_label: String::new(),
            folds: Vec::new(),
            fold_defs: Vec::new(),
            wrap: false,
            linebreak: false,
            replay_undo_open: false,
            wrap_cache: RefCell::new(WrapCache::default()),
            unhandled_keys: Vec::new(),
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

    /// This view's own current [`Keymap::indent_settings`] — the
    /// `shiftwidth`/`tabstop`/`expandtab` a host's re-indenter (vim's
    /// `=`, driven through [`crate::Document::reindent_lines`]) builds
    /// its [`crate::indent::IndentSettings`] from, kept in step with
    /// whichever keymap `:set`'s own options through, the same way
    /// [`Self::keymap_name`] is.
    pub fn indent_settings(&self) -> crate::keymap::VimHostContext {
        self.keymap.indent_settings()
    }

    /// Tells this view's [`Keymap`] about an undo step a host committed on
    /// its own, outside [`Keymap::handle_key`] — a re-indent driven by
    /// [`crate::Document::reindent_lines`] from outside vim's own `=`
    /// dispatch (the neutral [`Self::indent_settings`] caller's own menu
    /// action, say), the same way [`crate::Editor::run_command_line`]
    /// reports an ex command's edit. `target` is where `u` on that step
    /// should land the cursor — see [`Keymap::note_host_undo_step`].
    pub fn note_host_undo_step(&mut self, target: Pos) {
        self.keymap.note_host_undo_step(target);
    }

    /// Swaps which [`Keymap`] drives this view, keeping [`Self::selections`]
    /// exactly as it was — the vim <-> VS Code runtime switch. `keymap` is
    /// only actually installed when no [`Self::parked_keymap`] of the same
    /// [`Keymap::name`] exists yet; otherwise the parked one (with its own
    /// cross-call state — a vim macro recording, local/global marks, the
    /// dot-repeat register — intact from before it was last displaced) is
    /// resumed instead, and `keymap` itself is dropped unused. Either way,
    /// the keymap this call displaces is parked for next time. A fresh
    /// `keymap` built the same way on every switch (as
    /// [`crate::keymap::KeymapCommand`]'s own host-side callers do) is
    /// therefore only ever a placeholder for "switch to this named
    /// keymap", not what actually ends up driving the view past the first
    /// switch to it.
    ///
    /// This swap alone never calls the outgoing keymap's [`Keymap::detach`],
    /// since a bare `View` has no [`crate::Document`] to apply its closing
    /// effects to. A caller driving this view through a document (almost
    /// every host) should swap through [`crate::Editor::set_keymap`]
    /// instead, which does call it — otherwise a vim Insert session's open
    /// undo group is left open for good.
    pub fn set_keymap(&mut self, keymap: Box<dyn Keymap>) {
        let incoming_name = keymap.name();
        let outgoing = std::mem::replace(&mut self.keymap, keymap);
        if let Some(resumed) = self
            .parked_keymap
            .take_if(|parked| parked.name() == incoming_name)
        {
            self.keymap = resumed;
        }
        self.parked_keymap = Some(outgoing);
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

    /// Tells the active keymap about a jump the host made itself from
    /// `from` to `to` in this view's document — see
    /// [`Keymap::record_jump`].
    pub fn record_jump(&mut self, from: Pos, to: Pos) {
        self.keymap.record_jump(from, to);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::VsCodeKeymap;
    use quadraui_edit::HostContext;
    use quadraui_text::RegisterStore;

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

    /// Switching away from a keymap and back to one of the same name
    /// resumes the *same* instance rather than whatever fresh one the
    /// caller happened to build for the switch back — see
    /// [`View::set_keymap`]'s own doc for why this matters (a vim macro
    /// recording, local/global marks, the dot-repeat register).
    #[test]
    fn switching_back_to_a_keymap_resumes_the_parked_instance_not_a_fresh_one() {
        use crate::keymap::{VimHostContext, VimKeymap};
        use quadraui_text::{Key, Modifiers};

        let mut view = View::new(
            DocumentId(0),
            Box::new(VimKeymap::new(VimHostContext::default())),
        );
        // `qa` starts recording into macro register `a` — cross-call vim
        // engine state that a fresh `VimEngine` would not have.
        let mut doc = crate::document::Document::from_text("", crate::document::UndoKind::Linear);
        let mut regs = crate::registers::Registers::new();
        view.keymap.handle_key(
            Key::Char('q'),
            Modifiers::default(),
            &mut doc,
            &mut view.selections,
            &mut regs,
        );
        view.keymap.handle_key(
            Key::Char('a'),
            Modifiers::default(),
            &mut doc,
            &mut view.selections,
            &mut regs,
        );
        view.set_keymap(Box::new(VsCodeKeymap::new(HostContext::default())));
        assert_eq!(view.keymap_name(), "vscode");

        // Switching back with a *brand new* `VimKeymap` must resume the
        // parked one (still mid-recording) instead of this placeholder.
        view.set_keymap(Box::new(VimKeymap::new(VimHostContext::default())));
        assert_eq!(view.keymap_name(), "vim");
        view.keymap.handle_key(
            Key::Char('q'),
            Modifiers::default(),
            &mut doc,
            &mut view.selections,
            &mut regs,
        );
        // Stopping the recording and reading the register back proves the
        // resumed engine is the one that was recording, not a fresh one
        // (which would have nothing in `a` at all).
        assert_eq!(regs.get_register('a'), Some((String::new(), false)));
    }
}
