//! [`Editor`]: owns every [`Document`](crate::Document) and [`View`] by
//! id, plus the registers and global marks they share, and drives
//! [`crate::Keymap`]'s default effect handling so a host doesn't have to
//! — the piece that makes this crate drop-in rather than a kit of parts a
//! host has to wire up itself.

use std::collections::HashMap;

use quadraui_text::{Effect, Key, Modifiers, Pos, Selection, Selections};

use super::{DocumentId, View, ViewId};
use crate::document::marks::shift_pos_for_edit;
use crate::document::{Document, UndoKind};
use crate::host::EditorHost;
use crate::keymap::Keymap;
use crate::registers::{GlobalMarks, Registers};

/// Owns every open [`Document`] and [`View`] by id. Several views may
/// name the same document; [`Self::handle_key`] keeps them consistent by
/// re-mapping every other view on a document by the edits one view's
/// keymap just made.
#[derive(Default)]
pub struct Editor {
    documents: HashMap<DocumentId, Document>,
    views: HashMap<ViewId, View>,
    registers: Registers,
    global_marks: GlobalMarks,
    /// In-process clipboard fallback — see [`crate::EditorHost::clipboard_get`].
    local_clipboard: Option<(String, bool)>,
    next_document: u64,
    next_view: u64,
}

impl Editor {
    pub fn new() -> Self {
        Self::default()
    }

    /// Opens a new document seeded with `text`, returning its id.
    pub fn open_document(&mut self, text: &str, kind: UndoKind) -> DocumentId {
        let id = DocumentId(self.next_document);
        self.next_document += 1;
        self.documents.insert(id, Document::from_text(text, kind));
        id
    }

    pub fn document(&self, id: DocumentId) -> Option<&Document> {
        self.documents.get(&id)
    }

    pub fn document_mut(&mut self, id: DocumentId) -> Option<&mut Document> {
        self.documents.get_mut(&id)
    }

    /// Opens a new view onto `document`, driven by `keymap`, returning its
    /// id. `document` must already be open (from [`Self::open_document`]).
    pub fn new_view(&mut self, document: DocumentId, keymap: Box<dyn Keymap>) -> ViewId {
        let id = ViewId(self.next_view);
        self.next_view += 1;
        self.views.insert(id, View::new(document, keymap));
        id
    }

    pub fn view(&self, id: ViewId) -> Option<&View> {
        self.views.get(&id)
    }

    pub fn view_mut(&mut self, id: ViewId) -> Option<&mut View> {
        self.views.get_mut(&id)
    }

    pub fn registers(&self) -> &Registers {
        &self.registers
    }

    pub fn registers_mut(&mut self) -> &mut Registers {
        &mut self.registers
    }

    pub fn global_marks(&self) -> &GlobalMarks {
        &self.global_marks
    }

    pub fn global_marks_mut(&mut self) -> &mut GlobalMarks {
        &mut self.global_marks
    }

    /// The in-process clipboard's current contents, if any — the same
    /// fallback [`Self::handle_key`]'s own `Effect::ClipboardGet` handling
    /// reads when a host's [`EditorHost::clipboard_get`] answers `None`.
    /// A caller driving copy/cut/paste directly rather than through a
    /// keymap's key grammar (`quadraui::app::EditorWidget`'s own
    /// keymap-neutral `copy`/`cut`/`paste`) reads and writes through this
    /// pair instead of synthesizing the key a keymap would see.
    pub fn clipboard(&self) -> Option<(String, bool)> {
        self.local_clipboard.clone()
    }

    /// Sets the in-process clipboard directly — the write half of
    /// [`Self::clipboard`]. The same effect handling [`Self::handle_key`]
    /// runs sets this same field for a key-driven copy/cut.
    pub fn set_clipboard(&mut self, text: String, linewise: bool) {
        self.local_clipboard = Some((text, linewise));
    }

    /// Persists `view`'s document through `host` — a host's own save
    /// shortcut calls this directly; no `Effect` triggers it (see
    /// [`crate::EditorHost::save`]).
    pub fn save(&mut self, host: &mut dyn EditorHost, view: ViewId) {
        let Some(doc_id) = self.views.get(&view).map(|v| v.document) else {
            return;
        };
        let Some(doc) = self.documents.get(&doc_id) else {
            return;
        };
        host.save(doc_id, &doc.text());
    }

