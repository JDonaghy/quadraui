//! Keymap-driven single-line editing for [`super::CellGrid`]'s inline
//! editor — the single-line configuration of `quadraui-editor`'s
//! `Editor`/`Keymap` machinery, the same `Document`/`View`/`Keymap`
//! types [`crate::app::EditorWidget`] drives a whole buffer through,
//! used here with exactly one line and no undo-group bookkeeping beyond
//! what [`quadraui_editor::Editor`] already does for free.
//!
//! [`KeymapEditSession`] is the whole of it: open one document seeded
//! with the cell's current text, one view onto it driven by whichever
//! [`quadraui_editor::Keymap`] [`super::CellGrid::edit_keymap`] named,
//! and read [`Self::text`]/[`Self::cursor_and_anchor`] back after every
//! key into the same byte-offset shape [`super::CellEditState`] already
//! uses — so nothing downstream of the edit (painting, the wire
//! schema) needs to know a `Keymap` was ever involved.
//!
//! # Host key-intercept contract
//!
//! A host embedding this (quadracalc's formula bar, say, while its own
//! "point mode" is open) sometimes needs to act on a key itself instead
//! of handing it to the keymap — an arrow key during point mode inserts
//! a cell reference rather than moving the text caret. [`Self::handle_key`]
//! is the *only* entry point that feeds a key to the underlying
//! [`quadraui_editor::Keymap`]; a host that intercepts a key skips that
//! call for it entirely and instead edits the buffer directly through
//! [`Self::insert_at_cursor`] (or [`Self::replace_range`], when the span
//! to replace isn't the session's current selection — a reference the
//! host inserted earlier, say, after the caret has moved on), which goes
//! straight to the [`quadraui_editor::Document`] and moves the selection
//! itself, bypassing the keymap completely.
//!
//! That distinction matters because [`quadraui_editor::Keymap::handle_key`]
//! is also where vim's mode, pending count/chord and `.` register live.
//! Calling it for a key the host already handled would both consume
//! state the *next real* key needed (a pending count swallowed by a key
//! vim never saw as part of that chord) and teach the dot register the
//! wrong thing to repeat. Skipping the call avoids both: an edit made
//! through [`Self::insert_at_cursor`]/[`Self::replace_range`] is
//! invisible to the keymap, so its mode/count/dot-register state carries
//! on exactly as if the intercepted key had never been pressed — see this
//! module's test
//! `a_host_intercepted_key_does_not_reach_the_keymap_or_desync_its_pending_state`.
//!
//! A host must check [`Self::has_pending_normal_input`] before deciding
//! to intercept a key and skip `handle_key` for it: while it answers
//! `true` the keymap is mid-chord (vim's `d` waiting for its motion, a
//! pending count), and stealing that key would both strand the chord and
//! swallow the key it needed next — the host should let `handle_key` see
//! it instead, same as any other key, and only resume intercepting once
//! the chord has resolved.

use crate::event::Key;
use crate::types::Modifiers;
use quadraui_editor::{Document, DocumentId, Editor, EditorHost, Keymap, UndoKind, ViewId};
use quadraui_text::{Edit, Pos, Selection, Selections};

use std::ops::Range;

use crate::behaviour::text_edit::col_to_byte;

/// The byte offset in `text` the `col`-th character (not byte) starts
/// at — [`col_to_byte`]'s own inverse, needed because
/// [`super::CellEditState::cursor`]/`selection_anchor` are byte offsets
/// but [`quadraui_text::Pos::col`] counts characters.
fn byte_to_col(text: &str, byte: usize) -> usize {
    text[..byte.min(text.len())].chars().count()
}

/// An [`EditorHost`] with every verb at its no-op default: this session
/// never reaches a real clipboard, save target or cross-file jump of its
/// own — [`super::CellGrid`] has none of those either, and
/// [`quadraui_editor::Editor`]'s own in-process clipboard fallback
/// already makes copy/paste work with no host integration at all.
pub(crate) struct NoHost;

impl EditorHost for NoHost {}

/// A live [`quadraui_editor::Editor`] session backing one
/// [`super::CellGrid::editing`] edit, single line, no wrap — see the
/// module doc.
pub(crate) struct KeymapEditSession {
    editor: Editor,
    view: ViewId,
    doc: DocumentId,
    cell: (usize, usize),
}

