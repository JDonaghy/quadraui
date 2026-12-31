//! [`Editor`]: owns every [`Document`](crate::Document) and [`View`] by
//! id, plus the registers and global marks they share, and drives
//! [`crate::Keymap`]'s default effect handling so a host doesn't have to
//! — the piece that makes this crate drop-in rather than a kit of parts a
//! host has to wire up itself.

use std::collections::HashMap;

use quadraui_text::{Edit, Effect, Key, Modifiers, Pos, Selection, Selections, TextBuffer};

use super::{DocumentId, View, ViewId};
use crate::document::marks::shift_pos_for_edit;
use crate::document::{Document, UndoKind};
use crate::ex::{execute_line_with_registers, ExState};
use crate::host::EditorHost;
use crate::keymap::mapping::{MapMode, MappingTable, Resolution, Rhs};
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
    /// Every [`Edit`] [`Self::finish_edit`] has drained from some
    /// document's own [`Document::take_pending_edits`] since
    /// [`Self::take_last_edits`] was last called, across every document
    /// and view this [`Editor`] owns, in the order they were made. A host
    /// with no per-key view of its own to resync (`quadraui::app::EditorWidget`,
    /// wrapping exactly one view) drains this after every
    /// [`Self::handle_key`]/[`Self::edit_document`] call to report the
    /// edits it just made without re-deriving them from a before/after
    /// text diff. Capped at [`MAX_LAST_EDITS`] so a caller that never
    /// drains this (most direct users of this type, which have no use
    /// for it at all) doesn't grow it for the session's whole lifetime.
    last_edits: Vec<Edit>,
    /// Whether [`Self::finish_edit`] has dropped an un-drained edit off
    /// [`Self::last_edits`]'s front since [`Self::take_last_edits_overflowed`]
    /// was last called — see [`Self::take_last_edits_overflowed`]'s own
    /// doc for why a caller replaying [`Self::last_edits`] needs this.
    last_edits_overflowed: bool,
    /// [`crate::ex::execute_line`]'s own cross-call state (`:s`'s last pattern,
    /// `'<`/`'>`, the `:map` table, `:set`'s options, …) — one session-wide
    /// instance, not one per [`View`]: vim's own mapping table and
    /// substitution/search history aren't scoped to a single window
    /// either. [`Self::run_command_line`] is the one entry point that
    /// drives this, so an L2-only host (no widget layer of its own) gets
    /// the same `:`/`:map`/`:s//` behaviour a full [`crate`]-based one
    /// does, instead of having to reimplement the wiring itself.
    ex_state: ExState,
    /// The pattern and direction the last `/`/`?`/`*`/`#`/`gn` search
    /// used, across every view this `Editor` owns — vim's own
    /// `'hlsearch'` and `n`/`N` read this. [`Self::sync_search_state`]
    /// keeps it (and [`ExState::last_pattern`], right alongside it) in
    /// step with whatever the active view's keymap's own grammar
    /// (`*`/`#`/`gn`, which moves the cursor and updates its own
    /// internal pattern with no round trip through this `Editor` at all)
    /// last searched for — the single state every one of those commands
    /// and an empty `:s//`/`:g//` now shares, rather than a host keeping
    /// a second copy of its own that drifts the moment either one
    /// changes alone.
    last_search: Option<(String, bool)>,
    /// The pattern and direction [`Self::sync_search_state`] last read
    /// off each view's own keymap, keyed by view — compared against on
    /// the next call so a different view's search updating
    /// [`Self::last_search`] doesn't itself look like *this* view's
    /// keymap just changed its own pattern (it didn't: only the session
    /// copy moved). Absent for a view whose keymap has never reported a
    /// pattern of its own.
    view_search_sync: HashMap<ViewId, (String, bool)>,
    /// A chord of [`ExState::mappings`]-candidate keys buffered across
    /// [`Self::dispatch_key`] calls, per view, while
    /// [`Resolution::Pending`] keeps it open (a multi-key lhs like
    /// `gcc`) — absent for a view with no chord in progress.
    pending_mapping_keys: HashMap<ViewId, Vec<(Key, Modifiers)>>,
}

/// [`Editor::last_edits`]'s cap: once it holds this many un-drained
/// edits, [`Editor::finish_edit`] drops the oldest rather than growing it
/// further — the same "nobody is relying on exact precision here, only a
/// recent caller is" tradeoff [`Document::pending_edits`]'s own cap makes
/// for a document nobody ever drains.
const MAX_LAST_EDITS: usize = 4096;

impl Editor {
    pub fn new() -> Self {
        Self::default()
    }

    /// Opens a new document seeded with `text`, returning its id.
    pub fn open_document(&mut self, text: &str, kind: UndoKind) -> DocumentId {
        let id = DocumentId(self.next_document);
        self.next_document += 1;
        let mut document = Document::from_text(text, kind);
        document.set_has_editor();
        self.documents.insert(id, document);
        id
    }

    pub fn document(&self, id: DocumentId) -> Option<&Document> {
        self.documents.get(&id)
    }

    /// Closes `document` and every [`View`] still open on it — leaving
    /// one behind would orphan it: nothing could ever reach it through
    /// [`Self::view`]/[`Self::view_mut`] again, since a closed document's
    /// id names nothing any view could be re-pointed at. `false` if
    /// `document` wasn't open.
    pub fn close_document(&mut self, document: DocumentId) -> bool {
        if self.documents.remove(&document).is_none() {
            return false;
        }
        self.views.retain(|_, v| v.document != document);
        true
    }

    /// Deprecated direct document access: nothing drains, shifts or
    /// clamps whatever this mutates, so an edit made through it sits
    /// un-propagated in the document's own pending-edits queue until some
    /// other view happens to press a key next, and every view's selections
    /// (including this document's own, if its cursor ends up past the
    /// edit) are left exactly where they were. [`Self::edit_document`] is
    /// the entry point every edit — a keymap's, an ex command's, a
    /// host's menu action, undo/redo — now goes through instead; reach
    /// for this only to read document state that no edit follows (e.g.
    /// attaching a `Syntax` tree).
    pub fn document_mut(&mut self, id: DocumentId) -> Option<&mut Document> {
        self.documents.get_mut(&id)
    }

    /// The one entry point every edit to a document should run through:
    /// a view's own keymap ([`Self::handle_key`], which calls this
    /// itself), an ex command line, a host's menu/toolbar action (cut,
    /// copy, paste, "replace the whole buffer"), undo/redo, or a host
    /// editing the document directly with no view open on it at all
    /// (`from_view: None`).
    ///
    /// Runs `f` against the document, then — for every edit it made
    /// (drained from [`Document::take_pending_edits`]) — re-maps every
    /// view open on `document`'s fold regions (including `from_view`'s
    /// own: an edit above a fold it has open must still shift that
    /// fold's line numbers), and re-maps every *other* view's selections
    /// the same way (`from_view`'s own selections are the caller's to
    /// place: its keymap or ex handling already knows where the edit
    /// should leave the cursor, same as before this call). Whether or
    /// not `f` made any edits — `Document::undo`/`Document::redo` make
    /// none, restoring a whole snapshot instead — every view on the
    /// document, `from_view`'s included, is finally clamped back inside
    /// whatever `f` left behind, so a delete that runs past where a view's
    /// cursor sat (an ex `:2,$d` past the current line, another view's
    /// `set_text`, …) never leaves that cursor dangling past the
    /// document's new end.
    ///
    /// Returns `f`'s own result, or `None` if `document` isn't open.
    pub fn edit_document<R>(
        &mut self,
        document: DocumentId,
        from_view: Option<ViewId>,
        f: impl FnOnce(&mut Document) -> R,
    ) -> Option<R> {
        self.edit_document_reporting_top(document, from_view, f)
            .map(|(result, _)| result)
    }

    /// [`Self::edit_document`], also returning the topmost document line
    /// `f`'s edits touched (`None` when it changed nothing) — what
    /// [`Self::run_command_line`] needs to tell the keymap where vim's
    /// `u` lands for the step.
    fn edit_document_reporting_top<R>(
        &mut self,
        document: DocumentId,
        from_view: Option<ViewId>,
        f: impl FnOnce(&mut Document) -> R,
    ) -> Option<(R, Option<usize>)> {
        let cursors = from_view.and_then(|v| {
            self.views
                .get(&v)
                .map(|view| (v.0, view.selections.clone()))
        });
        let doc = self.documents.get_mut(&document)?;
        doc.set_cursor_state(cursors);
        // Tags every undo-group/apply call `f` makes with `from_view`'s own
        // id, so an edit it makes while a *different* view's group is open
        // (an Insert session another pane left mid-flight, say) closes
        // that group and starts its own step instead of silently joining
        // it — see `Document::apply`/`Document::close_foreign_group`.
        doc.set_edit_owner(from_view.map(|v| v.0));
        let result = f(doc);
        let top = self.finish_edit(document, from_view);
        Some((result, top))
    }

    /// The shared tail of every edit path: re-maps every view on
    /// `document`'s fold regions and every *other* view's selections by
    /// whatever edits [`Document::take_pending_edits`] drains, then
    /// unconditionally clamps every view on `document` — `from_view`'s
    /// included — back inside its current content (an [`Effect::Undo`]/
    /// [`Effect::Redo`] jump restores a whole snapshot rather than
    /// replaying edits, so there's nothing in the drained list to shift
    /// by, but every view still needs clamping into whatever the restored
    /// snapshot holds).
    ///
    /// [`Self::edit_document`] calls this directly. [`Self::handle_key`]
    /// does too, rather than going through `edit_document` itself: its
    /// own edit closure needs the view's `selections`/`scroll_top`
    /// alongside the document, which `edit_document`'s `Document`-only
    /// closure has no room for.
    ///
    /// Returns the topmost line any drained edit starts on, `None` when
    /// there were none. An edit only shifts the lines below its own start,
    /// so that minimum is also the top changed line of the final text.
    fn finish_edit(&mut self, document: DocumentId, from_view: Option<ViewId>) -> Option<usize> {
        let doc = self.documents.get_mut(&document)?;
        let edits = doc.take_pending_edits();
        let top = edits
            .iter()
            .filter_map(|edit| match edit {
                Edit::Insert { pos, .. } => Some(pos.line),
                Edit::Delete { range } => Some(range.start.line),
                _ => None,
            })
            .min();
        if !edits.is_empty() {
            for (id, view) in self.views.iter_mut() {
                if view.document != document {
                    continue;
                }
                for edit in &edits {
                    view.shift_folds_for_edit(edit);
                }
                if Some(*id) != from_view {
                    for edit in &edits {
                        view.selections.map(|sel| {
                            Selection::new(
                                shift_pos_for_edit(sel.anchor, edit),
                                shift_pos_for_edit(sel.head, edit),
                            )
                        });
                    }
                }
            }
            self.last_edits.extend(edits);
            if self.last_edits.len() > MAX_LAST_EDITS {
                let overflow = self.last_edits.len() - MAX_LAST_EDITS;
                self.last_edits.drain(0..overflow);
                self.last_edits_overflowed = true;
            }
        }
        self.clamp_views_to_document(document);
        top
    }

    /// Drains [`Self::last_edits`] — see that field's own doc.
    pub fn take_last_edits(&mut self) -> Vec<Edit> {
        std::mem::take(&mut self.last_edits)
    }

    /// Drains whether [`Self::last_edits`] has silently dropped an edit
    /// off its front since this was last called — `true` means the
    /// [`Vec<Edit>`](Edit) [`Self::take_last_edits`] returns (or already
    /// returned, if a caller drains both every call) is missing at least
    /// one of this key's own edits, made before the ones it does carry.
    /// A caller applying [`Self::last_edits`] incrementally to its own
    /// mirror of the document must treat `true` as "the mirror is now
    /// wrong — re-fetch the whole document instead", the same recovery
    /// an undo/redo's always-empty `edits` already requires of it.
    pub fn take_last_edits_overflowed(&mut self) -> bool {
        std::mem::take(&mut self.last_edits_overflowed)
    }

    /// [`Self::finish_edit`] resolved from `view` rather than a
    /// [`DocumentId`] directly — [`Self::handle_key`]'s own shorthand.
    fn finish_edit_for_view(&mut self, view: ViewId) {
        if let Some(document) = self.views.get(&view).map(|v| v.document) {
            self.finish_edit(document, Some(view));
        }
    }

    /// Opens a new view onto `document`, driven by `keymap`, returning its
    /// id. `document` must already be open (from [`Self::open_document`]).
    pub fn new_view(&mut self, document: DocumentId, mut keymap: Box<dyn Keymap>) -> ViewId {
        let id = ViewId(self.next_view);
        self.next_view += 1;
        keymap.set_document_id(Some(document_id_string(document)));
        self.views.insert(id, View::new(document, keymap));
        id
    }

    pub fn view(&self, id: ViewId) -> Option<&View> {
        self.views.get(&id)
    }

    pub fn view_mut(&mut self, id: ViewId) -> Option<&mut View> {
        self.views.get_mut(&id)
    }

    /// [`View::toggle_fold`] for `view`, reached here rather than through
    /// [`Self::view_mut`] because that method's own fold-range fallback
    /// also needs `view`'s own document: `documents` and `views` are
    /// separate fields on this type, so a caller split across
    /// [`Self::view_mut`] and [`Self::document`] — each of which borrows
    /// the whole `Editor` for its own call — can never hold both at once,
    /// while this method, reading `self.views`/`self.documents` directly,
    /// can. `false` if `view` isn't open.
    pub fn toggle_fold(&mut self, view: ViewId, line: usize) -> bool {
        let Some(document) = self.views.get(&view).map(View::document) else {
            return false;
        };
        let Some(view) = self.views.get_mut(&view) else {
            return false;
        };
        let Some(doc) = self.documents.get(&document) else {
            return false;
        };
        view.toggle_fold(doc, line)
    }