    /// Handles one key for `view`: syncs the keymap's own viewport state
    /// from [`View::scroll_top`]/[`View::viewport_size`] (see
    /// [`Keymap::sync_viewport`]) before, runs the key through that
    /// view's keymap, copies [`Keymap::scroll_top`] back into the view
    /// after (so a vim `zt`/`zz`/`zb`/`Ctrl-D`/… has somewhere visible to
    /// land, and the view's scroll position survives a mouse wheel or
    /// scrollbar drag that moved it independently in between keys),
    /// re-maps every other view on the same document by whatever edits
    /// were made, then applies the host's default handling for every
    /// `Effect` the keymap returned. Returns whichever effects default
    /// handling didn't recognise, for a host that wants to act on them
    /// itself.
    pub fn handle_key(
        &mut self,
        host: &mut dyn EditorHost,
        view: ViewId,
        key: Key,
        mods: Modifiers,
    ) -> Vec<Effect> {
        let effects = self.drive_keymap(view, |v, doc| {
            let (rows, _) = v.viewport_size();
            v.keymap.sync_viewport(v.scroll_top, rows);
            let effects = v.keymap.handle_key(key, mods, doc, &mut v.selections);
            if let Some(top) = v.keymap.scroll_top() {
                v.scroll_top = top;
            }
            effects
        });
        self.propagate_edits(view);
        self.apply_effects(host, view, effects)
    }

    /// Swaps which [`Keymap`] drives `view`, keeping its [`View::selections`]
    /// exactly as [`View::set_keymap`] does, but first calls the outgoing
    /// keymap's [`Keymap::detach`] and applies whatever it returns through
    /// the same default handling as [`Self::handle_key`] — closing a vim
    /// Insert session's open undo group before the swap, so
    /// [`Document::undo`]/[`Document::redo`] keep working for every view on
    /// the document afterwards. Also clears [`View::mode_label`]: the
    /// outgoing keymap's last reported mode means nothing once a different
    /// keymap starts driving the view. Returns whichever effects default
    /// handling didn't recognise, same as [`Self::handle_key`].
    pub fn set_keymap(
        &mut self,
        host: &mut dyn EditorHost,
        view: ViewId,
        keymap: Box<dyn Keymap>,
    ) -> Vec<Effect> {
        let Some(detach_effects) = self.views.get_mut(&view).map(|v| v.keymap.detach()) else {
            return Vec::new();
        };
        let unhandled = self.apply_effects(host, view, detach_effects);
        if let Some(v) = self.views.get_mut(&view) {
            v.set_keymap(keymap);
            v.mode_label.clear();
        }
        unhandled
    }

    /// Runs `f` — a call into `view`'s keymap ([`Keymap::handle_key`] or
    /// [`Keymap::paste`]) — with the document's undo group held open around
    /// it, closing exactly as wide as `f` made it. Any `Effect::UndoGroupBegin`/
    /// `Effect::UndoGroupEnd` `f` itself returns is applied *before* this
    /// wrapper's own close, so it nests inside: an edit made before a
    /// keymap emits its own `UndoGroupBegin` (vim's `o`/`O`, which inserts
    /// the new line before `begin_session` returns the effect) still lands
    /// in the same undo step as what follows, and a keymap's own group
    /// that stays open past this one call (vim's Insert mode, across many
    /// `handle_key` calls) keeps the document's group depth above zero
    /// because this wrapper only ever removes the one level it itself
    /// added. Returns every other effect `f` returned, unchanged.
    fn drive_keymap(
        &mut self,
        view_id: ViewId,
        f: impl FnOnce(&mut View, &mut Document) -> Vec<Effect>,
    ) -> Vec<Effect> {
        self.with_document(view_id, |doc| doc.begin_undo_group());
        let effects = {
            let Editor {
                views, documents, ..
            } = self;
            match views.get_mut(&view_id) {
                Some(v) => match documents.get_mut(&v.document) {
                    Some(doc) => f(v, doc),
                    None => Vec::new(),
                },
                None => Vec::new(),
            }
        };
        let mut remaining = Vec::with_capacity(effects.len());
        for effect in effects {
            match effect {
                Effect::UndoGroupBegin => {
                    self.with_document(view_id, |doc| doc.begin_undo_group());
                }
                Effect::UndoGroupEnd => {
                    self.with_document(view_id, |doc| doc.end_undo_group());
                }
                other => remaining.push(other),
            }
        }
        self.with_document(view_id, |doc| doc.end_undo_group());
        remaining
    }