impl KeymapEditSession {
    /// Opens a fresh session for `cell`, seeded with `text` and a
    /// cursor/selection-anchor at the given *byte* offsets (the same
    /// shape [`super::CellEditState`] carries) — the state a
    /// newly-started or just-reassigned edit already has, converted into
    /// `quadraui_editor`'s own char-column [`Pos`]s.
    pub(crate) fn new(
        cell: (usize, usize),
        text: &str,
        cursor: usize,
        selection_anchor: Option<usize>,
        keymap: Box<dyn Keymap>,
    ) -> Self {
        let mut editor = Editor::new();
        let doc = editor.open_document(text, UndoKind::Linear);
        let view = editor.new_view(doc, keymap);
        let head = Pos::new(0, byte_to_col(text, cursor));
        let anchor = selection_anchor.map_or(head, |b| Pos::new(0, byte_to_col(text, b)));
        if let Some(v) = editor.view_mut(view) {
            v.set_selections(Selections::single(Selection::new(anchor, head)));
        }
        Self {
            editor,
            view,
            doc,
            cell,
        }
    }

    /// The `(row, col)` this session was opened for — [`super::CellGrid`]
    /// rebuilds a fresh session whenever the active edit moves to a
    /// different cell, rather than feeding a different cell's keys into
    /// a stale one.
    pub(crate) fn cell(&self) -> (usize, usize) {
        self.cell
    }

    fn document(&self) -> &Document {
        self.editor
            .document(self.doc)
            .expect("session's own document is always open")
    }

    /// The buffer's current text — always one line.
    pub(crate) fn text(&self) -> String {
        self.document().text()
    }

    /// The caret and (if a selection is active) anchor, as byte offsets
    /// into [`Self::text`] — the shape [`super::CellEditState`] stores.
    pub(crate) fn cursor_and_anchor(&self) -> (usize, Option<usize>) {
        let text = self.text();
        let Some(view) = self.editor.view(self.view) else {
            return (0, None);
        };
        let sel = *view.selections().primary();
        let cursor = col_to_byte(&text, sel.head.col);
        let anchor = if sel.is_cursor() {
            None
        } else {
            Some(col_to_byte(&text, sel.anchor.col))
        };
        (cursor, anchor)
    }

    /// The active [`Keymap`]'s own mode name, `""` until it reports one
    /// — see [`quadraui_editor::View::mode_label`]. Exposed to a host
    /// through [`super::CellGrid::edit_keymap_mode_label`], since this
    /// type itself is crate-private.
    pub(crate) fn mode_label(&self) -> &str {
        self.editor
            .view(self.view)
            .map(quadraui_editor::View::mode_label)
            .unwrap_or("")
    }

    /// Whether [`Self::mode_label`] names a mode a host should treat as
    /// "nothing to leave" — empty (a non-modal keymap, or a modal one
    /// that hasn't reported a mode yet) or `"Normal"`. A second `Escape`
    /// in this state has nothing left to step back out of, so
    /// [`super::CellGrid`] cancels the edit outright instead of calling
    /// [`Self::handle_key`] with it.
    pub(crate) fn is_base_mode(&self) -> bool {
        let mode = self.mode_label();
        mode.is_empty() || mode.eq_ignore_ascii_case("normal")
    }

    /// Whether the next key would continue an in-progress chord or count
    /// rather than start a fresh one — see the module doc's "Host
    /// key-intercept contract". A host must not intercept a key (skip
    /// [`Self::handle_key`] for it) while this answers `true`.
    pub(crate) fn has_pending_normal_input(&self) -> bool {
        self.editor
            .view(self.view)
            .is_some_and(quadraui_editor::View::has_pending_normal_input)
    }

    /// Feeds one key to the active [`Keymap`] — the only way a key ever
    /// reaches it; see the module doc's "Host key-intercept contract" for
    /// the alternative, [`Self::insert_at_cursor`]. Effects the keymap's
    /// own default handling doesn't recognise are dropped: this session
    /// has no clipboard, save target or cross-file jump of its own (see
    /// [`NoHost`]).
    pub(crate) fn handle_key(&mut self, key: Key, mods: Modifiers) {
        self.editor
            .handle_key(&mut NoHost, self.view, key.into(), mods.into());
    }

    /// Inserts `text` at the caret, replacing the active selection first
    /// if one exists — a host's own edit made *without* going through
    /// [`Self::handle_key`], so it never reaches the [`Keymap`] at all.
    /// See the module doc's "Host key-intercept contract". The caret
    /// lands right after the inserted text, any selection collapsed.
    ///
    /// A thin wrapper over [`Self::replace_range`]'s general byte range,
    /// scoped to the session's *current* selection — see that method for
    /// the case where the host names a different range instead.
    pub(crate) fn insert_at_cursor(&mut self, text: &str) {
        let Some(view) = self.editor.view(self.view) else {
            return;
        };
        let sel = view.selections().primary().range();
        let doc_text = self.text();
        let start = col_to_byte(&doc_text, sel.start.col);
        let end = col_to_byte(&doc_text, sel.end.col);
        self.replace_range(start..end, text);
    }

