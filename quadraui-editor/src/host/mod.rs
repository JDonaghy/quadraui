//! [`EditorHost`]: the verbs [`crate::Editor`]'s default effect handling
//! delegates to the application embedding this crate — everything an
//! `Effect` can ask for that isn't already a `Document`/view-local
//! concern.
//!
//! Every method has a default no-op/`None` body, so a host that only
//! cares about a few of them (or none, for a quick smoke test) still
//! compiles with a one-line `impl EditorHost for MyHost {}`.
//!
//! # Example
//!
//! A complete host in under 50 lines: an in-memory "disk" for `save`, an
//! in-memory table for `jump`, and a `Vec` collecting every status
//! message — exactly what [`crate::Editor::handle_key`]'s default
//! effect handling calls.
//!
//! ```
//! use std::collections::HashMap;
//! use quadraui_editor::{DocumentId, EditorHost};
//! use quadraui_text::Pos;
//!
//! struct DemoHost {
//!     saved: HashMap<DocumentId, String>,
//!     files: HashMap<String, DocumentId>,
//!     messages: Vec<String>,
//!     clipboard: Option<(String, bool)>,
//! }
//!
//! impl EditorHost for DemoHost {
//!     fn clipboard_get(&mut self) -> Option<(String, bool)> {
//!         self.clipboard.clone()
//!     }
//!
//!     fn clipboard_set(&mut self, text: String, linewise: bool) {
//!         self.clipboard = Some((text, linewise));
//!     }
//!
//!     fn save(&mut self, doc: DocumentId, text: &str) {
//!         self.saved.insert(doc, text.to_string());
//!     }
//!
//!     fn jump(&mut self, file: Option<String>, _pos: Pos) -> Option<DocumentId> {
//!         file.and_then(|name| self.files.get(&name).copied())
//!     }
//!
//!     fn message(&mut self, text: String) {
//!         self.messages.push(text);
//!     }
//! }
//!
//! // Drive an `Editor` through this host: select "hello" and copy it —
//! // `Effect::ClipboardSet` routes to `DemoHost::clipboard_set` without the
//! // caller ever touching an `Effect` itself.
//! use quadraui_editor::{Editor, UndoKind, VsCodeKeymap};
//! use quadraui_text::{Key, Modifiers, Selection, Selections};
//!
//! let mut editor = Editor::new();
//! let doc = editor.open_document("hello world", UndoKind::Linear);
//! let view = editor.new_view(doc, Box::new(VsCodeKeymap::new(Default::default())));
//! let mut host = DemoHost {
//!     saved: HashMap::new(),
//!     files: HashMap::new(),
//!     messages: Vec::new(),
//!     clipboard: None,
//! };
//!
//! editor
//!     .view_mut(view)
//!     .unwrap()
//!     .set_selections(Selections::single(Selection::new(Pos::new(0, 0), Pos::new(0, 5))));
//! editor.handle_key(
//!     &mut host,
//!     view,
//!     Key::Char('c'),
//!     Modifiers { ctrl: true, ..Default::default() },
//! );
//! assert_eq!(host.clipboard, Some(("hello".to_string(), false)));
//! ```
use crate::view::DocumentId;
use quadraui_text::Pos;

/// Host verbs an `Effect` (or a host's own explicit call, for [`Self::save`])
/// can ask the embedding application to perform. [`crate::Editor`] never
/// calls these directly from user input — only from its own default
/// effect handling (or a host's own explicit [`crate::Editor::save`] call).
pub trait EditorHost {
    /// The host's clipboard contents, if any — answers an
    /// [`quadraui_text::Effect::ClipboardGet`] the active keymap returned.
    /// The default returns `None`; [`crate::Editor`] falls back to its own
    /// in-process clipboard when this does, so copy/paste still works for
    /// a host with no real clipboard integration.
    fn clipboard_get(&mut self) -> Option<(String, bool)> {
        None
    }

    /// Sets the host's clipboard — an [`quadraui_text::Effect::ClipboardSet`]
    /// the active keymap returned. [`crate::Editor`] also keeps its own
    /// in-process copy regardless, as the fallback [`Self::clipboard_get`]
    /// reads from.
    fn clipboard_set(&mut self, text: String, linewise: bool) {
        let _ = (text, linewise);
    }

    /// Persists `doc`'s current `text`, with each line's own terminator
    /// (`"\r\n"`, `"\n"` or `"\r"`) — called by [`crate::Editor::save`],
    /// which a host's own save shortcut calls directly (no `Effect` names
    /// "save": neither L1 engine's `:`-command grammar is wired to one
    /// yet).
    fn save(&mut self, doc: DocumentId, text: &str) {
        let _ = (doc, text);
    }

    /// Resolves `file` (or the current document, if `None`) to a
    /// [`DocumentId`] this host has open at `pos` — an
    /// [`quadraui_text::Effect::Jump`] naming another file, e.g. vim's
    /// global marks or jumplist. Returns `None` if the host can't (or
    /// won't) open it; [`crate::Editor`]'s default handling then leaves
    /// the requesting view where it was.
    fn jump(&mut self, file: Option<String>, pos: Pos) -> Option<DocumentId> {
        let _ = (file, pos);
        None
    }

    /// An engine command this crate has no built-in meaning for —
    /// [`quadraui_text::Effect::HostCommand`], e.g. an unrecognised vim
    /// `:`-command or VS Code's `"goToLine"`. This is also how
    /// [`crate::keymap::KEYMAP_TOGGLE_COMMAND`]/
    /// [`crate::keymap::KEYMAP_SET_COMMAND`] reach a host, whether from a
    /// palette/menu binding or from the `:set keymap=` ex form — a host
    /// parses `name`/`args` with
    /// [`crate::keymap::KeymapCommand::from_command`] and switches through
    /// [`crate::Editor::set_keymap`] (quadraui's `app` layer does this in
    /// `EditorWidget::apply_keymap_command`, the reference other hosts
    /// copy).
    fn unknown_command(&mut self, name: String, args: Vec<String>) {
        let _ = (name, args);
    }

    /// A user-facing status message — [`quadraui_text::Effect::Message`].
    fn message(&mut self, text: String) {
        let _ = text;
    }
}