    /// Re-maps every other view on `from_view`'s document by the edits
    /// [`Document::take_pending_edits`] has accumulated since the last
    /// call, draining it either way.
    fn propagate_edits(&mut self, from_view: ViewId) {
        let Some(document) = self.views.get(&from_view).map(|v| v.document) else {
            return;
        };
        let Some(doc) = self.documents.get_mut(&document) else {
            return;
        };
        let edits = doc.take_pending_edits();
        if edits.is_empty() {
            return;
        }
        for (id, other) in self.views.iter_mut() {
            if *id == from_view || other.document != document {
                continue;
            }
            for edit in &edits {
                other.selections.map(|sel| {
                    Selection::new(
                        shift_pos_for_edit(sel.anchor, edit),
                        shift_pos_for_edit(sel.head, edit),
                    )
                });
            }
        }
    }

    /// After an undo/redo jump (a whole-snapshot restore, not a replayed
    /// edit — [`Document::take_pending_edits`] records none of it), clamps
    /// every view on the same document back into the restored content
    /// instead of leaving a selection pointing past its new end.
    fn clamp_views_to_document(&mut self, document: DocumentId) {
        let Some(doc) = self.documents.get(&document) else {
            return;
        };
        let line_count = doc.line_count();
        let clamp = |pos: Pos| -> Pos {
            let line = pos.line.min(line_count.saturating_sub(1));
            let col = pos.col.min(doc.line(line).map_or(0, |l| l.chars().count()));
            Pos::new(line, col)
        };
        for view in self.views.values_mut().filter(|v| v.document == document) {
            view.selections
                .map(|sel| Selection::new(clamp(sel.anchor), clamp(sel.head)));
        }
    }

    fn apply_effects(
        &mut self,
        host: &mut dyn EditorHost,
        view_id: ViewId,
        effects: Vec<Effect>,
    ) -> Vec<Effect> {
        let mut unhandled = Vec::new();
        for effect in effects {
            match effect {
                Effect::UndoGroupBegin => {
                    self.with_document(view_id, |doc| doc.begin_undo_group());
                }
                Effect::UndoGroupEnd => {
                    self.with_document(view_id, |doc| doc.end_undo_group());
                }
                Effect::Undo { count } => {
                    for _ in 0..count {
                        self.with_document(view_id, |doc| doc.undo());
                    }
                    if let Some(document) = self.views.get(&view_id).map(|v| v.document) {
                        self.clamp_views_to_document(document);
                    }
                }
                Effect::Redo { count } => {
                    for _ in 0..count {
                        self.with_document(view_id, |doc| doc.redo());
                    }
                    if let Some(document) = self.views.get(&view_id).map(|v| v.document) {
                        self.clamp_views_to_document(document);
                    }
                }
                Effect::ClipboardSet { text, linewise } => {
                    self.local_clipboard = Some((text.clone(), linewise));
                    host.clipboard_set(text, linewise);
                }
                Effect::ClipboardGet => {
                    let clip = host
                        .clipboard_get()
                        .or_else(|| self.local_clipboard.clone());
                    if let Some((text, linewise)) = clip {
                        let paste_effects = self.drive_keymap(view_id, |v, doc| {
                            v.keymap.paste(&text, linewise, doc, &mut v.selections)
                        });
                        self.propagate_edits(view_id);
                        unhandled.extend(self.apply_effects(host, view_id, paste_effects));
                    }
                }
                Effect::Message(text) => host.message(text),
                Effect::ModeChanged(name) => {
                    if let Some(v) = self.views.get_mut(&view_id) {
                        v.mode_label = name;
                    }
                }
                Effect::HostCommand(name, args) => host.unknown_command(name, args),
                Effect::Jump { file, pos } => self.handle_jump(host, view_id, file, pos),
                other => unhandled.push(other),
            }
        }
        unhandled
    }

    fn with_document<R>(
        &mut self,
        view_id: ViewId,
        f: impl FnOnce(&mut Document) -> R,
    ) -> Option<R> {
        let doc_id = self.views.get(&view_id)?.document;
        self.documents.get_mut(&doc_id).map(f)
    }