    /// Replaces the *byte* range `range` of [`Self::text`] with `text`,
    /// without reaching the [`Keymap`] at all — the general form of
    /// [`Self::insert_at_cursor`], for a host that needs to replace a
    /// span other than the session's current selection (quadracalc's
    /// point mode extending a cell reference it inserted earlier, after
    /// the caret has already moved past it). The caret lands right after
    /// the replacement, any selection collapsed. Out-of-bounds offsets in
    /// `range` are clamped to [`Self::text`]'s length, same as
    /// [`crate::behaviour::text_edit::col_to_byte`]'s own callers expect.
    pub(crate) fn replace_range(&mut self, range: Range<usize>, text: &str) {
        let doc_text = self.text();
        let start = Pos::new(0, byte_to_col(&doc_text, range.start));
        let end = Pos::new(0, byte_to_col(&doc_text, range.end));
        let Some(doc) = self.editor.document_mut(self.doc) else {
            return;
        };
        if start != end {
            let _ = doc.apply(Edit::delete(quadraui_text::Range::new(start, end)));
        }
        let _ = doc.apply(Edit::insert(start, text));
        let new_col = start.col + text.chars().count();
        if let Some(view) = self.editor.view_mut(self.view) {
            view.set_selections(Selections::cursor(Pos::new(0, new_col)));
        }
    }
}

/// Which [`Keymap`] [`super::CellGrid::edit_keymap`] drives the inline
/// editor through, when configured — `None` (the default) keeps the
/// grid's own bespoke single-line editor
/// ([`crate::behaviour::text_edit::handle_flat_edit_event`]) exactly as
/// it was.
///
/// `#[non_exhaustive]`: a future variant (e.g. an emacs-style keymap)
/// must not be a breaking change for a `match` that already has a
/// wildcard arm — see `CLAUDE.md`'s *Downstream consumers* section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub enum CellEditKeymap {
    /// `quadraui_editor::VimKeymap` — modal: Normal/Insert/Visual, `.`
    /// repeat, counts and registers, single line.
    Vim,
    /// `quadraui_editor::VsCodeKeymap` — non-modal, always inserting.
    VsCode,
}

impl CellEditKeymap {
    pub(crate) fn build(self) -> Box<dyn Keymap> {
        match self {
            CellEditKeymap::Vim => Box::new(quadraui_editor::VimKeymap::new(Default::default())),
            CellEditKeymap::VsCode => {
                Box::new(quadraui_editor::VsCodeKeymap::new(Default::default()))
            }
        }
    }
}

/// [`super::CellGridState`]'s slot for the live [`KeymapEditSession`]
/// backing the active edit when [`super::CellGrid::edit_keymap`] is
/// configured — `None` whenever no such edit is in progress.
///
/// A session holds a boxed [`Keymap`] trait object with its own
/// mode/count/dot-register state, none of which has a meaningful notion
/// of equality or of surviving a clone — [`PartialEq`]/[`Eq`] below treat
/// every slot as interchangeable, and [`Clone`] always produces an empty
/// one, so [`super::CellGridState`] can keep deriving both without this
/// one field forcing it to compare or carry engine internals it was
/// never meant to.
#[derive(Default)]
pub struct KeymapEditSlot(pub(super) Option<KeymapEditSession>);

impl Clone for KeymapEditSlot {
    fn clone(&self) -> Self {
        Self(None)
    }
}

impl std::fmt::Debug for KeymapEditSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("KeymapEditSlot")
            .field(&self.0.is_some())
            .finish()
    }
}

impl PartialEq for KeymapEditSlot {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl Eq for KeymapEditSlot {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::NamedKey;
    use quadraui_editor::VimKeymap;

    fn vim_session(text: &str, cursor: usize) -> KeymapEditSession {
        KeymapEditSession::new(
            (0, 0),
            text,
            cursor,
            None,
            Box::new(VimKeymap::new(Default::default())),
        )
    }

    #[test]
    fn a_fresh_session_starts_in_vims_default_normal_mode() {
        let session = vim_session("hello", 5);
        assert!(session.is_base_mode());
        assert_eq!(session.text(), "hello");
    }

    #[test]
    fn i_enters_insert_and_typing_inserts_at_the_caret() {
        let mut session = vim_session("", 0);
        session.handle_key(Key::Char('i'), Modifiers::default());
        assert!(!session.is_base_mode());
        session.handle_key(Key::Char('x'), Modifiers::default());
        session.handle_key(Key::Char('y'), Modifiers::default());
        assert_eq!(session.text(), "xy");
        assert_eq!(session.cursor_and_anchor(), (2, None));
    }