    /// Closes `view`. If its document has an undo group still open on
    /// `view`'s behalf (an Insert session this view never got to close),
    /// it is committed first — see [`Document::forget_owner`] — rather
    /// than silently dropped. `false` if `view` wasn't open.
    pub fn close_view(&mut self, view: ViewId) -> bool {
        let Some(v) = self.views.remove(&view) else {
            return false;
        };
        if let Some(doc) = self.documents.get_mut(&v.document) {
            doc.forget_owner(view.0);
        }
        self.view_search_sync.remove(&view);
        true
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

    /// The live `:map`/`:unmap`-maintained table of user key mappings
    /// (see [`crate::keymap::mapping`]) — [`crate::ex::ExState::mappings`]'s
    /// own copy, the one [`Self::run_command_line`] and
    /// [`Self::dispatch_key`] both read and write. A host serving
    /// [`crate::keymap::mapping::KEYMAPS_EDIT_COMMAND`]'s scratch buffer
    /// reads this through [`Self::mappings_text`] instead, and writes it
    /// back with [`Self::set_mappings`].
    pub fn mappings(&self) -> &MappingTable {
        &self.ex_state.mappings
    }

    /// Replaces the whole table [`Self::mappings`] reads — a host's
    /// `:Keymaps` save handler, or a startup load of a persisted table,
    /// neither of which goes through `:map`/`:unmap` one line at a time.
    pub fn set_mappings(&mut self, mappings: MappingTable) {
        self.ex_state.mappings = mappings;
    }

    /// [`Self::mappings`] serialised through
    /// [`crate::keymap::mapping::MappingTable::to_text`] — what a host
    /// seeds [`crate::keymap::mapping::KEYMAPS_EDIT_COMMAND`]'s scratch
    /// buffer with, and what it persists across restarts; reload it with
    /// [`crate::keymap::mapping::MappingTable::load_from_text`] and
    /// [`Self::set_mappings`].
    pub fn mappings_text(&self) -> String {
        self.ex_state.mappings.to_text()
    }

    /// Persists `view`'s document through `host` — a host's own save
    /// shortcut calls this directly; no `Effect` triggers it (see
    /// [`crate::EditorHost::save`]). The text handed over keeps every
    /// line's own terminator ([`crate::Document::to_text_with_endings`]);
    /// a host that also needs the BOM writes
    /// [`crate::Document::to_bytes`] instead.
    pub fn save(&mut self, host: &mut dyn EditorHost, view: ViewId) {
        let Some(doc_id) = self.views.get(&view).map(|v| v.document) else {
            return;
        };
        let Some(doc) = self.documents.get(&doc_id) else {
            return;
        };
        host.save(doc_id, &doc.to_text_with_endings());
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
    ///
    /// A replay the key starts (vim's `@{reg}`/`.`) runs to the end here,
    /// one key at a time through [`Self::step_replay`], so an undo/redo,
    /// clipboard, jump or [`EditorHost::unknown_command`] one replayed key
    /// asks for is carried out before the next replayed key runs. The
    /// effects default handling leaves unhandled (an
    /// [`Effect::ExCommand`], say) come back only once the replay has
    /// finished; a host that must run those between replayed keys too
    /// drives [`Self::handle_key_stepped`] + [`Self::step_replay`] itself —
    /// `quadraui`'s `EditorWidget` is the only in-tree host that does, to
    /// interleave a macro's own `:` command lines.
    pub fn handle_key(
        &mut self,
        host: &mut dyn EditorHost,
        view: ViewId,
        key: Key,
        mods: Modifiers,
    ) -> Vec<Effect> {
        let mut unhandled = self.handle_key_stepped(host, view, key, mods);
        while self.has_pending_replay(view) {
            unhandled.extend(self.step_replay(host, view));
        }
        unhandled
    }

    /// Like [`Self::handle_key`], but runs only the key typed: a replay
    /// it starts (see [`Keymap::handle_key_stepped`]) is left queued, with
    /// [`Self::has_pending_replay`] true until the host has drained it
    /// through [`Self::step_replay`], handling each step's unhandled
    /// effects before taking the next.
    pub fn handle_key_stepped(
        &mut self,
        host: &mut dyn EditorHost,
        view: ViewId,
        key: Key,
        mods: Modifiers,
    ) -> Vec<Effect> {
        // Group effects the keymap needs before this key's edit (a typing
        // burst it ends) apply first, so the edit lands in the right step.
        self.record_cursor_state(view);
        let before = self
            .views
            .get_mut(&view)
            .map(|v| v.keymap.undo_effects_before_key(&key, mods, &v.selections))
            .unwrap_or_default();
        let mut unhandled = self.apply_effects(host, view, before);
        unhandled.extend(self.drive_view_keymap(
            host,
            view,
            |keymap, doc, selections, registers| {
                keymap.handle_key_stepped(key, mods, doc, selections, registers)
            },
        ));
        unhandled
    }

    /// Whether `view`'s keymap still has replayed keys queued for
    /// [`Self::step_replay`].
    pub fn has_pending_replay(&self, view: ViewId) -> bool {
        self.views
            .get(&view)
            .is_some_and(|v| v.keymap.has_pending_replay())
    }

    /// Runs `view`'s next queued replay key ([`Keymap::step_replay`])
    /// with the same viewport sync, edit propagation and default effect
    /// handling [`Self::handle_key`] gives a typed key, returning the
    /// effects default handling didn't recognise.
    pub fn step_replay(&mut self, host: &mut dyn EditorHost, view: ViewId) -> Vec<Effect> {
        self.drive_view_keymap(host, view, |keymap, doc, selections, registers| {
            keymap.step_replay(doc, selections, registers)
        })
    }

    /// Appends `keys` to a macro recording `view`'s keymap has in
    /// progress ([`Keymap::record_keys`]) — for keys a host's own prompt
    /// consumed before they could reach [`Self::handle_key`].
    pub fn record_keys(&mut self, view: ViewId, keys: &[(Key, Modifiers)]) {
        if let Some(v) = self.views.get_mut(&view) {
            v.keymap.record_keys(keys);
        }
    }

    /// Drains every key chord `view`'s active keymap declined since the
    /// last call — [`Keymap::last_key_outcome`]'s own
    /// [`quadraui_text::KeyOutcome::Unhandled`], recorded by
    /// [`Self::drive_view_keymap`] for a typed key, a mapping's own
    /// `Rhs::Keys` replay and each step of a macro/dot-repeat replay
    /// alike. Each entry is one chord in the order it was reported —
    /// usually one key (an unbound `K`), occasionally more (`ZZ`, `ZQ`).
    /// A key [`Self::dispatch_key`]'s own mapping-table buffering is
    /// still waiting on, or one a host-owned prompt
    /// ([`Keymap::host_may_open_prompt`]) intercepted before it ever
    /// reached the keymap, never appears here: only a key the keymap
    /// itself actually saw and declined does.
    pub fn take_unhandled_keys(&mut self, view: ViewId) -> Vec<Vec<(Key, Modifiers)>> {
        self.views
            .get_mut(&view)
            .map(|v| std::mem::take(&mut v.unhandled_keys))
            .unwrap_or_default()
    }

    /// [`Self::handle_key_stepped`]/[`Self::step_replay`]'s shared body:
    /// syncs the viewport in, runs `f` against `view`'s keymap, copies the
    /// scroll position back, propagates the edits and applies default
    /// effect handling.
    ///
    /// Holds one undo group open across every call this makes for `view`
    /// while [`Self::has_pending_replay`] stays true — opening it on the
    /// call that starts a macro/dot-repeat replay ([`Self::open_replay_group`])
    /// and closing it ([`Self::close_replay_group`]) only once the replay's
    /// last step has run, so a whole `@{reg}`/`.` commits as one undo step
    /// the way Vim's own unsynced macro/repeat execution does, not one step
    /// per replayed key. `Effect::Undo`/`Effect::Redo` reaching
    /// [`Self::apply_effects`] mid-replay close and reopen that group
    /// around themselves instead: Vim's own `u`/`Ctrl-R` during a replay
    /// syncs the changes made so far, undoes/redoes them, and lets the
    /// replay keep accumulating a fresh block afterward.
    ///
    /// [`Self::finish_edit_for_view`]'s own clamp normally runs *before*
    /// [`Self::apply_effects`], same order [`Self::edit_document`] uses —
    /// but an `Effect::Undo`/`Effect::Redo` in `effects` hasn't restored
    /// the document yet at that point (unlike `edit_document`'s `f`,
    /// which already has, by the time its own `finish_edit` call runs):
    /// the keymap already computed where its *own* cursor belongs once
    /// the restored snapshot lands (`quadraui_vim::VimEngine`'s own
    /// undo/redo cursor stacks), but a clamp against the still-unrestored
    /// buffer right now would cut that back down to size regardless, and
    /// `apply_effects`'s own clamp afterward could only ever shrink it
    /// further, never recover it. Deferring the call until after
    /// `apply_effects` has actually restored the snapshot avoids that —
    /// `edits` is empty either way (`Document::undo`/`Document::redo`
    /// make none), so nothing here skips the shifting this call also
    /// does for every *other* view on the same document.
    fn drive_view_keymap(
        &mut self,
        host: &mut dyn EditorHost,
        view: ViewId,
        f: impl FnOnce(&mut dyn Keymap, &mut Document, &mut Selections, &mut Registers) -> Vec<Effect>,
    ) -> Vec<Effect> {
        let mid_replay = self.views.get(&view).is_some_and(|v| v.replay_undo_open);
        self.record_cursor_state(view);
        self.open_replay_group(view);
        let effects = self.run_keymap_effects(view, !mid_replay, |v, doc, registers| {
            let (rows, cols) = v.viewport_size();
            v.keymap.sync_viewport(v.scroll_top, rows);
            v.keymap.sync_wrap(v.wrap, v.linebreak, cols);
            let folds = crate::view::folds::FoldSnapshot::capture(v, doc);
            v.keymap.sync_folds(&folds);
            let effects = f(v.keymap.as_mut(), doc, &mut v.selections, registers);
            if let Some(top) = v.keymap.scroll_top() {
                v.scroll_top = top;
            }
            doc.set_cursor_state(Some((view.0, v.selections.clone())));
            effects
        });
        if let Some(v) = self.views.get_mut(&view) {
            if let quadraui_text::KeyOutcome::Unhandled(chord) = v.keymap.last_key_outcome() {
                v.unhandled_keys.push(chord);
            }
        }
        let restores_a_snapshot = effects
            .iter()
            .any(|e| matches!(e, Effect::Undo { .. } | Effect::Redo { .. }));
        if !restores_a_snapshot {
            self.finish_edit_for_view(view);
        }
        let unhandled = self.apply_effects(host, view, effects);
        if restores_a_snapshot {
            self.finish_edit_for_view(view);
        }
        if !self.has_pending_replay(view) {
            self.close_replay_group(view);
        }
        self.sync_search_state(view);
        unhandled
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
        mut keymap: Box<dyn Keymap>,
    ) -> Vec<Effect> {
        // Any chord `Self::dispatch_key` was buffering resolved against
        // the outgoing keymap's own modes; replaying it through the new
        // one would run keys it never saw pressed.
        self.pending_mapping_keys.remove(&view);
        let Some(detach_effects) = self.views.get_mut(&view).map(|v| v.keymap.detach()) else {
            return Vec::new();
        };
        let unhandled = self.apply_effects(host, view, detach_effects);
        if let Some(v) = self.views.get_mut(&view) {
            keymap.set_document_id(Some(document_id_string(v.document)));
            v.set_keymap(keymap);
            v.mode_label.clear();
        }
        unhandled
    }

    /// Closes the undo group `view`'s keymap holds open across keys
    /// ([`Keymap::close_undo_burst`] — a VS Code typing burst), so a host
    /// undoing or redoing without a key (a menu item, a toolbar button)
    /// acts on the burst as a committed step. Returns whichever effects
    /// default handling didn't recognise, same as [`Self::handle_key`].
    pub fn close_undo_burst(&mut self, host: &mut dyn EditorHost, view: ViewId) -> Vec<Effect> {
        let Some(effects) = self
            .views
            .get_mut(&view)
            .map(|v| v.keymap.close_undo_burst())
        else {
            return Vec::new();
        };
        self.record_cursor_state(view);
        self.apply_effects(host, view, effects)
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
        f: impl FnOnce(&mut View, &mut Document, &mut Registers) -> Vec<Effect>,
    ) -> Vec<Effect> {
        self.record_cursor_state(view_id);
        self.with_document(view_id, |doc| doc.begin_undo_group());
        let remaining = self.run_keymap_effects(view_id, true, |v, doc, registers| {
            let effects = f(v, doc, registers);
            doc.set_cursor_state(Some((view_id.0, v.selections.clone())));
            effects
        });
        self.with_document(view_id, |doc| doc.end_undo_group());
        remaining
    }

    /// Records `view_id`'s current selections as its document's
    /// [`Document::cursor_state`], so the next undo snapshot taken (a
    /// group about to open, or one about to commit) carries them.
    fn record_cursor_state(&mut self, view_id: ViewId) {
        let Some(view) = self.views.get(&view_id) else {
            return;
        };
        let state = Some((view_id.0, view.selections.clone()));
        if let Some(doc) = self.documents.get_mut(&view.document) {
            doc.set_cursor_state(state);
        }
    }

    /// After an undo/redo restored `document`'s snapshot, puts the
    /// selections recorded with it back onto the view that made them,
    /// when that view's keymap asks for it
    /// ([`Keymap::undo_restores_selections`]).
    fn restore_cursor_state(&mut self, document: DocumentId) {
        let Some((owner, selections)) = self
            .documents
            .get(&document)
            .and_then(|doc| doc.cursor_state().cloned())
        else {
            return;
        };
        if let Some(view) = self.views.get_mut(&ViewId(owner)) {
            if view.document == document && view.keymap.undo_restores_selections() {
                view.selections = selections;
            }
        }
    }

    /// [`Self::drive_keymap`]'s inner half, without either side's own
    /// group open/close: runs `f` against `view`'s keymap and document,
    /// then applies every `Effect::UndoGroupBegin`/`Effect::UndoGroupEnd`
    /// it returned (nesting inside whatever group the caller already has
    /// open), returning every other effect unchanged. Shared by
    /// [`Self::drive_keymap`] (which wraps one call in its own group) and
    /// [`Self::drive_view_keymap`] (which holds a group open across many
    /// calls instead — see [`View::replay_undo_open`]).
    ///
    /// With `commit_at_floor`, an `Effect::UndoGroupEnd` followed by a
    /// group that stays open past this key (vim's arrow key mid-Insert:
    /// `End`+`Begin`) also closes and reopens the caller's own wrapping
    /// level, so the step before the split commits on its own. Every other
    /// `End` — including several `Begin`/`End` pairs that all close within
    /// this key (vim's blockwise `I` replaying onto the other rows on
    /// `<Esc>`) — commits with the wrapper, as one step. A level nested
    /// deeper than the wrapper is left uncommitted. A multi-key replay
    /// passes `false`, so the whole replay stays one step.
    fn run_keymap_effects(
        &mut self,
        view_id: ViewId,
        commit_at_floor: bool,
        f: impl FnOnce(&mut View, &mut Document, &mut Registers) -> Vec<Effect>,
    ) -> Vec<Effect> {
        let effects = {
            let Editor {
                views,
                documents,
                registers,
                ..
            } = self;
            match views.get_mut(&view_id) {
                Some(v) => match documents.get_mut(&v.document) {
                    Some(doc) => {
                        doc.set_edit_owner(Some(view_id.0));
                        f(v, doc, registers)
                    }
                    None => Vec::new(),
                },
                None => Vec::new(),
            }
        };
        // How many more groups the effects after each index open than they
        // close: positive means a group is still open when this key returns.
        let mut opens_after = vec![0isize; effects.len()];
        let mut net = 0isize;
        for (i, effect) in effects.iter().enumerate().rev() {
            opens_after[i] = net;
            match effect {
                Effect::UndoGroupBegin => net += 1,
                Effect::UndoGroupEnd => net -= 1,
                _ => {}
            }
        }
        let mut remaining = Vec::with_capacity(effects.len());
        for (effect, opens_after) in effects.into_iter().zip(opens_after) {
            match effect {
                Effect::UndoGroupBegin => {
                    self.with_document(view_id, |doc| doc.begin_undo_group());
                }
                Effect::UndoGroupEnd => {
                    let split = commit_at_floor && opens_after > 0;
                    self.with_document(view_id, |doc| {
                        doc.end_undo_group();
                        if split {
                            doc.end_undo_group();
                            doc.begin_undo_group();
                        }
                    });
                }
                other => remaining.push(other),
            }
        }
        self.reveal_cursor_fold(view_id);
        remaining
    }

    /// Opens every closed fold hiding `view_id`'s primary cursor line —
    /// [`View::reveal_line`]'s own doc explains why this is safe to call
    /// unconditionally after every key: a fold-aware motion
    /// (`j`/`k`/`H`/`L`/`Ctrl-D`/`Ctrl-U`) already skips a closed fold's
    /// body rather than landing inside it, so this only ever has
    /// anything to do after a search match, mark or jump (same-document
    /// or not) lands the cursor there instead.
    fn reveal_cursor_fold(&mut self, view_id: ViewId) {
        if let Some(v) = self.views.get_mut(&view_id) {
            let line = v.selections.primary().head.line;
            v.reveal_line(line);
        }
    }

    /// Opens an undo group that stays open across every further
    /// [`Self::drive_view_keymap`] call for `view` until
    /// [`Self::close_replay_group`] closes it — a no-op if one is already
    /// open, so a replay's every step can call this without nesting an
    /// extra level per key. See [`View::replay_undo_open`].
    fn open_replay_group(&mut self, view_id: ViewId) {
        let already_open = self.views.get(&view_id).is_some_and(|v| v.replay_undo_open);
        if already_open {
            return;
        }
        self.with_document(view_id, |doc| doc.begin_undo_group());
        if let Some(v) = self.views.get_mut(&view_id) {
            v.replay_undo_open = true;
        }
    }

    /// Closes the undo group [`Self::open_replay_group`] opened, committing
    /// whatever it collected as one undo step — a no-op if none is open.
    fn close_replay_group(&mut self, view_id: ViewId) {
        let was_open = self.views.get(&view_id).is_some_and(|v| v.replay_undo_open);
        if !was_open {
            return;
        }
        if let Some(v) = self.views.get_mut(&view_id) {
            v.replay_undo_open = false;
        }
        self.with_document(view_id, |doc| doc.end_undo_group());
    }

    /// Clamps every view on `document` back into its current content —
    /// [`Self::finish_edit`]'s unconditional final step, also reused
    /// directly by [`Self::apply_effects`]'s own `Effect::Undo`/
    /// `Effect::Redo` handling (a whole-snapshot restore, not a replayed
    /// edit, so [`Self::finish_edit`]'s edit-shifting loop has nothing to
    /// shift by, but every view still needs clamping into whatever the
    /// restored snapshot holds).
    fn clamp_views_to_document(&mut self, document: DocumentId) {
        let Some(doc) = self.documents.get(&document) else {
            return;
        };
        let line_count = doc.line_count();
        let clamp = |pos: Pos| -> Pos {
            let line = pos.line.min(line_count.saturating_sub(1));
            // `TextBuffer::line_len` reads the rope's own per-line char
            // count directly, rather than `doc.line(line)` assembling
            // and allocating the line's whole text just to count it —
            // this runs for every selection on every edit, so a
            // multi-megabyte single line no longer pays that on every
            // keystroke.
            let col = pos.col.min(doc.buffer().line_len(line));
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
                    let replaying = self.views.get(&view_id).is_some_and(|v| v.replay_undo_open);
                    if replaying {
                        self.close_replay_group(view_id);
                    }
                    let mut restored = false;
                    for _ in 0..count {
                        restored |= self.with_document(view_id, |doc| doc.undo()) == Some(true);
                    }
                    if let Some(document) = self.views.get(&view_id).map(|v| v.document) {
                        if restored {
                            self.restore_cursor_state(document);
                        }
                        self.clamp_views_to_document(document);
                    }
                    if replaying {
                        self.open_replay_group(view_id);
                    }
                }
                Effect::Redo { count } => {
                    let replaying = self.views.get(&view_id).is_some_and(|v| v.replay_undo_open);
                    if replaying {
                        self.close_replay_group(view_id);
                    }
                    let mut restored = false;
                    for _ in 0..count {
                        restored |= self.with_document(view_id, |doc| doc.redo()) == Some(true);
                    }
                    if let Some(document) = self.views.get(&view_id).map(|v| v.document) {
                        if restored {
                            self.restore_cursor_state(document);
                        }
                        self.clamp_views_to_document(document);
                    }
                    if replaying {
                        self.open_replay_group(view_id);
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
                        let paste_effects = self.drive_keymap(view_id, |v, doc, registers| {
                            v.keymap
                                .paste(&text, linewise, doc, &mut v.selections, registers)
                        });
                        self.finish_edit_for_view(view_id);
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
                Effect::Jump { file, pos } => self.handle_jump(host, view_id, file, pos, false),
                Effect::JumpLinewise { file, pos } => {
                    self.handle_jump(host, view_id, file, pos, true)
                }
                // A `:` line an engine's own key-by-key `:` collection
                // submitted (vim's native prompt, run with no host
                // interception at all — see `Keymap::host_may_open_prompt`'s
                // own doc) or a macro/dot-repeat replay's own `:s/a/b/<CR>`
                // (`Self::step_replay`, which runs through this same
                // `apply_effects`) — [`Self::run_command_line`] is this
                // crate's one ex layer, so an L2-only host gets `:`/`:map`/
                // `:s//` support with no wiring of its own, the same as a
                // host whose own prompt widget calls `run_command_line`
                // directly for a line it collected itself.
                Effect::ExCommand(line) => {
                    unhandled.extend(self.run_command_line(host, view_id, &line))
                }
                Effect::Fold(action) => {
                    if let Some(v) = self.views.get_mut(&view_id) {
                        v.apply_fold_action(action);
                        if let Some(doc) = self.documents.get(&v.document) {
                            v.lift_cursors_out_of_closed_folds(doc);
                        }
                    }
                }
                other => unhandled.push(other),
            }
        }
        unhandled
    }

    /// Runs one `:` command line through [`execute_line_with_registers`]
    /// against `view`'s document, reading and updating [`Self::ex_state`]
    /// and the same register store every keymap reads (so `yy` then `:pu`,
    /// or `:y a` then `"ap`, see one another's registers) — the
    /// one ex layer every view this `Editor` owns shares, so a bare
    /// L2-only host gets the same `:`/`:map`/`:s//` behaviour as one
    /// with a prompt widget of its own.
    ///
    /// [`crate::ex::ExState::current_line`]/[`crate::ex::ExState::visual_range`]
    /// are set from `view`'s own current selection first, so a caller
    /// never has to track them itself. A jump the ex layer reports moves
    /// `view`'s cursor directly and records it into the active keymap's
    /// own jump history (vim's `` `` `` / `Ctrl-O` can return to it), an
    /// error or status line reaches [`EditorHost::message`], and once
    /// [`execute_line_with_registers`] returns, [`Keymap::apply_set_options`] copies
    /// whatever a `:set` token changed onto `view`'s own keymap — so
    /// `:set sw=2` changes what the very next `>>` does, not just the
    /// copy [`Self::ex_state`] itself keeps — and
    /// [`Keymap::sync_last_ex_command`] pushes `line` itself in, for a
    /// later `@:` to replay. Everything else (`:w`/`:wq`/
    /// a plugin command's own [`Effect::HostCommand`]) comes back
    /// unhandled for the caller to interpret directly — distinct from
    /// [`Self::apply_effects`]'s own `HostCommand` handling (which calls
    /// [`EditorHost::unknown_command`] instead), the one way this
    /// method's own effect handling differs from that one.
    pub fn run_command_line(
        &mut self,
        host: &mut dyn EditorHost,
        view: ViewId,
        line: &str,
    ) -> Vec<Effect> {
        let Some(v) = self.views.get(&view) else {
            return Vec::new();
        };
        let document = v.document;
        let primary = *v.selections.primary();
        self.ex_state.current_line = primary.head.line;
        self.ex_state.visual_range = if primary.is_cursor() {
            None
        } else {
            let (a, b) = (primary.anchor.line, primary.head.line);
            Some((a.min(b), a.max(b)))
        };
        let mut ex_state = std::mem::take(&mut self.ex_state);
        let mut registers = std::mem::take(&mut self.registers);
        let (effects, top) = self
            .edit_document_reporting_top(document, Some(view), |doc| {
                execute_line_with_registers(line, doc, &mut ex_state, &mut registers)
            })
            .unwrap_or_default();
        self.registers = registers;
        self.ex_state = ex_state;
        let undo_target = top.map(|top| {
            if primary.head.line == top {
                primary.head
            } else {
                let col = self
                    .documents
                    .get(&document)
                    .and_then(|d| d.line(top))
                    .map_or(0, |text| {
                        text.chars().take_while(|c| *c == ' ' || *c == '\t').count()
                    });
                Pos::new(top, col)
            }
        });
        if let Some(v) = self.views.get_mut(&view) {
            v.keymap.apply_set_options(&self.ex_state.ctx);
            v.keymap
                .sync_last_ex_command(self.ex_state.last_command_line.as_deref());
            if let Some(target) = undo_target {
                v.keymap.note_host_undo_step(target);
            }
        }
        self.apply_ex_effects(host, view, effects)
    }

    /// Applies the effects [`Self::run_command_line`] got from
    /// [`execute_line_with_registers`] that name `view` directly, returning everything
    /// else unhandled — see that method's own doc for how this differs
    /// from [`Self::apply_effects`].
    fn apply_ex_effects(
        &mut self,
        host: &mut dyn EditorHost,
        view: ViewId,
        effects: Vec<Effect>,
    ) -> Vec<Effect> {
        let mut unhandled = Vec::new();
        for effect in effects {
            match effect {
                Effect::Jump { file: None, pos } => {
                    if let Some(v) = self.views.get_mut(&view) {
                        let from = v.selections.primary().head;
                        v.keymap.record_jump(from, pos);
                        v.selections = Selections::cursor(pos);
                    }
                    self.reveal_cursor_fold(view);
                }
                Effect::Message(text) => host.message(text),
                other => unhandled.push(other),
            }
        }
        unhandled
    }

    /// Submits a `/`/`?` search for `pattern` in direction `forward`,
    /// for a host whose own prompt widget collected the typed line
    /// itself instead of letting `view`'s keymap collect it key by key
    /// (see [`Keymap::host_may_open_prompt`]/[`Keymap::submit_prompt`])
    /// — the counterpart to [`Self::run_command_line`] for `:`. An empty
    /// `pattern` reuses [`Self::last_search`]'s own one, vim's own
    /// `/<CR>` convention (a no-op, returning no effects, if there isn't
    /// one yet).
    ///
    /// Runs through `view`'s own keymap exactly as its native `/`/`?`
    /// collection would, so a pending `d`/`y`/`c` operator a host-owned
    /// prompt kept alive still applies to the match, any edit it makes
    /// propagates to every other view the same as any other key, and the
    /// keymap's own internal search state (what `*`/`#`/`gn` read and
    /// write too) is what this call actually drives, with
    /// [`Self::last_search`] and [`crate::ex::ExState::last_pattern`]
    /// kept in step with it afterwards rather than a second copy of
    /// their own.
    pub fn submit_search(
        &mut self,
        host: &mut dyn EditorHost,
        view: ViewId,
        pattern: &str,
        forward: bool,
    ) -> Vec<Effect> {
        let pattern = if pattern.is_empty() {
            match &self.last_search {
                Some((last, _)) => last.clone(),
                None => return Vec::new(),
            }
        } else {
            pattern.to_string()
        };
        let trigger = if forward { '/' } else { '?' };
        let effects = self.drive_keymap(view, |v, doc, registers| {
            v.keymap
                .submit_prompt(trigger, &pattern, doc, &mut v.selections, registers)
        });
        self.finish_edit_for_view(view);
        let unhandled = self.apply_effects(host, view, effects);
        self.last_search = Some((pattern.clone(), forward));
        self.ex_state.last_pattern = Some(pattern);
        self.sync_search_state(view);
        unhandled
    }

    /// The pattern and direction the last `/`/`?`/`*`/`#`/`gn` search
    /// used, across every view this `Editor` owns — see
    /// [`Self::last_search`] field's own doc. `None` before the first
    /// one.
    pub fn last_search(&self) -> Option<(&str, bool)> {
        self.last_search.as_ref().map(|(p, f)| (p.as_str(), *f))
    }

    /// Copies `view`'s keymap's own last search pattern (if any, and
    /// changed *for this view*) into [`Self::last_search`] and
    /// [`crate::ex::ExState::last_pattern`] — see [`Self::last_search`]
    /// field's own doc. Called after every key [`Self::drive_view_keymap`]
    /// runs and after [`Self::submit_search`]; a no-op for a keymap with
    /// no search grammar of its own (`VsCodeKeymap`'s default).
    ///
    /// Compares against [`Self::view_search_sync`]'s own record for
    /// `view`, not against [`Self::last_search`] directly: a different
    /// view's search can move the session-wide copy between two calls
    /// for *this* view without `view`'s own keymap pattern having
    /// changed at all, and syncing on that difference would stomp the
    /// other view's more recent search back to this one's stale pattern
    /// on the very next keystroke here, even a motion with no search
    /// grammar of its own.
    fn sync_search_state(&mut self, view: ViewId) {
        let Some(v) = self.views.get(&view) else {
            return;
        };
        let Some(pattern) = v.keymap.last_search_pattern() else {
            return;
        };
        let forward = v.keymap.last_search_forward();
        if self
            .view_search_sync
            .get(&view)
            .is_some_and(|(p, f)| p == pattern && *f == forward)
        {
            return;
        }
        let pattern = pattern.to_string();
        self.view_search_sync
            .insert(view, (pattern.clone(), forward));
        self.ex_state.last_pattern = Some(pattern.clone());
        self.last_search = Some((pattern, forward));
    }

    /// Resolves `key` against [`crate::ex::ExState::mappings`] first (see
    /// [`crate::keymap::mapping`]), buffering a growing chord across
    /// calls in this `Editor`'s own per-view pending-keys state while
    /// [`Resolution::Pending`] keeps it open (a multi-key lhs like
    /// `gcc`). [`Resolution::None`] runs the whole buffered sequence
    /// straight through [`Self::handle_key`] — the same keys the keymap
    /// would have seen one at a time had no table ever been in the way —
    /// so a key with no mapping at all still reaches it.
    /// [`Resolution::Matched`] runs the mapping instead: an [`Rhs::Ex`]
    /// line through [`Self::run_command_line`], exactly as if the user
    /// had typed it at the `:` prompt, or an [`Rhs::Keys`] sequence
    /// replayed through [`Self::handle_key`] one key at a time, bypassing
    /// this resolution entirely — so a mapping's own `Keys` rhs can never
    /// resolve into a second mapping (`crate::keymap::mapping`'s own
    /// rule every mapping follows).
    pub fn dispatch_key(
        &mut self,
        host: &mut dyn EditorHost,
        view: ViewId,
        key: Key,
        mods: Modifiers,
    ) -> Vec<Effect> {
        let mode = self.active_map_mode(view);
        let mut keys = self.pending_mapping_keys.remove(&view).unwrap_or_default();
        keys.push((key, mods));
        match self.ex_state.mappings.resolve(mode, &keys) {
            Resolution::None => keys
                .into_iter()
                .flat_map(|(k, m)| self.handle_key(host, view, k, m))
                .collect(),
            Resolution::Pending => {
                self.pending_mapping_keys.insert(view, keys);
                Vec::new()
            }
            Resolution::Matched(rhs) => self.run_mapping_rhs(host, view, &rhs),
        }
    }

    /// Drops any chord [`Self::dispatch_key`] is mid-way through
    /// buffering for `view` without running it — for a host whose own
    /// key routing (a mouse click, a different widget taking focus)
    /// interrupts one before it resolves. A no-op when nothing is
    /// pending; [`Self::set_keymap`] already does this on a keymap
    /// switch.
    pub fn drop_pending_mapping(&mut self, view: ViewId) {
        self.pending_mapping_keys.remove(&view);
    }

    /// Carries out one [`Resolution::Matched`] mapping's rhs — see
    /// [`Self::dispatch_key`]'s own doc.
    fn run_mapping_rhs(
        &mut self,
        host: &mut dyn EditorHost,
        view: ViewId,
        rhs: &Rhs,
    ) -> Vec<Effect> {
        match rhs {
            Rhs::Ex(line) => self.run_command_line(host, view, line),
            Rhs::Keys(keys) => keys
                .iter()
                .flat_map(|(key, mods)| self.handle_key(host, view, key.clone(), *mods))
                .collect(),
        }
    }

    /// `view`'s active [`MapMode`] — only a vim-named keymap has the
    /// Normal/Insert/Visual states `n`/`i`/`v` distinguish between; every
    /// other keymap (and a `view` this `Editor` doesn't hold) resolves
    /// against [`MapMode::Any`], the mode letter a non-modal mapping is
    /// meant to use.
    fn active_map_mode(&self, view: ViewId) -> MapMode {
        let Some(v) = self.views.get(&view) else {
            return MapMode::Any;
        };
        if v.keymap.name() != crate::keymap::VIM_KEYMAP_NAME {
            return MapMode::Any;
        }
        if v.mode_label.is_empty() {
            return MapMode::Normal;
        }
        match quadraui_text::ModeId::from_name(&v.mode_label) {
            Some(quadraui_text::ModeId::Normal) => MapMode::Normal,
            Some(quadraui_text::ModeId::Insert | quadraui_text::ModeId::Replace) => MapMode::Insert,
            Some(
                quadraui_text::ModeId::Visual
                | quadraui_text::ModeId::VisualLine
                | quadraui_text::ModeId::VisualBlock,
            ) => MapMode::Visual,
            _ => MapMode::Any,
        }
    }

    /// Runs `f` against `view_id`'s document, first tagging it as this
    /// view's edit so `Document` can tell its own undo-group state apart
    /// from any other view's — see [`Document::set_edit_owner`].
    fn with_document<R>(
        &mut self,
        view_id: ViewId,
        f: impl FnOnce(&mut Document) -> R,
    ) -> Option<R> {
        let doc_id = self.views.get(&view_id)?.document;
        let doc = self.documents.get_mut(&doc_id)?;
        doc.set_edit_owner(Some(view_id.0));
        Some(f(doc))
    }

    /// `linewise` is whether `pos` names a linewise target
    /// ([`Effect::JumpLinewise`]) rather than an exact one ([`Effect::Jump`]):
    /// once the destination document is known, this resolves onto its
    /// line's first non-blank instead of `pos`'s own column, the same
    /// rule `quadraui_vim::motion::first_non_blank` applies to a
    /// same-document jump before it ever reaches here.
    fn handle_jump(
        &mut self,
        host: &mut dyn EditorHost,
        view_id: ViewId,
        file: Option<String>,
        pos: Pos,
        linewise: bool,
    ) {
        let Some(file) = file else {
            if let Some(v) = self.views.get_mut(&view_id) {
                v.selections = Selections::cursor(pos);
            }
            self.reveal_cursor_fold(view_id);
            return;
        };
        // A document id this `Editor` minted itself (`document_id_string`,
        // fed to every keymap by `Self::new_view`/`Self::set_keymap`/this
        // method) resolves directly against `self.documents` — a jump that
        // never left this `Editor`'s own open documents (`quadraui-vim`'s
        // own cross-file global marks/jumplist) needs no host round-trip.
        // Anything else (a real file path, `gf`-style) still goes through
        // `host.jump`.
        let doc_id = file
            .parse::<u64>()
            .ok()
            .map(DocumentId)
            .filter(|id| self.documents.contains_key(id))
            .or_else(|| host.jump(Some(file), pos));
        if let Some(doc_id) = doc_id {
            if let Some(doc) = self.documents.get(&doc_id) {
                let dest = clamp_cross_document_jump(doc, pos, linewise);
                if let Some(v) = self.views.get_mut(&view_id) {
                    v.document = doc_id;
                    v.selections = Selections::cursor(dest);
                    v.keymap.set_document_id(Some(document_id_string(doc_id)));
                }
                self.reveal_cursor_fold(view_id);
            }
        }
    }
}

/// `pos`, as named by a jump landing in `doc` — a mark or jump-list entry
/// recorded in a different document than the one open when it was set can
/// still name a line or column `doc` no longer has (it may have shrunk, or
/// never had that many lines to begin with), so this clamps into `doc`'s
/// own bounds the same defensive way every same-document jump in
/// `quadraui-vim` itself already does before it ever reaches here. A
/// linewise jump (`` 'A ``, [`Effect::JumpLinewise`]) additionally moves
/// onto `pos.line`'s first non-blank, clamped the same way, instead of
/// keeping `pos`'s own column (`` `A ``, [`Effect::Jump`]).
fn clamp_cross_document_jump(doc: &Document, pos: Pos, linewise: bool) -> Pos {
    let line = pos.line.min(doc.line_count().saturating_sub(1));
    let pos = if linewise {
        quadraui_vim::motion::first_non_blank(doc, line)
    } else {
        Pos::new(line, pos.col)
    };
    let col = pos.col.min(doc.line_len(pos.line).saturating_sub(1));
    Pos::new(pos.line, col)
}

/// This crate's own stable identity string for `id` — what
/// [`Keymap::set_document_id`] is fed on every view/keymap that names
/// `id`, and what [`Editor::handle_jump`] parses back to resolve a jump
/// that never left this `Editor`'s own documents, without a host
/// round-trip.
fn document_id_string(id: DocumentId) -> String {
    id.0.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::{VimHostContext, VimKeymap, VsCodeHostContext, VsCodeKeymap};
    use quadraui_text::{NamedKey, Range, Selection};

    struct NullHost;
    impl EditorHost for NullHost {}

    fn ctrl() -> Modifiers {
        Modifiers::CTRL
    }

    /// `mA` set while a view shows document 1, then `` `A `` typed once
    /// that same view has moved on to document 2 (keeping its keymap —
    /// `Editor::handle_jump`'s own cross-file policy for a real jump),
    /// switches the view's document straight back to document 1: its vim
    /// engine's own document id (fed by [`Editor::new_view`]/
    /// [`document_id_string`]) told the global mark's document apart from
    /// the one open when `` `A `` ran, so it reported
    /// [`quadraui_text::Effect::Jump`] naming document 1 instead of moving
    /// the cursor inside document 2 — and [`Editor::handle_jump`] resolved
    /// that jump with no host configured at all, since it names a
    /// document this `Editor` already has open itself.
    #[test]
    fn a_global_mark_set_in_one_document_jumps_the_same_view_back_to_it() {
        let mut editor = Editor::new();
        let doc1 = editor.open_document("doc one\nsecond line", UndoKind::Linear);
        let doc2 = editor.open_document("doc two", UndoKind::Linear);
        let view = editor.new_view(doc1, Box::new(VimKeymap::new(VimHostContext::default())));

        editor
            .view_mut(view)
            .unwrap()
            .set_selections(Selections::cursor(Pos::new(1, 0)));
        let mut host = NullHost;
        editor.handle_key(&mut host, view, Key::Char('m'), Modifiers::default());
        editor.handle_key(&mut host, view, Key::Char('A'), Modifiers::default());

        // The view moves on to document 2 under the same keymap/engine —
        // exactly what a real `Effect::Jump` would do through
        // `Editor::handle_jump`, reproduced directly here since nothing
        // else in this crate yet emits one that names another open
        // document.
        {
            let v = editor.views.get_mut(&view).unwrap();
            v.document = doc2;
            v.keymap.set_document_id(Some(document_id_string(doc2)));
            v.selections = Selections::cursor(Pos::new(0, 3));
        }

        editor.handle_key(&mut host, view, Key::Char('`'), Modifiers::default());
        editor.handle_key(&mut host, view, Key::Char('A'), Modifiers::default());

        assert_eq!(editor.view(view).unwrap().document(), doc1);
        assert_eq!(
            editor.view(view).unwrap().selections().primary().head,
            Pos::new(1, 0)
        );
    }

    /// `ZZ` (a dead end in vim's own grammar: `quadraui-vim` only binds
    /// `ZZ`/`ZQ` for a host to interpret itself) reports as one two-key
    /// chord through [`Editor::take_unhandled_keys`], not once per key —
    /// `Z` alone is still [`quadraui_text::KeyOutcome::Pending`], so only
    /// the second key's own call appends anything. A plain `x` right
    /// after reports nothing at all.
    #[test]
    fn an_unhandled_chord_is_reported_once_through_take_unhandled_keys() {
        let mut editor = Editor::new();
        let doc = editor.open_document("hi", UndoKind::Linear);
        let view = editor.new_view(doc, Box::new(VimKeymap::new(VimHostContext::default())));
        let mut host = NullHost;

        editor.handle_key(&mut host, view, Key::Char('Z'), Modifiers::default());
        assert_eq!(editor.take_unhandled_keys(view), Vec::<Vec<_>>::new());
        editor.handle_key(&mut host, view, Key::Char('Z'), Modifiers::default());
        assert_eq!(
            editor.take_unhandled_keys(view),
            vec![vec![
                (Key::Char('Z'), Modifiers::default()),
                (Key::Char('Z'), Modifiers::default())
            ]]
        );
        // Draining clears it, and a consumed key after adds nothing new.
        editor.handle_key(&mut host, view, Key::Char('x'), Modifiers::default());
        assert_eq!(editor.take_unhandled_keys(view), Vec::<Vec<_>>::new());
    }

    /// Same cross-document setup as the exact-mark test above, but with
    /// `'A` (apostrophe, linewise) instead of `` `A ``: the destination
    /// line has leading whitespace, so landing on its first non-blank
    /// (rather than the mark's own column, which was 0) is the only way
    /// to tell this apart from an exact jump.
    #[test]
    fn a_linewise_global_mark_jump_lands_on_the_destination_lines_first_non_blank() {
        let mut editor = Editor::new();
        let doc1 = editor.open_document("   indented\nsecond line", UndoKind::Linear);
        let doc2 = editor.open_document("doc two", UndoKind::Linear);
        let view = editor.new_view(doc1, Box::new(VimKeymap::new(VimHostContext::default())));

        editor
            .view_mut(view)
            .unwrap()
            .set_selections(Selections::cursor(Pos::new(0, 0)));
        let mut host = NullHost;
        editor.handle_key(&mut host, view, Key::Char('m'), Modifiers::default());
        editor.handle_key(&mut host, view, Key::Char('A'), Modifiers::default());

        {
            let v = editor.views.get_mut(&view).unwrap();
            v.document = doc2;
            v.keymap.set_document_id(Some(document_id_string(doc2)));
            v.selections = Selections::cursor(Pos::new(0, 3));
        }

        editor.handle_key(&mut host, view, Key::Char('\''), Modifiers::default());
        editor.handle_key(&mut host, view, Key::Char('A'), Modifiers::default());

        assert_eq!(editor.view(view).unwrap().document(), doc1);
        assert_eq!(
            editor.view(view).unwrap().selections().primary().head,
            Pos::new(0, 3)
        );
    }

    /// A mark set in document 1, then document 1 shrinking out from under
    /// it (a different view's edit, say) while the view that set the mark
    /// is looking at document 2 — the cross-file `` `A `` that eventually
    /// returns to document 1 has nothing of its own to clamp against
    /// until `Editor::handle_jump` resolves the destination document, so
    /// it must do the clamping itself rather than trusting the mark's
    /// stale line.
    #[test]
    fn a_cross_document_jump_past_the_destinations_end_clamps_to_its_last_line() {
        let mut editor = Editor::new();
        let doc1 = editor.open_document("a\nb\nc\nd\ne", UndoKind::Linear);
        let doc2 = editor.open_document("only line", UndoKind::Linear);
        let view = editor.new_view(doc1, Box::new(VimKeymap::new(VimHostContext::default())));

        editor
            .view_mut(view)
            .unwrap()
            .set_selections(Selections::cursor(Pos::new(4, 0)));
        let mut host = NullHost;
        editor.handle_key(&mut host, view, Key::Char('m'), Modifiers::default());
        editor.handle_key(&mut host, view, Key::Char('A'), Modifiers::default());

        editor
            .documents
            .get_mut(&doc1)
            .unwrap()
            .apply(Edit::delete(Range::new(Pos::new(1, 0), Pos::new(4, 0))))
            .expect("delete within doc1's own bounds");

        {
            let v = editor.views.get_mut(&view).unwrap();
            v.document = doc2;
            v.keymap.set_document_id(Some(document_id_string(doc2)));
            v.selections = Selections::cursor(Pos::new(0, 0));
        }

        editor.handle_key(&mut host, view, Key::Char('`'), Modifiers::default());
        editor.handle_key(&mut host, view, Key::Char('A'), Modifiers::default());

        assert_eq!(editor.view(view).unwrap().document(), doc1);
        assert_eq!(
            editor.view(view).unwrap().selections().primary().head,
            Pos::new(1, 0)
        );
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
            Pos::new(0, 5)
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
            Pos::new(0, 5)
        );

        // `x` under vim deletes the character the cursor landed on (the
        // space after "hello"), proving the vim engine picked up that exact
        // position rather than resetting to (0, 0).
        editor.handle_key(&mut host, view, Key::Char('x'), Modifiers::default());
        assert_eq!(editor.document(doc).unwrap().text(), "helloworld");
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
    fn a_macros_undo_runs_before_its_next_key() {
        // Neovim (checked with headless `feedkeys(..., 'tx')`): recording
        // `qqxxuq` types `x`, `x`, `u` as three separate synced commands —
        // each its own undo step — leaving `register q` = "xxu" and the
        // buffer at "bcdef" (the `u` undid the second `x`). `@q` then
        // replays "xxu" unsynced: the two `x`s delete two more characters
        // ("cdef", then "def"), and the macro's own `u` syncs that
        // unsynced pair into one step and undoes it — landing back on
        // "bcdef", the state the macro replay started from, not "cdef".
        let mut editor = Editor::new();
        let doc = editor.open_document("abcdef", UndoKind::Linear);
        let view = editor.new_view(doc, Box::new(VimKeymap::new(VimHostContext::default())));
        let mut host = NullHost;
        for c in "qqxxuq@q".chars() {
            editor.handle_key(&mut host, view, Key::Char(c), Modifiers::default());
        }
        assert_eq!(editor.document(doc).unwrap().text(), "bcdef");
        assert!(!editor.has_pending_replay(view));
    }

    /// A macro recorded with no `u` of its own (`register q` = "xx") is one
    /// unsynced block end to end, so a `u` typed *after* `@q` undoes the
    /// whole macro, not just its last key. Neovim (checked with headless
    /// `feedkeys(..., 'tx')`): `qqxxq@qu` on "abcdef" gives "cdef".
    #[test]
    fn undo_after_a_macro_undoes_the_whole_macro_not_just_its_last_key() {
        let mut editor = Editor::new();
        let doc = editor.open_document("abcdef", UndoKind::Linear);
        let view = editor.new_view(doc, Box::new(VimKeymap::new(VimHostContext::default())));
        let mut host = NullHost;
        for c in "qqxxq@qu".chars() {
            editor.handle_key(&mut host, view, Key::Char(c), Modifiers::default());
        }
        assert_eq!(editor.document(doc).unwrap().text(), "cdef");
        assert!(!editor.has_pending_replay(view));
    }

    /// A macro that makes several changes is one host undo step, so each
    /// `u` after it lands where its own step started: the macro's first
    /// change, then each recorded change in turn.
    #[test]
    fn undo_after_a_multi_change_macro_keeps_every_later_undo_cursor_in_step() {
        let mut editor = Editor::new();
        let doc = editor.open_document("abc\ndef\nghi", UndoKind::Linear);
        let view = editor.new_view(doc, Box::new(VimKeymap::new(VimHostContext::default())));
        let mut host = NullHost;
        for c in "qaxjxq@a".chars() {
            editor.handle_key(&mut host, view, Key::Char(c), Modifiers::default());
        }
        assert_eq!(editor.document(doc).unwrap().text(), "bc\nf\nhi");
        let head = |editor: &Editor| editor.view(view).unwrap().selections().primary().head;
        for (text, pos) in [
            ("bc\nef\nghi", Pos::new(1, 0)),
            ("bc\ndef\nghi", Pos::new(1, 0)),
            ("abc\ndef\nghi", Pos::new(0, 0)),
        ] {
            editor.handle_key(&mut host, view, Key::Char('u'), Modifiers::default());
            assert_eq!(editor.document(doc).unwrap().text(), text);
            assert_eq!(head(&editor), pos, "after `u` back to {text:?}");
        }
    }

    #[test]
    fn handle_key_stepped_leaves_the_replay_for_step_replay() {
        let mut editor = Editor::new();
        let doc = editor.open_document("abc", UndoKind::Linear);
        let view = editor.new_view(doc, Box::new(VimKeymap::new(VimHostContext::default())));
        let mut host = NullHost;
        editor.handle_key(&mut host, view, Key::Char('x'), Modifiers::default());
        editor.handle_key_stepped(&mut host, view, Key::Char('.'), Modifiers::default());
        assert!(editor.has_pending_replay(view));
        assert_eq!(editor.document(doc).unwrap().text(), "bc");
        while editor.has_pending_replay(view) {
            editor.step_replay(&mut host, view);
        }
        assert_eq!(editor.document(doc).unwrap().text(), "c");
    }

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

    /// An arrow key mid-Insert starts a new undo step (`:h ins-special-special`):
    /// the session's `End`+`Begin` commits the typing so far, even though
    /// the session's group opened on an earlier key. Neovim:
    /// `ifoo<Left>bar<Esc>u` on "ab" gives "fooab".
    #[test]
    fn vim_arrow_key_mid_insert_starts_a_new_undo_step() {
        let mut editor = Editor::new();
        let doc = editor.open_document("ab", UndoKind::Linear);
        let view = editor.new_view(doc, Box::new(VimKeymap::new(VimHostContext::default())));
        let mut host = NullHost;

        for key in [
            Key::Char('i'),
            Key::Char('f'),
            Key::Char('o'),
            Key::Char('o'),
            Key::Named(NamedKey::Left),
            Key::Char('b'),
            Key::Char('a'),
            Key::Char('r'),
            Key::Named(NamedKey::Escape),
        ] {
            editor.handle_key(&mut host, view, key, Modifiers::default());
        }
        assert_eq!(editor.document(doc).unwrap().text(), "fobaroab");

        editor.handle_key(&mut host, view, Key::Char('u'), Modifiers::default());
        assert_eq!(editor.document(doc).unwrap().text(), "fooab");
        assert_eq!(
            editor.view(view).unwrap().selections.primary().head,
            Pos::new(0, 2)
        );

        editor.handle_key(&mut host, view, Key::Char('u'), Modifiers::default());
        assert_eq!(editor.document(doc).unwrap().text(), "ab");
    }

    /// Blockwise `I` closes its Insert session and replays onto the other
    /// rows within the one `<Esc>` key, as several `Begin`/`End` pairs that
    /// all close before the key returns: they commit as one step, so one
    /// `u` undoes every row.
    #[test]
    fn vim_block_insert_undoes_every_row_in_one_step() {
        let mut editor = Editor::new();
        let doc = editor.open_document("a\na\na", UndoKind::Linear);
        let view = editor.new_view(doc, Box::new(VimKeymap::new(VimHostContext::default())));
        let mut host = NullHost;

        editor.handle_key(&mut host, view, Key::Char('v'), ctrl());
        for key in [
            Key::Char('j'),
            Key::Char('j'),
            Key::Char('I'),
            Key::Char('f'),
            Key::Char('o'),
            Key::Char('o'),
            Key::Named(NamedKey::Escape),
        ] {
            editor.handle_key(&mut host, view, key, Modifiers::default());
        }
        assert_eq!(editor.document(doc).unwrap().text(), "fooa\nfooa\nfooa");

        editor.handle_key(&mut host, view, Key::Char('u'), Modifiers::default());
        assert_eq!(editor.document(doc).unwrap().text(), "a\na\na");
        assert!(
            !editor.document_mut(doc).unwrap().undo(),
            "the whole block insert was one undo step"
        );
    }

    /// `.` replaying a multi-key session (`ofoo<Esc>`) holds the same one
    /// undo group open across every replayed key that a typed `@{reg}`
    /// macro does — a dot-repeat is one undo step whatever key sequence it
    /// replays, not one step per key.
    #[test]
    fn dot_repeat_of_an_insert_session_undoes_as_one_step() {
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

        editor.handle_key(&mut host, view, Key::Char('.'), Modifiers::default());
        assert_eq!(editor.document(doc).unwrap().text(), "hi\nfoo\nfoo");

        assert!(editor.document_mut(doc).unwrap().undo());
        assert_eq!(
            editor.document(doc).unwrap().text(),
            "hi\nfoo",
            "one undo must remove the whole `.` replay, not just its last replayed key"
        );
        assert!(editor.document_mut(doc).unwrap().undo());
        assert_eq!(
            editor.document(doc).unwrap().text(),
            "hi",
            "the original session is still its own, separate undo step"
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

    /// Two views on one document: `A` enters vim Insert and types two
    /// characters, leaving its own undo group open (no `<Esc>` yet). `B`,
    /// a completely different view, then makes its own edit. `B`'s edit
    /// must close `A`'s open group as its own step rather than joining
    /// it, and `undo()` from `B` must succeed right away rather than
    /// being blocked by a group it has no part in.
    #[test]
    fn an_edit_from_another_view_closes_the_open_group_as_its_own_step() {
        let mut editor = Editor::new();
        let doc = editor.open_document("hi", UndoKind::Linear);
        let a = editor.new_view(doc, Box::new(VimKeymap::new(VimHostContext::default())));
        let b = editor.new_view(doc, Box::new(VimKeymap::new(VimHostContext::default())));
        let mut host = NullHost;

        editor.handle_key(&mut host, a, Key::Char('i'), Modifiers::default());
        editor.handle_key(&mut host, a, Key::Char('a'), Modifiers::default());
        editor.handle_key(&mut host, a, Key::Char('b'), Modifiers::default());
        assert_eq!(editor.document(doc).unwrap().text(), "abhi");

        // `B`'s cursor sits on the 'h' `A`'s insert pushed along; `x`
        // deletes it — `B`'s own edit, from a view with no group of its
        // own open.
        editor
            .view_mut(b)
            .unwrap()
            .set_selections(Selections::cursor(Pos::new(0, 2)));
        editor.handle_key(&mut host, b, Key::Char('x'), Modifiers::default());
        assert_eq!(editor.document(doc).unwrap().text(), "abi");

        // The bug: `undo()` from `B` must succeed right now, even though
        // `A`'s own Insert session is still open underneath — it must
        // not be blocked by a group it has no part in.
        assert!(editor.document(doc).unwrap().can_undo());
        let unhandled = editor.apply_effects(&mut host, b, vec![Effect::Undo { count: 1 }]);
        assert!(unhandled.is_empty());
        assert_eq!(
            editor.document(doc).unwrap().text(),
            "abhi",
            "the first undo must revert only B's delete, not A's typed text too"
        );

        // A second undo reverts A's whole typed session as one step —
        // proving B's edit split it off rather than merging into it.
        let unhandled = editor.apply_effects(&mut host, b, vec![Effect::Undo { count: 1 }]);
        assert!(unhandled.is_empty());
        assert_eq!(editor.document(doc).unwrap().text(), "hi");

        // `A`'s own Insert session is still open underneath all this;
        // ending it now records no further step, since nothing has
        // changed since `B`'s interruption flushed it.
        editor.handle_key(
            &mut host,
            a,
            Key::Named(NamedKey::Escape),
            Modifiers::default(),
        );
        assert!(!editor.document(doc).unwrap().can_undo());
    }

    /// `close_view` drops the view immediately; a document with other
    /// views still open on it survives. `close_document` takes every
    /// remaining view on it down too, leaving no orphan that could ever
    /// be reached again.
    #[test]
    fn closing_the_last_view_and_document_frees_them() {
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

        assert!(editor.close_view(a));
        assert!(editor.view(a).is_none());
        assert!(!editor.close_view(a), "closing an already-closed view");
        // `b` and the document itself are untouched.
        assert!(editor.view(b).is_some());
        assert!(editor.document(doc).is_some());

        assert!(editor.close_document(doc));
        assert!(editor.document(doc).is_none());
        assert!(
            editor.view(b).is_none(),
            "closing a document must take every view still open on it down too"
        );
        assert!(
            !editor.close_document(doc),
            "closing an already-closed document"
        );
    }

    /// Closing a view with its own undo group still open (an Insert
    /// session that never saw its `<Esc>`) commits what it had
    /// accumulated rather than silently dropping it — a later undo from
    /// any other view on the document must still be able to reach it.
    #[test]
    fn closing_a_view_mid_insert_commits_its_open_group_first() {
        let mut editor = Editor::new();
        let doc = editor.open_document("hi", UndoKind::Linear);
        let a = editor.new_view(doc, Box::new(VimKeymap::new(VimHostContext::default())));
        let b = editor.new_view(doc, Box::new(VimKeymap::new(VimHostContext::default())));
        let mut host = NullHost;

        editor.handle_key(&mut host, a, Key::Char('i'), Modifiers::default());
        editor.handle_key(&mut host, a, Key::Char('x'), Modifiers::default());
        assert_eq!(editor.document(doc).unwrap().text(), "xhi");

        assert!(editor.close_view(a));

        let unhandled = editor.apply_effects(&mut host, b, vec![Effect::Undo { count: 1 }]);
        assert!(unhandled.is_empty());
        assert_eq!(editor.document(doc).unwrap().text(), "hi");
    }

    /// The exact shape of the "EditorWidget goes dead" bug: an ex `:d`
    /// deletes down past the line the issuing view's own cursor already
    /// sits on. `:d` reports no `Effect::Jump` (see
    /// `quadraui_editor::ex::builtins::delete`), so nothing ever moves
    /// that view's selection directly — [`Editor::edit_document`]'s own
    /// unconditional final clamp is the only thing standing between this
    /// and a cursor left pointing at a line the document no longer has.
    #[test]
    fn edit_document_clamps_the_originating_views_own_cursor_too() {
        use crate::ex::{execute_line, ExState};

        let mut editor = Editor::new();
        let doc = editor.open_document("l1\nl2\nl3\nl4\nl5", UndoKind::Linear);
        let view = editor.new_view(
            doc,
            Box::new(VsCodeKeymap::new(VsCodeHostContext::default())),
        );
        // `G`'s own effect: the cursor sits on the document's last line
        // before the ex command runs.
        editor
            .view_mut(view)
            .unwrap()
            .set_selections(Selections::cursor(Pos::new(4, 0)));

        let mut state = ExState::new();
        editor.edit_document(doc, Some(view), |d| execute_line("2,$d", d, &mut state));

        assert_eq!(editor.document(doc).unwrap().text(), "l1");
        let head = editor.view(view).unwrap().selections().primary().head;
        assert_eq!(
            head.line, 0,
            "the cursor must land inside the one line left"
        );
        assert!(head.col <= 2);
    }

    #[test]
    fn clamp_views_to_document_clamps_by_char_count_not_byte_count() {
        // A multi-byte line: `doc.buffer().line_len` (the `TextBuffer`
        // method the clamp now reads instead of re-decoding the line's
        // text to count it) must still clamp in `char`s, the unit every
        // other position in this crate is counted in -- not bytes, which
        // would clamp a selection well short of this line's real end.
        let mut editor = Editor::new();
        let doc = editor.open_document("héllo\nworld", UndoKind::Linear);
        let view = editor.new_view(
            doc,
            Box::new(VsCodeKeymap::new(VsCodeHostContext::default())),
        );
        editor
            .view_mut(view)
            .unwrap()
            .set_selections(Selections::cursor(Pos::new(0, 99)));

        editor.edit_document(doc, Some(view), |d| {
            d.apply(Edit::insert(Pos::new(1, 0), "")).unwrap();
        });

        let head = editor.view(view).unwrap().selections().primary().head;
        assert_eq!(head, Pos::new(0, 5), "clamped to \"héllo\"'s 5 chars");
    }

    /// The other half of the same bug class: an edit made through
    /// [`Editor::edit_document`] with no key pressed afterwards (a menu
    /// cut/paste/`set_text`) must reach a sibling view immediately, not
    /// sit in the document's pending-edits queue until whichever view
    /// happens to press a key next — which would then also exclude
    /// *that* view from the shift it should have gotten too.
    #[test]
    fn a_menu_style_edit_on_one_view_reaches_the_other_before_its_next_key() {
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
        editor
            .view_mut(b)
            .unwrap()
            .set_selections(Selections::cursor(Pos::new(0, 11)));

        // A "menu" cut on `a`: edited through `edit_document`, not a
        // keymap, and with no key for `b` in between.
        editor.edit_document(doc, Some(a), |doc| {
            doc.apply(Edit::delete(Range::new(Pos::new(0, 0), Pos::new(0, 6))))
        });
        assert_eq!(editor.document(doc).unwrap().text(), "world");
        // `b`'s cursor must already have shifted left by 6, not wait for
        // its own next keystroke to find out about `a`'s edit.
        assert_eq!(
            editor.view(b).unwrap().selections().primary().head,
            Pos::new(0, 5)
        );

        // A key on `b` right afterwards must not move it a second time.
        let mut host = NullHost;
        editor.handle_key(
            &mut host,
            b,
            Key::Named(NamedKey::Left),
            Modifiers::default(),
        );
        assert_eq!(
            editor.view(b).unwrap().selections().primary().head,
            Pos::new(0, 4)
        );
    }

    /// Folds shift the same way selections do: an edit above a fold's
    /// header must move the fold's own line numbers, and an edit that
    /// deletes the header line outright must drop the fold rather than
    /// resync it onto whatever text is left there.
    #[test]
    fn edit_document_shifts_every_views_folds_including_its_own() {
        let mut editor = Editor::new();
        let doc = editor.open_document("a\nb\nc\nd\ne\nf", UndoKind::Linear);
        let a = editor.new_view(
            doc,
            Box::new(VsCodeKeymap::new(VsCodeHostContext::default())),
        );
        let b = editor.new_view(
            doc,
            Box::new(VsCodeKeymap::new(VsCodeHostContext::default())),
        );
        editor.view_mut(a).unwrap().close_fold(3, 5);
        editor.view_mut(b).unwrap().close_fold(3, 5);

        // Insert two new lines above the fold, from `a` — its own fold
        // must shift down by two lines exactly like `b`'s.
        editor.edit_document(doc, Some(a), |doc| {
            doc.apply(Edit::insert(Pos::new(0, 0), "x\ny\n"))
        });
        assert_eq!(
            editor.view(a).unwrap().fold_at(5),
            Some(&crate::view::FoldRegion { start: 5, end: 7 })
        );
        assert_eq!(
            editor.view(b).unwrap().fold_at(5),
            Some(&crate::view::FoldRegion { start: 5, end: 7 })
        );

        // Deleting the whole (shifted) fold's span, header and body
        // together, drops it rather than leaving a degenerate region
        // behind.
        editor.edit_document(doc, None, |doc| {
            doc.apply(Edit::delete(Range::new(Pos::new(5, 0), Pos::new(7, 1))))
        });
        assert!(editor.view(a).unwrap().fold_at(5).is_none());
        assert!(editor.view(b).unwrap().fold_at(5).is_none());
    }

    /// [`Editor::toggle_fold`] forwards to [`View::toggle_fold`] with its
    /// own document split out of the same struct — a caller reaching
    /// [`Editor::view_mut`] and [`Editor::document`] separately could
    /// never hold both at once, since each borrows the whole `Editor` for
    /// its own call.
    #[test]
    fn toggle_fold_closes_and_reopens_an_indent_derived_range() {
        let mut editor = Editor::new();
        let doc = editor.open_document("fn f() {\n    a;\n    b;\n}\nafter", UndoKind::Linear);
        let view = editor.new_view(
            doc,
            Box::new(VsCodeKeymap::new(VsCodeHostContext::default())),
        );

        assert!(editor.toggle_fold(view, 0));
        assert_eq!(
            editor.view(view).unwrap().fold_at(0),
            Some(&crate::view::FoldRegion { start: 0, end: 2 })
        );

        assert!(editor.toggle_fold(view, 0));
        assert!(editor.view(view).unwrap().fold_at(0).is_none());

        assert!(
            !editor.toggle_fold(ViewId(9999), 0),
            "an unopened view has nothing to toggle"
        );
    }

    /// `zfj` (vim's manual fold-create) reaches [`View::close_fold`]
    /// through `Effect::Fold` end to end, and `za` right after reads that
    /// same real fold state back out through
    /// [`crate::keymap::Keymap::sync_folds`]'s per-key snapshot — opening
    /// it once, then reclosing the exact same region a second time
    /// (`View::close_fold`'s own round-trip via `View::fold_defs`).
    #[test]
    fn vim_zfj_creates_a_fold_and_za_toggles_it() {
        let mut editor = Editor::new();
        let doc = editor.open_document("line0\nline1\nline2\nline3", UndoKind::Linear);
        let view = editor.new_view(doc, Box::new(VimKeymap::new(VimHostContext::default())));
        let mut host = NullHost;

        editor.handle_key(&mut host, view, Key::Char('z'), Modifiers::default());
        editor.handle_key(&mut host, view, Key::Char('f'), Modifiers::default());
        editor.handle_key(&mut host, view, Key::Char('j'), Modifiers::default());
        assert_eq!(
            editor.view(view).unwrap().fold_at(0),
            Some(&crate::view::FoldRegion { start: 0, end: 1 })
        );

        editor.handle_key(&mut host, view, Key::Char('z'), Modifiers::default());
        editor.handle_key(&mut host, view, Key::Char('a'), Modifiers::default());
        assert!(
            editor.view(view).unwrap().fold_at(0).is_none(),
            "za opens the fold it just found closed"
        );

        editor.handle_key(&mut host, view, Key::Char('z'), Modifiers::default());
        editor.handle_key(&mut host, view, Key::Char('a'), Modifiers::default());
        assert_eq!(
            editor.view(view).unwrap().fold_at(0),
            Some(&crate::view::FoldRegion { start: 0, end: 1 }),
            "za recloses the exact region zfj defined, not a fresh guess"
        );
    }

    /// `zM` closes every fold defined on the view, open or not; `zR`
    /// opens every one of them back up — real Vim's own "close/open the
    /// lot" regardless of which `z` command defined each one.
    #[test]
    fn vim_zm_closes_every_fold_and_zr_opens_them_all() {
        let mut editor = Editor::new();
        let doc = editor.open_document("a\nb\nc\nd\ne\nf", UndoKind::Linear);
        let view = editor.new_view(doc, Box::new(VimKeymap::new(VimHostContext::default())));
        {
            let v = editor.view_mut(view).unwrap();
            v.close_fold(0, 1);
            v.open_fold(0);
            v.close_fold(3, 4);
        }
        assert!(editor.view(view).unwrap().fold_at(0).is_none());
        assert_eq!(
            editor.view(view).unwrap().fold_at(3),
            Some(&crate::view::FoldRegion { start: 3, end: 4 })
        );

        let mut host = NullHost;
        editor.handle_key(&mut host, view, Key::Char('z'), Modifiers::default());
        editor.handle_key(&mut host, view, Key::Char('M'), Modifiers::default());
        assert_eq!(
            editor.view(view).unwrap().fold_at(0),
            Some(&crate::view::FoldRegion { start: 0, end: 1 }),
            "zM closes the fold za left open too"
        );
        assert_eq!(
            editor.view(view).unwrap().fold_at(3),
            Some(&crate::view::FoldRegion { start: 3, end: 4 })
        );

        editor.handle_key(&mut host, view, Key::Char('z'), Modifiers::default());
        editor.handle_key(&mut host, view, Key::Char('R'), Modifiers::default());
        assert!(editor.view(view).unwrap().fold_at(0).is_none());
        assert!(editor.view(view).unwrap().fold_at(3).is_none());
    }

    fn press(editor: &mut Editor, view: ViewId, keys: &str) {
        let mut host = NullHost;
        for c in keys.chars() {
            editor.handle_key(&mut host, view, Key::Char(c), Modifiers::default());
        }
    }

    fn ctrl_shift() -> Modifiers {
        Modifiers::CTRL.with_shift(true)
    }

    const BLOCK: &str = "fn main() {\n    let x = 1;\n    let y = 2;\n}\nafter";

    /// A host's own `HostHooks` passed to `VimKeymap::new` keep firing once
    /// keys have gone through `Editor::handle_key`, which installs the
    /// view's fold state alongside them on every key.
    #[test]
    fn host_hooks_still_fire_after_keys_reach_the_vim_keymap() {
        #[derive(Debug)]
        struct Autopairs;
        impl quadraui_vim::HostHooks for Autopairs {
            fn autoindent(&self, _line: &str) -> Option<String> {
                Some(">>".to_string())
            }
            fn before_insert_char(
                &self,
                buf: &mut dyn quadraui_text::TextBuffer,
                pos: Pos,
                c: char,
            ) -> Option<Pos> {
                (c == '(').then(|| {
                    buf.apply(quadraui_text::Edit::insert(pos, "()"))
                        .expect("insert at the cursor");
                    Pos::new(pos.line, pos.col + 1)
                })
            }
        }

        let mut editor = Editor::new();
        let doc = editor.open_document("ab", UndoKind::Linear);
        let mut ctx = VimHostContext::default();
        ctx.hooks = Some(std::rc::Rc::new(Autopairs));
        let view = editor.new_view(doc, Box::new(VimKeymap::new(ctx)));

        press(&mut editor, view, "l");
        press(&mut editor, view, "a(");
        let mut host = NullHost;
        editor.handle_key(
            &mut host,
            view,
            Key::Named(NamedKey::Escape),
            Modifiers::default(),
        );
        press(&mut editor, view, "oz");
        editor.handle_key(
            &mut host,
            view,
            Key::Named(NamedKey::Escape),
            Modifiers::default(),
        );

        assert_eq!(
            editor.document(doc).unwrap().text(),
            "ab()\n>>z",
            "the host's autopair and autoindent hooks both ran"
        );
    }

    /// `za` folds an indented block nothing has defined yet, using the
    /// range the document detects there, and `za` again opens it.
    #[test]
    fn vim_za_folds_a_detected_block_with_no_fold_defined() {
        let mut editor = Editor::new();
        let doc = editor.open_document(BLOCK, UndoKind::Linear);
        let view = editor.new_view(doc, Box::new(VimKeymap::new(VimHostContext::default())));

        press(&mut editor, view, "za");
        assert_eq!(
            editor.view(view).unwrap().fold_at(0),
            Some(&crate::view::FoldRegion { start: 0, end: 2 })
        );
        press(&mut editor, view, "za");
        assert!(editor.view(view).unwrap().fold_at(0).is_none());
    }

    /// `zc` from a body line folds the enclosing detected block and lifts
    /// the cursor onto its header.
    #[test]
    fn vim_zc_from_a_body_line_folds_the_enclosing_block() {
        let mut editor = Editor::new();
        let doc = editor.open_document(BLOCK, UndoKind::Linear);
        let view = editor.new_view(doc, Box::new(VimKeymap::new(VimHostContext::default())));
        editor
            .view_mut(view)
            .unwrap()
            .set_selections(Selections::cursor(Pos::new(2, 4)));

        press(&mut editor, view, "zc");
        let v = editor.view(view).unwrap();
        assert_eq!(
            v.fold_at(0),
            Some(&crate::view::FoldRegion { start: 0, end: 2 })
        );
        assert_eq!(v.selections().primary().head.line, 0);
    }

    /// `zM` with the cursor inside a fold's body moves it to the header,
    /// so the next key doesn't reopen the fold to reveal the cursor.
    #[test]
    fn vim_zm_from_a_body_line_stays_closed_after_the_next_key() {
        let mut editor = Editor::new();
        let doc = editor.open_document(BLOCK, UndoKind::Linear);
        let view = editor.new_view(doc, Box::new(VimKeymap::new(VimHostContext::default())));
        {
            let v = editor.view_mut(view).unwrap();
            v.close_fold(0, 2);
            v.open_fold(0);
            v.set_selections(Selections::cursor(Pos::new(1, 4)));
        }

        press(&mut editor, view, "zM");
        press(&mut editor, view, "l");
        let v = editor.view(view).unwrap();
        assert_eq!(
            v.fold_at(0),
            Some(&crate::view::FoldRegion { start: 0, end: 2 })
        );
        assert_eq!(v.selections().primary().head.line, 0);
    }

    /// VS Code's `Ctrl+Shift+[` from a body line folds the enclosing
    /// detected block, and the fold stays closed after `Down`.
    #[test]
    fn vscode_ctrl_shift_bracket_from_a_body_line_folds_and_stays_closed() {
        let mut editor = Editor::new();
        let doc = editor.open_document(BLOCK, UndoKind::Linear);
        let view = editor.new_view(
            doc,
            Box::new(VsCodeKeymap::new(VsCodeHostContext::default())),
        );
        editor
            .view_mut(view)
            .unwrap()
            .set_selections(Selections::cursor(Pos::new(1, 4)));
        let mut host = NullHost;

        editor.handle_key(&mut host, view, Key::Char('['), ctrl_shift());
        assert_eq!(
            editor.view(view).unwrap().fold_at(0),
            Some(&crate::view::FoldRegion { start: 0, end: 2 })
        );
        assert_eq!(
            editor.view(view).unwrap().selections().primary().head.line,
            0
        );

        editor.handle_key(
            &mut host,
            view,
            Key::Named(NamedKey::Down),
            Modifiers::default(),
        );
        assert_eq!(
            editor.view(view).unwrap().fold_at(0),
            Some(&crate::view::FoldRegion { start: 0, end: 2 }),
            "Down from the header doesn't reopen the fold"
        );
    }

    /// `Ctrl+K Ctrl+0` with the cursor inside a defined fold's body
    /// closes it over the cursor without the next key reopening it.
    #[test]
    fn vscode_fold_all_from_a_body_line_stays_closed_after_the_next_key() {
        let mut editor = Editor::new();
        let doc = editor.open_document(BLOCK, UndoKind::Linear);
        let view = editor.new_view(
            doc,
            Box::new(VsCodeKeymap::new(VsCodeHostContext::default())),
        );
        {
            let v = editor.view_mut(view).unwrap();
            v.close_fold(0, 2);
            v.open_fold(0);
            v.set_selections(Selections::cursor(Pos::new(2, 4)));
        }
        let mut host = NullHost;

        editor.handle_key(&mut host, view, Key::Char('k'), ctrl());
        editor.handle_key(&mut host, view, Key::Char('0'), ctrl());
        editor.handle_key(&mut host, view, Key::Char('z'), Modifiers::default());
        let v = editor.view(view).unwrap();
        assert_eq!(
            v.fold_at(0),
            Some(&crate::view::FoldRegion { start: 0, end: 2 })
        );
        assert_eq!(v.selections().primary().head.line, 0);
    }

    /// A search match landing on a line hidden inside a closed fold opens
    /// it immediately — [`Editor::reveal_cursor_fold`]'s own doc explains
    /// why this is the right generic place for it rather than something
    /// `quadraui-vim` decides itself (the engine has no write access to
    /// `View::folds` at all).
    #[test]
    fn a_search_match_inside_a_closed_fold_opens_it() {
        let mut editor = Editor::new();
        let doc = editor.open_document("aaa\nheader\nneedle\nccc", UndoKind::Linear);
        let view = editor.new_view(doc, Box::new(VimKeymap::new(VimHostContext::default())));
        editor.view_mut(view).unwrap().close_fold(1, 2);
        assert!(editor.view(view).unwrap().is_line_hidden(2));

        let mut host = NullHost;
        editor.submit_search(&mut host, view, "needle", true);

        assert!(
            editor.view(view).unwrap().fold_at(1).is_none(),
            "the fold hiding the match opens so the cursor lands somewhere visible"
        );
        assert_eq!(
            editor.view(view).unwrap().selections().primary().head,
            Pos::new(2, 0)
        );
    }

    /// An ex line-address jump (`:3<CR>`) landing on a line hidden inside
    /// a closed fold opens it too — [`Editor::apply_ex_effects`]'s
    /// `Effect::Jump { file: None, .. }` arm goes through the same
    /// [`Editor::reveal_cursor_fold`] call [`Editor::handle_jump`]'s own
    /// no-file branch makes, so every `Effect::Jump` call site behaves
    /// consistently regardless of whether it reached `Editor` through a
    /// key, a search, or the command line.
    #[test]
    fn an_ex_line_jump_inside_a_closed_fold_opens_it() {
        let mut editor = Editor::new();
        let doc = editor.open_document("aaa\nheader\nneedle\nccc", UndoKind::Linear);
        let view = editor.new_view(doc, Box::new(VimKeymap::new(VimHostContext::default())));
        editor.view_mut(view).unwrap().close_fold(1, 2);
        assert!(editor.view(view).unwrap().is_line_hidden(2));

        let mut host = NullHost;
        editor.run_command_line(&mut host, view, "3");

        assert!(
            editor.view(view).unwrap().fold_at(1).is_none(),
            "the fold hiding the jump target opens so the cursor lands somewhere visible"
        );
        assert_eq!(
            editor.view(view).unwrap().selections().primary().head,
            Pos::new(2, 0)
        );
    }

    /// Property-style coverage of the whole bug class, run without a
    /// property-testing dependency: a small, self-contained PRNG drives a
    /// long run of edits from either view, an ex delete, and a host edit
    /// with no view at all — the same mix [`Editor::edit_document`] and
    /// [`Editor::handle_key`] are meant to keep consistent — asserting
    /// after *every* step that every view's selections still point
    /// inside the document.
    #[test]
    fn random_edits_from_two_views_and_ex_and_host_edits_keep_every_selection_in_range() {
        use crate::ex::{execute_line, ExState};

        struct Xorshift32(u32);
        impl Xorshift32 {
            fn next_u32(&mut self) -> u32 {
                let mut x = self.0;
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                self.0 = x;
                x
            }
            fn below(&mut self, bound: usize) -> usize {
                (self.next_u32() as usize) % bound.max(1)
            }
        }

        fn assert_every_selection_in_range(editor: &Editor, doc: DocumentId, views: &[ViewId]) {
            let document = editor.document(doc).unwrap();
            let line_count = document.line_count();
            for &view in views {
                for sel in editor.view(view).unwrap().selections().iter() {
                    for pos in [sel.anchor, sel.head] {
                        assert!(
                            pos.line < line_count,
                            "line {} out of a {}-line document",
                            pos.line,
                            line_count
                        );
                        let len = document.line(pos.line).unwrap().chars().count();
                        assert!(
                            pos.col <= len,
                            "col {} past line {}'s own {} characters",
                            pos.col,
                            pos.line,
                            len
                        );
                    }
                }
            }
        }

        let mut rng = Xorshift32(0x2463_9b19);
        let mut editor = Editor::new();
        let doc = editor.open_document("one\ntwo\nthree\nfour\nfive", UndoKind::Linear);
        let a = editor.new_view(
            doc,
            Box::new(VsCodeKeymap::new(VsCodeHostContext::default())),
        );
        let b = editor.new_view(
            doc,
            Box::new(VsCodeKeymap::new(VsCodeHostContext::default())),
        );
        let mut host = NullHost;
        let mut ex_state = ExState::new();

        for _ in 0..300 {
            match rng.below(4) {
                0 => {
                    let key = [Key::Char('x'), Key::Char('o'), Key::Named(NamedKey::Left)]
                        [rng.below(3)]
                    .clone();
                    editor.handle_key(&mut host, a, key, Modifiers::default());
                }
                1 => {
                    let key = [Key::Char('x'), Key::Char('o'), Key::Named(NamedKey::Right)]
                        [rng.below(3)]
                    .clone();
                    editor.handle_key(&mut host, b, key, Modifiers::default());
                }
                2 => {
                    let line_count = editor.document(doc).unwrap().line_count();
                    let start = rng.below(line_count);
                    let end = (start + rng.below(2)).min(line_count.saturating_sub(1));
                    let line = format!("{start},{end}d");
                    editor.edit_document(doc, Some(a), |d| execute_line(&line, d, &mut ex_state));
                }
                _ => {
                    let line_count = editor.document(doc).unwrap().line_count();
                    let line = rng.below(line_count);
                    editor.edit_document(doc, None, |d| {
                        d.apply(Edit::insert(Pos::new(line, 0), "z\n"))
                    });
                }
            }
            assert_every_selection_in_range(&editor, doc, &[a, b]);
        }
    }

    /// A single `:g//d` that makes more deletes than
    /// `crate::document::MAX_PENDING_EDITS` must still shift a second
    /// view's cursor by *every* one of them, not just the last 512: the
    /// document only drains its pending-edits queue once this whole
    /// `edit_document` call returns, so the queue must stay un-trimmed for
    /// the entire command while a live `Editor` owns the document.
    #[test]
    fn global_delete_past_the_pending_edits_cap_shifts_a_second_view_exactly() {
        use crate::ex::{execute_line, ExState};

        const DELETED: usize = 600;
        const KEPT: usize = 10;
        const CURSOR_OFFSET_IN_KEPT: usize = 5;

        let mut lines: Vec<String> = (0..DELETED).map(|i| format!("DEBUG{i}")).collect();
        lines.extend((0..KEPT).map(|i| format!("keep{i}")));
        let text = lines.join("\n");

        let mut editor = Editor::new();
        let doc = editor.open_document(&text, UndoKind::Linear);
        let a = editor.new_view(
            doc,
            Box::new(VsCodeKeymap::new(VsCodeHostContext::default())),
        );
        let b = editor.new_view(
            doc,
            Box::new(VsCodeKeymap::new(VsCodeHostContext::default())),
        );
        // `b`'s cursor sits on a kept line, well below every line the
        // `:g//d` below is about to delete.
        let b_original_line = DELETED + CURSOR_OFFSET_IN_KEPT;
        editor
            .view_mut(b)
            .unwrap()
            .set_selections(Selections::cursor(Pos::new(b_original_line, 0)));

        let mut state = ExState::new();
        editor.edit_document(doc, Some(a), |d| execute_line("g/DEBUG/d", d, &mut state));

        assert_eq!(editor.document(doc).unwrap().line_count(), KEPT);
        let head = editor.view(b).unwrap().selections().primary().head;
        assert_eq!(
            head.line, CURSOR_OFFSET_IN_KEPT,
            "b's cursor must shift by every one of the {DELETED} deletes, not just the ones \
             left after an un-drained pending-edits queue got capped mid-command"
        );
        assert_eq!(
            editor.document(doc).unwrap().line(head.line).unwrap(),
            format!("keep{CURSOR_OFFSET_IN_KEPT}")
        );
    }

    /// `Editor` owns one register store shared by every view — a `yy` in
    /// one view's vim keymap must already be there for a `p` in a
    /// *different* view, even on a different document, not just the view
    /// that wrote it.
    #[test]
    fn a_yank_in_one_view_pastes_in_another_views_different_document() {
        let mut editor = Editor::new();
        let doc_a = editor.open_document("hello world", UndoKind::Linear);
        let doc_b = editor.open_document("second doc", UndoKind::Linear);
        let a = editor.new_view(doc_a, Box::new(VimKeymap::new(VimHostContext::default())));
        let b = editor.new_view(doc_b, Box::new(VimKeymap::new(VimHostContext::default())));
        let mut host = NullHost;

        // `yy` on view `a`'s document yanks its whole line into the
        // unnamed register.
        editor.handle_key(&mut host, a, Key::Char('y'), Modifiers::default());
        editor.handle_key(&mut host, a, Key::Char('y'), Modifiers::default());

        // `p` on view `b`, a different view on a different document,
        // pastes it right back.
        editor.handle_key(&mut host, b, Key::Char('p'), Modifiers::default());
        assert_eq!(
            editor.document(doc_b).unwrap().text(),
            "second doc\nhello world"
        );
    }

    /// A register a vim keymap wrote survives a round trip through a
    /// different keymap and back — `Editor::set_keymap` always builds (or
    /// is handed) a fresh `VimKeymap`/`VimEngine`, so this only holds
    /// because the register content itself lives in `Editor`'s own
    /// shared store, not in whichever `VimEngine` happened to write it.
    #[test]
    fn a_yank_survives_switching_the_keymap_away_and_back() {
        let mut editor = Editor::new();
        let doc = editor.open_document("hello world", UndoKind::Linear);
        let view = editor.new_view(doc, Box::new(VimKeymap::new(VimHostContext::default())));
        let mut host = NullHost;

        editor.handle_key(&mut host, view, Key::Char('y'), Modifiers::default());
        editor.handle_key(&mut host, view, Key::Char('y'), Modifiers::default());

        editor.set_keymap(
            &mut host,
            view,
            Box::new(VsCodeKeymap::new(VsCodeHostContext::default())),
        );
        editor.set_keymap(
            &mut host,
            view,
            Box::new(VimKeymap::new(VimHostContext::default())),
        );

        editor.handle_key(&mut host, view, Key::Char('p'), Modifiers::default());
        assert_eq!(
            editor.document(doc).unwrap().text(),
            "hello world\nhello world"
        );
    }

    fn vscode_editor(text: &str) -> (Editor, DocumentId, ViewId) {
        let mut editor = Editor::new();
        let doc = editor.open_document(text, UndoKind::Linear);
        let view = editor.new_view(
            doc,
            Box::new(VsCodeKeymap::new(VsCodeHostContext::default())),
        );
        (editor, doc, view)
    }

    fn type_text(editor: &mut Editor, view: ViewId, text: &str) {
        for c in text.chars() {
            editor.handle_key(&mut NullHost, view, Key::Char(c), Modifiers::default());
        }
    }

    fn cursors(editor: &Editor, view: ViewId) -> Vec<Pos> {
        editor
            .view(view)
            .unwrap()
            .selections
            .iter()
            .map(|s| s.head)
            .collect()
    }

    /// VS Code's undo stops: typing `hello world` undoes as ` world`, then
    /// `hello` — word-sized bursts, not one letter at a time — and each
    /// undo/redo puts the cursor back with the text.
    #[test]
    fn vscode_typing_undoes_in_word_sized_bursts_and_restores_the_cursor() {
        let (mut editor, doc, view) = vscode_editor("");
        type_text(&mut editor, view, "hello world");
        assert_eq!(editor.document(doc).unwrap().text(), "hello world");

        editor.handle_key(&mut NullHost, view, Key::Char('z'), ctrl());
        assert_eq!(editor.document(doc).unwrap().text(), "hello");
        assert_eq!(cursors(&editor, view), vec![Pos::new(0, 5)]);

        editor.handle_key(&mut NullHost, view, Key::Char('z'), ctrl());
        assert_eq!(editor.document(doc).unwrap().text(), "");
        assert_eq!(cursors(&editor, view), vec![Pos::new(0, 0)]);

        editor.handle_key(&mut NullHost, view, Key::Char('y'), ctrl());
        assert_eq!(editor.document(doc).unwrap().text(), "hello");
        assert_eq!(cursors(&editor, view), vec![Pos::new(0, 5)]);

        let ctrl_shift = Modifiers::CTRL | Modifiers::SHIFT;
        editor.handle_key(&mut NullHost, view, Key::Char('Z'), ctrl_shift);
        assert_eq!(editor.document(doc).unwrap().text(), "hello world");
        assert_eq!(cursors(&editor, view), vec![Pos::new(0, 11)]);
    }

    /// Typing at three cursors is one undo step, and undoing it puts all
    /// three cursors back where they were.
    #[test]
    fn vscode_multi_cursor_typing_undoes_in_one_step_and_restores_every_cursor() {
        let (mut editor, doc, view) = vscode_editor("a\nb\nc");
        let mut sel = Selections::cursor(Pos::new(0, 1));
        sel.push(Selection::cursor(Pos::new(1, 1)));
        sel.push(Selection::cursor(Pos::new(2, 1)));
        editor.view_mut(view).unwrap().set_selections(sel.clone());

        type_text(&mut editor, view, "xyz");
        assert_eq!(editor.document(doc).unwrap().text(), "axyz\nbxyz\ncxyz");
        let typed = editor.view(view).unwrap().selections.clone();

        editor.handle_key(&mut NullHost, view, Key::Char('z'), ctrl());
        assert_eq!(editor.document(doc).unwrap().text(), "a\nb\nc");
        assert_eq!(editor.view(view).unwrap().selections, sel);
        assert!(!editor.document(doc).unwrap().can_undo());

        editor.handle_key(&mut NullHost, view, Key::Char('y'), ctrl());
        assert_eq!(editor.document(doc).unwrap().text(), "axyz\nbxyz\ncxyz");
        assert_eq!(editor.view(view).unwrap().selections, typed);
    }

    /// A cursor the host moves itself between keys (a mouse click) ends the
    /// burst: the next character starts a step of its own, and undoing it
    /// leaves the first burst's text alone.
    #[test]
    fn vscode_a_host_cursor_move_ends_the_typing_burst() {
        let (mut editor, doc, view) = vscode_editor("");
        type_text(&mut editor, view, "abc");
        editor
            .view_mut(view)
            .unwrap()
            .set_selections(Selections::cursor(Pos::new(0, 1)));
        type_text(&mut editor, view, "X");
        assert_eq!(editor.document(doc).unwrap().text(), "aXbc");

        editor.handle_key(&mut NullHost, view, Key::Char('z'), ctrl());
        assert_eq!(editor.document(doc).unwrap().text(), "abc");
        assert_eq!(cursors(&editor, view), vec![Pos::new(0, 1)]);
        editor.handle_key(&mut NullHost, view, Key::Char('z'), ctrl());
        assert_eq!(editor.document(doc).unwrap().text(), "");
    }

    /// `Enter` and a motion are undo stops of their own; consecutive
    /// `Backspace`s coalesce into one step.
    #[test]
    fn vscode_enter_motions_and_deletes_each_end_a_burst() {
        let (mut editor, doc, view) = vscode_editor("");
        type_text(&mut editor, view, "ab");
        editor.handle_key(
            &mut NullHost,
            view,
            Key::Named(NamedKey::Enter),
            Modifiers::default(),
        );
        type_text(&mut editor, view, "cd");
        for _ in 0..2 {
            editor.handle_key(
                &mut NullHost,
                view,
                Key::Named(NamedKey::Backspace),
                Modifiers::default(),
            );
        }
        assert_eq!(editor.document(doc).unwrap().text(), "ab\n");

        let mut seen = Vec::new();
        while editor.document(doc).unwrap().can_undo() {
            editor.handle_key(&mut NullHost, view, Key::Char('z'), ctrl());
            seen.push(editor.document(doc).unwrap().text());
        }
        assert_eq!(seen, vec!["ab\ncd", "ab\n", "ab", ""]);
    }

    /// Switching away from the VS Code keymap mid-burst commits the burst,
    /// rather than leaving its undo group open for good.
    #[test]
    fn switching_keymaps_mid_vscode_typing_burst_closes_its_group() {
        let (mut editor, doc, view) = vscode_editor("");
        type_text(&mut editor, view, "abc");
        editor.set_keymap(
            &mut NullHost,
            view,
            Box::new(VimKeymap::new(VimHostContext::default())),
        );
        assert!(editor.document_mut(doc).unwrap().undo());
        assert_eq!(editor.document(doc).unwrap().text(), "");
    }

    /// [`Editor::take_last_edits`] reports every edit a key actually made
    /// even though [`Editor::finish_edit`] has already drained the
    /// document's own [`Document::take_pending_edits`] to re-map every
    /// other view — a host with no view of its own to resync (this is
    /// what `quadraui::app::EditorWidget` needs) would otherwise see an
    /// empty queue by the time a key's `handle_key` call returns.
    #[test]
    fn take_last_edits_reports_what_finish_edit_already_drained() {
        let (mut editor, _doc, view) = vscode_editor("");
        type_text(&mut editor, view, "ab");
        let edits = editor.take_last_edits();
        assert_eq!(edits.len(), 2, "one insert per typed character");
        assert_eq!(edits[0], Edit::insert(Pos::new(0, 0), "a"));
        assert_eq!(edits[1], Edit::insert(Pos::new(0, 1), "b"));

        // Draining again reports nothing more until the next key.
        assert!(editor.take_last_edits().is_empty());
        type_text(&mut editor, view, "c");
        assert_eq!(
            editor.take_last_edits(),
            vec![Edit::insert(Pos::new(0, 2), "c")]
        );
    }

    /// Once [`Editor::last_edits`] has dropped an un-drained edit off its
    /// front (more than [`MAX_LAST_EDITS`] piled up between two
    /// [`Editor::take_last_edits`] calls), [`Editor::take_last_edits_overflowed`]
    /// must report `true` so a caller replaying edits incrementally knows
    /// its mirror of the document is now wrong rather than silently
    /// missing the oldest of them.
    #[test]
    fn take_last_edits_overflowed_reports_a_dropped_edit() {
        let (mut editor, _doc, view) = vscode_editor("");
        assert!(
            !editor.take_last_edits_overflowed(),
            "nothing has happened yet"
        );

        // One char per edit: typing `MAX_LAST_EDITS + 1` characters with no
        // drain in between overflows the buffer by exactly one.
        let text: String = "x".repeat(MAX_LAST_EDITS + 1);
        type_text(&mut editor, view, &text);

        assert!(
            editor.take_last_edits_overflowed(),
            "more edits piled up than MAX_LAST_EDITS without a drain"
        );
        // Draining the flag resets it until the next overflow.
        assert!(!editor.take_last_edits_overflowed());
        assert_eq!(editor.take_last_edits().len(), MAX_LAST_EDITS);
    }

    /// An L2-only caller — no `quadraui::app::EditorWidget`, no prompt
    /// widget of any kind — drives `:`, `/` and `:map` entirely through
    /// `Editor`'s own API: [`Editor::run_command_line`] for `:`,
    /// [`Editor::submit_search`] for `/`, and [`Editor::dispatch_key`]
    /// resolving a `:map`-defined binding.
    #[test]
    fn an_l2_only_caller_drives_colon_slash_and_map_with_no_widget() {
        let mut editor = Editor::new();
        let doc = editor.open_document("one\ntwo\nthree", UndoKind::Linear);
        let view = editor.new_view(doc, Box::new(VimKeymap::new(VimHostContext::default())));
        let mut host = NullHost;

        // `:2` — a bare range with no command — jumps to line 2.
        editor.run_command_line(&mut host, view, "2");
        assert_eq!(
            editor.view(view).unwrap().selections().primary().head,
            Pos::new(1, 0)
        );

        // `/three<CR>` through the host's own search entry point, with no
        // widget prompt to collect it.
        editor.submit_search(&mut host, view, "three", true);
        assert_eq!(
            editor.view(view).unwrap().selections().primary().head,
            Pos::new(2, 0)
        );
        assert_eq!(editor.last_search(), Some(("three", true)));

        // `:map n Q :1` defines a Normal-mode mapping with no widget
        // owning the table at all — `ExState::mappings` lives on `Editor`
        // itself. `dispatch_key` resolves the typed `Q` against it
        // directly, running `:1` the same as if it had been typed at a
        // `:` prompt.
        editor.run_command_line(&mut host, view, "map n Q :1");
        let effects = editor.dispatch_key(&mut host, view, Key::Char('Q'), Modifiers::default());
        assert!(
            effects.is_empty(),
            "unexpected unhandled effects: {effects:?}"
        );
        assert_eq!(
            editor.view(view).unwrap().selections().primary().head,
            Pos::new(0, 0)
        );
    }

    #[test]
    fn mappings_text_and_set_mappings_give_a_host_no_widget_access_to_the_table() {
        let mut editor = Editor::new();
        let doc = editor.open_document("one\ntwo", UndoKind::Linear);
        let view = editor.new_view(doc, Box::new(VimKeymap::new(VimHostContext::default())));
        let mut host = NullHost;

        editor.run_command_line(&mut host, view, "map n Q :1");
        assert_eq!(
            editor.mappings_text(),
            "n Q :1\n",
            "mappings_text serialises the same table :map just wrote"
        );
        assert!(editor.mappings().get(MapMode::Normal, "Q").is_some());

        // A host's own `:Keymaps` save handler (or a startup reload from
        // disk) replaces the whole table at once, with no `:map` line at
        // all.
        let mut replacement = MappingTable::new();
        replacement.add(MapMode::Normal, "R", ":2").unwrap();
        editor.set_mappings(replacement);
        assert!(
            editor.mappings().get(MapMode::Normal, "Q").is_none(),
            "set_mappings replaces the table rather than merging into it"
        );
        assert!(editor.mappings().get(MapMode::Normal, "R").is_some());
    }

    /// `/foo<CR>`, then `*` on a *different* word moves the engine's own
    /// last-search pattern — [`Editor::last_search`] (and, through
    /// [`Editor::sync_search_state`], [`crate::ex::ExState::last_pattern`])
    /// tracks whichever one actually ran most recently, so `n` right
    /// after repeats the `*` search rather than the stale `/` one, and an
    /// empty `:s//` reuses the same pattern `*` set.
    #[test]
    fn star_updates_the_shared_search_state_an_empty_substitution_then_reuses() {
        let mut editor = Editor::new();
        let doc = editor.open_document("foo\nbar\nbaz\nbar", UndoKind::Linear);
        let view = editor.new_view(doc, Box::new(VimKeymap::new(VimHostContext::default())));
        let mut host = NullHost;
        editor
            .view_mut(view)
            .unwrap()
            .set_selections(Selections::cursor(Pos::new(2, 1)));

        // `/foo<CR>` — the only "foo" in the document, wrapping around to
        // line 0.
        editor.submit_search(&mut host, view, "foo", true);
        assert_eq!(
            editor.view(view).unwrap().selections().primary().head,
            Pos::new(0, 0)
        );

        // `*` on the "bar" at line 1 — vim's own native grammar, reached
        // through plain `handle_key` with no widget-level interception —
        // searches forward and finds the *other* "bar", at line 3.
        editor
            .view_mut(view)
            .unwrap()
            .set_selections(Selections::cursor(Pos::new(1, 0)));
        editor.handle_key(&mut host, view, Key::Char('*'), Modifiers::default());
        assert_eq!(
            editor.view(view).unwrap().selections().primary().head,
            Pos::new(3, 0)
        );
        // `*` searches for the word under the cursor wrapped in vim's own
        // `\<...\>` word-boundary markers, not the bare word.
        assert_eq!(editor.last_search(), Some(("\\<bar\\>", true)));

        // `n` must repeat *this* search (wrapping back to line 1's
        // "bar"), not the earlier `/foo` one a host-level duplicate of
        // this state would still be holding onto.
        editor.handle_key(&mut host, view, Key::Char('n'), Modifiers::default());
        assert_eq!(
            editor.view(view).unwrap().selections().primary().head,
            Pos::new(1, 0)
        );

        // `:%s//Q/g` with no pattern reuses `*`'s own "bar", replacing
        // both occurrences.
        editor.run_command_line(&mut host, view, "%s//Q/g");
        assert_eq!(editor.document(doc).unwrap().text(), "foo\nQ\nbaz\nQ");
    }

    /// Two views on their own documents, each driven by its own
    /// [`VimKeymap`], share one [`Editor::last_search`] — but a plain
    /// motion key in the view that *isn't* the one that just searched
    /// must not stomp the other view's more recent pattern back to this
    /// view's own stale one. View A runs `/foo`, then view B (whose own
    /// last search is still `bar` from before) presses a bare `j`; after
    /// that, view A's `:s//` must still reuse `foo`, not `bar`.
    #[test]
    fn a_plain_key_in_one_view_does_not_revert_another_views_shared_search() {
        let mut editor = Editor::new();
        let doc_a = editor.open_document("foo\nfoo", UndoKind::Linear);
        let doc_b = editor.open_document("bar\nbar", UndoKind::Linear);
        let view_a = editor.new_view(doc_a, Box::new(VimKeymap::new(VimHostContext::default())));
        let view_b = editor.new_view(doc_b, Box::new(VimKeymap::new(VimHostContext::default())));
        let mut host = NullHost;

        // View B searches for "bar" first, so its own keymap's internal
        // last-search pattern is "bar".
        editor.submit_search(&mut host, view_b, "bar", true);
        assert_eq!(editor.last_search(), Some(("bar", true)));

        // View A then searches for "foo" — the session-wide copy moves
        // to "foo", but view B's own keymap still privately remembers
        // "bar"; nothing has told it otherwise.
        editor.submit_search(&mut host, view_a, "foo", true);
        assert_eq!(editor.last_search(), Some(("foo", true)));

        // A plain motion in view B — no search grammar of its own —
        // must not look like view B just re-searched "bar" and revert
        // the session-wide copy back to it.
        editor.handle_key(&mut host, view_b, Key::Char('j'), Modifiers::default());
        assert_eq!(
            editor.last_search(),
            Some(("foo", true)),
            "a plain key in view B must not revert the session's shared \
             search state back to view B's own stale pattern"
        );

        // So an empty `:s//` run in view A still reuses "foo" — not
        // "bar", which doesn't even appear in `doc_a` to replace.
        editor.run_command_line(&mut host, view_a, "s//Q/g");
        assert_eq!(editor.document(doc_a).unwrap().text(), "foo\nQ");
    }

    /// `:set sw=2 et` copies onto the active keymap through
    /// [`crate::Keymap::apply_set_options`] (`Editor::run_command_line`'s
    /// own last step), so `>>` run right after already uses the new
    /// width — not the two-space-wide stale default [`crate::ex::ExState::ctx`]
    /// itself started at before this ever reached the keymap's own copy.
    #[test]
    fn set_shiftwidth_reaches_the_keymap_before_the_next_indent() {
        let mut editor = Editor::new();
        let doc = editor.open_document("x", UndoKind::Linear);
        let view = editor.new_view(doc, Box::new(VimKeymap::new(VimHostContext::default())));
        let mut host = NullHost;

        editor.run_command_line(&mut host, view, "set sw=2 et");
        editor.handle_key(&mut host, view, Key::Char('>'), Modifiers::default());
        editor.handle_key(&mut host, view, Key::Char('>'), Modifiers::default());
        assert_eq!(editor.document(doc).unwrap().text(), "  x");
    }

    /// `:y`/`:pu` read and write the same register store the view's
    /// keymap does: a Normal-mode `yy` is there for `:pu`, and an ex
    /// `:y a` is there for a Normal-mode `"ap`.
    #[test]
    fn ex_yank_and_put_share_registers_with_the_keymap() {
        use quadraui_text::RegisterStore;

        let mut editor = Editor::new();
        let doc = editor.open_document("a\nb", UndoKind::Linear);
        let view = editor.new_view(doc, Box::new(VimKeymap::new(VimHostContext::default())));
        let mut host = NullHost;
        let mut keys = |editor: &mut Editor, text: &str| {
            for c in text.chars() {
                editor.handle_key(&mut host, view, Key::Char(c), Modifiers::default());
            }
        };

        keys(&mut editor, "yy");
        editor.run_command_line(&mut NullHost, view, "pu");
        assert_eq!(editor.document(doc).unwrap().text(), "a\na\nb");

        editor.run_command_line(&mut NullHost, view, "3y q");
        keys(&mut editor, "gg\"qP");
        assert_eq!(editor.document(doc).unwrap().text(), "b\na\na\nb");
        assert_eq!(
            editor.registers().get_register('q'),
            Some(("b\n".to_string(), true))
        );
    }
}