    fn handle_jump(
        &mut self,
        host: &mut dyn EditorHost,
        view_id: ViewId,
        file: Option<String>,
        pos: Pos,
    ) {
        if file.is_none() {
            if let Some(v) = self.views.get_mut(&view_id) {
                v.selections = Selections::cursor(pos);
            }
            return;
        }
        if let Some(doc_id) = host.jump(file, pos) {
            if self.documents.contains_key(&doc_id) {
                if let Some(v) = self.views.get_mut(&view_id) {
                    v.document = doc_id;
                    v.selections = Selections::cursor(pos);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::{VimHostContext, VimKeymap, VsCodeHostContext, VsCodeKeymap};
    use quadraui_text::{NamedKey, Selection};

    struct NullHost;
    impl EditorHost for NullHost {}

    fn ctrl() -> Modifiers {
        Modifiers {
            ctrl: true,
            ..Modifiers::default()
        }
    }

    #[test]
    fn two_views_on_one_document_stay_consistent_under_an_edit_from_either() {
        let mut editor = Editor::new();
        let doc = editor.open_document("hello world", UndoKind::Linear);
        let a = editor.new_view(
            doc,
            Box::new(VsCodeKeymap::new(VsCodeHostContext::default())),
        );
        let b = editor.new_view(
            doc,
            Box::new(VsCodeKeymap::new(VsCodeHostContext::default())),
        );

        // View A selects "hello"; view B's cursor sits at the end of the
        // document before view A cuts its selection out.
        editor
            .view_mut(a)
            .unwrap()
            .set_selections(Selections::single(Selection::new(
                Pos::new(0, 0),
                Pos::new(0, 5),
            )));
        editor
            .view_mut(b)
            .unwrap()
            .set_selections(Selections::cursor(Pos::new(0, 11)));

        let mut host = NullHost;
        editor.handle_key(&mut host, a, Key::Char('x'), ctrl());

        assert_eq!(editor.document(doc).unwrap().text(), " world");
        // View B's cursor, untouched directly, must have shifted left by
        // 5 to stay on the same character it was on before A's cut.
        assert_eq!(
            editor.view(b).unwrap().selections().primary().head,
            Pos::new(0, 6)
        );
        // View A's own cursor collapses to where the cut text used to
        // start.
        assert_eq!(
            editor.view(a).unwrap().selections().primary().head,
            Pos::new(0, 0)
        );
    }

    #[test]
    fn handle_key_syncs_the_views_scroll_top_with_vims_own_scroll_commands() {
        let mut editor = Editor::new();
        let text = (0..50)
            .map(|n| format!("line {n}"))
            .collect::<Vec<_>>()
            .join("\n");
        let doc = editor.open_document(&text, UndoKind::Linear);
        let view = editor.new_view(doc, Box::new(VimKeymap::new(VimHostContext::default())));
        editor.view_mut(view).unwrap().set_viewport_size(10, 80);
        let mut host = NullHost;

        // A mouse wheel (or scrollbar drag) moves the view's own
        // `scroll_top` independently of any key the keymap sees; the
        // cursor (line 25) stays inside the window it scrolled to
        // (rows 20-29).
        editor.view_mut(view).unwrap().set_scroll(20, 0);
        editor
            .view_mut(view)
            .unwrap()
            .set_selections(Selections::cursor(Pos::new(25, 0)));

        // `H` must read the view's real scroll position, not whatever
        // `VimEngine` last set for itself (which starts at `0`) — landing
        // on the window's first line, `20`.
        editor.handle_key(&mut host, view, Key::Char('H'), Modifiers::default());
        assert_eq!(
            editor.view(view).unwrap().selections().primary().head.line,
            20
        );

        // `zz` moves the engine's own viewport; the view's `scroll_top`
        // must reflect it afterwards, not stay frozen where the wheel
        // last left it — centering line 20 in a 10-row window lands at
        // 16.
        editor.handle_key(&mut host, view, Key::Char('z'), Modifiers::default());
        editor.handle_key(&mut host, view, Key::Char('z'), Modifiers::default());
        assert_eq!(editor.view(view).unwrap().scroll_top(), 16);
    }

    #[test]
    fn switching_a_views_keymap_preserves_its_cursor() {
        let mut editor = Editor::new();
        let doc = editor.open_document("hello world", UndoKind::Linear);
        let view = editor.new_view(
            doc,
            Box::new(VsCodeKeymap::new(VsCodeHostContext::default())),
        );
        let mut host = NullHost;

        editor.handle_key(&mut host, view, Key::Named(NamedKey::Right), ctrl());
        assert_eq!(
            editor.view(view).unwrap().selections().primary().head,
            Pos::new(0, 6)
        );

        editor
            .view_mut(view)
            .unwrap()
            .set_keymap(Box::new(VimKeymap::new(VimHostContext::default())));
        assert_eq!(editor.view(view).unwrap().keymap_name(), "vim");
        // The cursor survives the switch itself, before the new keymap
        // has even handled a key.
        assert_eq!(
            editor.view(view).unwrap().selections().primary().head,
            Pos::new(0, 6)
        );

        // `x` under vim deletes the character the cursor landed on
        // ('w' in "world"), proving the vim engine picked up that exact
        // position rather than resetting to (0, 0).
        editor.handle_key(&mut host, view, Key::Char('x'), Modifiers::default());
        assert_eq!(editor.document(doc).unwrap().text(), "hello orld");
    }

    #[test]
    fn clipboard_set_then_get_round_trips_through_the_in_process_fallback() {
        let mut editor = Editor::new();
        let doc = editor.open_document("hello world", UndoKind::Linear);
        let a = editor.new_view(
            doc,
            Box::new(VsCodeKeymap::new(VsCodeHostContext::default())),
        );
        let mut host = NullHost;

        // Select the whole first word, copy, move to the end, paste.
        editor
            .view_mut(a)
            .unwrap()
            .set_selections(Selections::single(Selection::new(
                Pos::new(0, 0),
                Pos::new(0, 5),
            )));
        editor.handle_key(&mut host, a, Key::Char('c'), ctrl());
        editor
            .view_mut(a)
            .unwrap()
            .set_selections(Selections::cursor(Pos::new(0, 11)));
        editor.handle_key(&mut host, a, Key::Char('v'), ctrl());

        assert_eq!(editor.document(doc).unwrap().text(), "hello worldhello");
    }

    #[test]
    fn clipboard_accessor_reads_a_key_driven_copy_and_feeds_a_direct_paste() {
        let mut editor = Editor::new();
        let doc = editor.open_document("hello world", UndoKind::Linear);
        let a = editor.new_view(
            doc,
            Box::new(VsCodeKeymap::new(VsCodeHostContext::default())),
        );
        let mut host = NullHost;
        editor
            .view_mut(a)
            .unwrap()
            .set_selections(Selections::single(Selection::new(
                Pos::new(0, 0),
                Pos::new(0, 5),
            )));
        // A key-driven `Ctrl+C` fills the same clipboard `Editor::clipboard`
        // reads directly — a caller bypassing the keymap (undo/redo/cut/
        // copy/paste called straight through this API instead of a
        // synthesized key) sees exactly what a keymap-driven copy left.
        editor.handle_key(&mut host, a, Key::Char('c'), ctrl());
        assert_eq!(editor.clipboard(), Some(("hello".to_string(), false)));

        // `Editor::set_clipboard` is the other direction: a caller setting
        // the clipboard directly is visible to a later key-driven paste.
        editor.set_clipboard("bye".to_string(), false);
        assert_eq!(editor.clipboard(), Some(("bye".to_string(), false)));
    }

    #[test]
    fn undo_clamps_a_sibling_views_cursor_back_into_the_restored_document() {
        let mut editor = Editor::new();
        let doc = editor.open_document("hi", UndoKind::Linear);
        let a = editor.new_view(
            doc,
            Box::new(VsCodeKeymap::new(VsCodeHostContext::default())),
        );
        let b = editor.new_view(
            doc,
            Box::new(VsCodeKeymap::new(VsCodeHostContext::default())),
        );
        let mut host = NullHost;

        editor
            .view_mut(a)
            .unwrap()
            .set_selections(Selections::cursor(Pos::new(0, 2)));
        editor
            .view_mut(b)
            .unwrap()
            .set_selections(Selections::cursor(Pos::new(0, 2)));
        editor
            .document_mut(doc)
            .unwrap()
            .apply(quadraui_text::Edit::insert(Pos::new(0, 0), "abcdef"))
            .unwrap();
        assert_eq!(editor.document(doc).unwrap().text(), "abcdefhi");

        let unhandled = editor.apply_effects(&mut host, a, vec![Effect::Undo { count: 1 }]);
        assert!(unhandled.is_empty());
        assert_eq!(editor.document(doc).unwrap().text(), "hi");
        // Both views' cursors must land inside the two-character document,
        // not at column 2 of a line that no longer has one.
        assert!(editor.view(a).unwrap().selections().primary().head.col <= 2);
        assert!(editor.view(b).unwrap().selections().primary().head.col <= 2);
    }

    /// `ofoo<Esc>` opens a new line *before* the session's `UndoGroupBegin`
    /// effect is even returned (`quadraui-vim`'s `open_line`), so a single
    /// `Document::undo()` must remove the new line and the typed text
    /// together, the way one vim `u` would.
    #[test]
    fn vim_open_line_then_escape_undoes_as_one_step() {
        let mut editor = Editor::new();
        let doc = editor.open_document("hi", UndoKind::Linear);
        let view = editor.new_view(doc, Box::new(VimKeymap::new(VimHostContext::default())));
        let mut host = NullHost;

        for key in [
            Key::Char('o'),
            Key::Char('f'),
            Key::Char('o'),
            Key::Char('o'),
            Key::Named(NamedKey::Escape),
        ] {
            editor.handle_key(&mut host, view, key, Modifiers::default());
        }
        assert_eq!(editor.document(doc).unwrap().text(), "hi\nfoo");

        assert!(editor.document_mut(doc).unwrap().undo());
        assert_eq!(
            editor.document(doc).unwrap().text(),
            "hi",
            "one undo must remove the whole o/type/Esc session, not just the typed text"
        );
    }

    /// A VS Code paste over a non-empty selection
    /// (`EditEngine::paste`, reached through `Effect::ClipboardGet`)
    /// deletes the selection then inserts the clipboard text as two
    /// separate `Edit`s. Both must land in the same undo step, or undoing
    /// a paste only reverses half of it.
    #[test]
    fn vscode_paste_over_a_selection_undoes_as_one_step() {
        let mut editor = Editor::new();
        let doc = editor.open_document("hello world", UndoKind::Linear);
        let view = editor.new_view(
            doc,
            Box::new(VsCodeKeymap::new(VsCodeHostContext::default())),
        );
        let mut host = NullHost;

        // Copy "world" onto the clipboard, then paste it over "hello".
        editor
            .view_mut(view)
            .unwrap()
            .set_selections(Selections::single(Selection::new(
                Pos::new(0, 6),
                Pos::new(0, 11),
            )));
        editor.handle_key(&mut host, view, Key::Char('c'), ctrl());
        editor
            .view_mut(view)
            .unwrap()
            .set_selections(Selections::single(Selection::new(
                Pos::new(0, 0),
                Pos::new(0, 5),
            )));
        editor.handle_key(&mut host, view, Key::Char('v'), ctrl());
        assert_eq!(editor.document(doc).unwrap().text(), "world world");

        assert!(editor.document_mut(doc).unwrap().undo());
        assert_eq!(
            editor.document(doc).unwrap().text(),
            "hello world",
            "one undo must restore the selection's original text, not leave it half-pasted"
        );
    }

    #[test]
    fn switching_keymaps_mid_vim_insert_closes_the_open_undo_group() {
        let mut editor = Editor::new();
        let doc = editor.open_document("hi", UndoKind::Linear);
        let view = editor.new_view(doc, Box::new(VimKeymap::new(VimHostContext::default())));
        let mut host = NullHost;

        editor.handle_key(&mut host, view, Key::Char('i'), Modifiers::default());
        editor.handle_key(&mut host, view, Key::Char('x'), Modifiers::default());
        assert_eq!(editor.document(doc).unwrap().text(), "xhi");

        // Switching away from vim mid-Insert must close the session's open
        // undo group — otherwise `Document::group_depth` stays above zero
        // and every later undo/redo on this document (from any view) keeps
        // failing, forever.
        editor.set_keymap(
            &mut host,
            view,
            Box::new(VsCodeKeymap::new(VsCodeHostContext::default())),
        );
        assert_eq!(editor.view(view).unwrap().keymap_name(), "vscode");

        assert!(editor.document_mut(doc).unwrap().undo());
        assert_eq!(editor.document(doc).unwrap().text(), "hi");
    }
}