    #[test]
    fn escape_from_insert_returns_to_normal_without_cancelling() {
        let mut session = vim_session("", 0);
        session.handle_key(Key::Char('i'), Modifiers::default());
        session.handle_key(Key::Char('x'), Modifiers::default());
        assert!(!session.is_base_mode());
        session.handle_key(Key::Named(NamedKey::Escape), Modifiers::default());
        assert!(session.is_base_mode());
        assert_eq!(session.text(), "x");
    }

    #[test]
    fn cw_changes_the_word_under_the_caret() {
        let mut session = vim_session("hello world", 0);
        session.handle_key(Key::Char('c'), Modifiers::default());
        session.handle_key(Key::Char('w'), Modifiers::default());
        assert!(!session.is_base_mode(), "cw enters Insert");
        session.handle_key(Key::Char('h'), Modifiers::default());
        session.handle_key(Key::Char('i'), Modifiers::default());
        session.handle_key(Key::Named(NamedKey::Escape), Modifiers::default());
        assert_eq!(session.text(), "hi world");
    }

    #[test]
    fn u_undoes_the_last_change() {
        // Normal mode's cursor sits *on* a character, never one past the
        // last one — col 4 is "o", the last character of "hello".
        let mut session = vim_session("hello", 4);
        session.handle_key(Key::Char('x'), Modifiers::default());
        assert_eq!(session.text(), "hell");
        session.handle_key(Key::Char('u'), Modifiers::default());
        assert_eq!(session.text(), "hello");
    }

    #[test]
    fn a_pending_chord_is_reported_so_a_host_knows_not_to_intercept() {
        let mut session = vim_session("hello world", 0);
        session.handle_key(Key::Char('d'), Modifiers::default());
        assert!(session.has_pending_normal_input());
        session.handle_key(Key::Char('w'), Modifiers::default());
        assert!(!session.has_pending_normal_input());
        assert_eq!(session.text(), "world");
    }

    #[test]
    fn a_host_intercepted_key_does_not_reach_the_keymap_or_desync_its_pending_state() {
        // A formula bar: the user has typed "=" and is now in Insert mode
        // (quadracalc's own point-mode scenario), when an arrow key
        // should insert a cell reference rather than move the caret.
        let mut session = vim_session("", 0);
        session.handle_key(Key::Char('i'), Modifiers::default());
        session.handle_key(Key::Char('='), Modifiers::default());
        assert_eq!(session.text(), "=");
        assert!(!session.has_pending_normal_input());

        // The host intercepts the arrow key itself instead of calling
        // `handle_key` with it.
        session.insert_at_cursor("A1");
        assert_eq!(session.text(), "=A1");
        assert_eq!(session.cursor_and_anchor(), (3, None));

        // The keymap never saw that key: still in Insert, with no
        // pending state it never consumed, so plain typing continues
        // exactly where the host left it.
        assert!(!session.is_base_mode(), "still in Insert");
        assert!(!session.has_pending_normal_input());
        session.handle_key(Key::Char('+'), Modifiers::default());
        assert_eq!(session.text(), "=A1+");
    }

    #[test]
    fn insert_at_cursor_replaces_an_active_selection() {
        let mut session = KeymapEditSession::new(
            (0, 0),
            "hello world",
            0,
            Some(5),
            Box::new(VimKeymap::new(Default::default())),
        );
        session.insert_at_cursor("HELLO");
        assert_eq!(session.text(), "HELLO world");
        assert_eq!(session.cursor_and_anchor(), (5, None));
    }

    #[test]
    fn replace_range_targets_an_explicit_span_not_the_current_selection() {
        // The caret sits right after "A1" with no selection active — a
        // span `insert_at_cursor` has no way to reach, since it only ever
        // acts on the current selection/caret. `replace_range` still
        // reaches it by naming the byte range directly, the quadracalc
        // point-mode scenario of extending a reference it inserted
        // earlier.
        let mut session = vim_session("=A1", 3);
        session.replace_range(1..3, "A1:B2");
        assert_eq!(session.text(), "=A1:B2");
        assert_eq!(session.cursor_and_anchor(), (6, None));
    }

    #[test]
    fn mode_label_is_readable_without_going_through_the_keymap() {
        let mut session = vim_session("", 0);
        assert!(session.is_base_mode(), "fresh session starts in Normal");
        session.handle_key(Key::Char('i'), Modifiers::default());
        assert!(!session.mode_label().is_empty());
        assert!(!session.is_base_mode());
    }
}
