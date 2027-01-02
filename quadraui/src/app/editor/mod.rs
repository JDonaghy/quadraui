//! [`EditorWidget`]: a text editor in a [`super::View`] — a
//! `quadraui_editor::Editor` session (document, view, undo, vim/VS Code
//! keymap) rendered through the [`crate::Editor`] widget primitive.
//!
//! The widget is app state: the view holds an `EditorWidget`, puts
//! [`EditorWidget::node`] in its tree, and hands every [`EditorInput`] that
//! node reports back to [`EditorWidget::update`]. Rendering builds one
//! [`crate::Editor`] descriptor per frame from the session's
//! [`quadraui_editor::View`]: the visible lines of the document with their
//! syntax spans, the primary cursor (block in vim's Normal/Visual modes, a
//! bar otherwise), the primary selection, and every extra cursor and
//! selection. Paint, hit-testing and pointer routing are the primitive's
//! own; this module only translates between the two models.
//!
//! Input reaches the session three ways. A key press while the editor holds
//! keyboard focus goes through the view's [`quadraui_editor::Keymap`]
//! ([`quadraui_editor::Editor::handle_key`]), so undo, mode switches and
//! clipboard all follow the keymap's own grammar. A pointer press places
//! the primary cursor (Shift extends the selection, a drag extends it
//! further), and the wheel scrolls. [`crate::UiEvent::ClipboardPaste`] —
//! the runtime's own Ctrl-V/Cmd-V interception, a terminal's bracketed
//! paste, or a host feeding [`EditorInput::paste`] directly — inserts at
//! the primary cursor with no keymap grammar in the way at all (see
//! [`EditorWidget::paste_clipboard_text`]), since by the time it arrives
//! the raw key press that triggered it never reached either keymap.
//! Each input carries the size the editor was placed at, so the scroll
//! position follows the cursor at the real viewport size.
//!
//! The reverse direction — this widget's own clipboard reaching the OS —
//! goes through [`Host::clipboard_get`]/[`Host::clipboard_set`] for VS
//! Code's `Ctrl+C`/`Ctrl+X`/`Ctrl+V` and vim's `"+`/`"*` writes (every one
//! of which the active keymap turns into
//! [`quadraui_text::Effect::ClipboardSet`]/`ClipboardGet`), through
//! [`quadraui_editor::registers::Registers::set_clipboard_source`] for
//! vim's `"+p`/`"*p` reads, which bypass `Effect` entirely, and through
//! the same leg for the keymap-neutral [`EditorWidget::copy`]/
//! [`EditorWidget::cut`]/[`EditorWidget::paste`]. Every leg reads and
//! writes the real OS clipboard on a build with `tui`, `gtk`, `macos` or
//! `win` enabled (see [`os_clipboard_handle`]'s own doc) and falls back to
//! this widget's in-process mirror otherwise, the same one every other
//! build always used. [`install_os_clipboard`] lets
//! a host (or a test, with a fake — see `tests::FakeClipboard`) install
//! the exact [`crate::backend::Clipboard`] this leg reaches through
//! instead of the default one built the first time it's needed;
//! [`EditorWidget::take_copied_text`] reports the text any copy —
//! keymap-driven or [`EditorWidget::copy`]/[`EditorWidget::cut`] — just
//! left there, for a host that wants its own copy confirmation.
//!
//! Layered on top of that, in vim's Normal mode, `:`/`/`/`?` open a
//! built-in [`cmdline::Prompt`] (see [`EditorWidget::prompt_kind`]/
//! [`EditorWidget::prompt_input`], and [`EditorWidget::with_command_line`]
//! to turn the trigger off and drive it from an app's own key instead):
//! `:` runs its line through [`quadraui_editor::Editor::run_command_line`]
//! once Enter submits it; `/`/`?` search through
//! [`quadraui_editor::Editor::submit_search`], highlighting every match
//! while the prompt is open and jumping to the nearest one on submit,
//! with `n`/`N` left to reach vim's own native grammar unintercepted
//! (`*`/`#`/`gn` already update the same session-wide search state
//! [`quadraui_editor::Editor::last_search`] tracks, so they stay in
//! step). All three also open from Visual mode: `:` pre-fills `'<,'>`
//! and leaves Visual once the line runs (`:h v_:`); `/`/`?` stay in
//! Visual, submit extending the selection to the match and Escape
//! leaving it exactly as it was (`:h v_/`). [`EditorWidget::mode_label`]
//! reports `"Command"`/`"Search"` while either is open, so a status line
//! built from it (see
//! `examples/common/editor_widget.rs`) reflects the prompt with no
//! special-casing of its own. While open, `Left`/`Right`/`Home`/`End`
//! move the prompt's own cursor ([`EditorWidget::prompt_cursor`]),
//! `Ctrl-U`/`Ctrl-W` edit it in bulk, and `Up`/`Down` browse its
//! history — [`cmdline::Prompt`]'s own doc has the details.
//!
//! [`EditorWidget::undo`]/[`EditorWidget::redo`]/[`EditorWidget::cut`]/
//! [`EditorWidget::copy`]/[`EditorWidget::paste`]/
//! [`EditorWidget::select_all`] act on the document and primary selection
//! directly, independent of either keymap's own grammar for the same
//! operation — a menu item or toolbar button calls one of these with no
//! key to synthesize, where driving [`EditorWidget::update`] would need
//! one that means the right thing in whichever keymap happens to be
//! active.

mod cmdline;
mod keys;

use std::cell::{Ref, RefCell, RefMut};
use std::rc::Rc;

use quadraui_editor::decorations::{bracket_match, indent_guides};
use quadraui_editor::{
    DecorationId, DecorationStyle, Decorations, DiagnosticSeverity as EdDiagnosticSeverity,
};
use quadraui_editor::{Document, DocumentId, EditorHost, VimKeymap, VsCodeKeymap};
use quadraui_editor::{Editor as Session, GitLineStatus as EdGitLineStatus, Keymap};
use quadraui_editor::{UndoKind, View as SessionView, ViewId};
#[cfg(feature = "syntax")]
use quadraui_syntax::{Syntax, SyntaxLanguage, SyntaxReparseOutcome};
use quadraui_text::{
    CommandId, Edit, EditError, Effect, Key as TextKey, Modifiers as TextModifiers, Pos, Range,
    RegisterStore, Selection, Selections, TextBuffer,
};

use super::node::{widget, Node};
use crate::behaviour::scroll::ensure_visible;
use crate::compose::widget_host;
use crate::event::{Key, NamedKey, Rect, UiEvent};
use crate::interactive::{Interactive, PointerKind};
use crate::primitive::{LayoutCtx, Primitive};
use crate::primitives::editor::{
    AnnotationRun, CursorPos, CursorShape, DiagnosticMark, DiagnosticSeverity, Editor,
    EditorCursor, EditorEvent, EditorHit, EditorLine, EditorSelection, EditorState,
    EditorStyledSpan, GitLineStatus, SelectionKind, SpellMark, Style,
};
#[cfg(feature = "syntax")]
use crate::theme::Theme;
use crate::types::Modifiers;
use crate::types::WidgetId;

use cmdline::Prompt;
pub use cmdline::PromptKind;

/// The fewest document lines a descriptor carries.
const MIN_ROWS: usize = 200;

/// Computes the syntax spans of one document line: given the line's
/// index and text (no trailing newline), its styled byte ranges.
pub type Highlighter = Box<dyn Fn(usize, &str) -> Vec<EditorStyledSpan>>;

/// An editing session shown through the [`crate::Editor`] primitive.
///
/// ```no_run
/// use quadraui::app::EditorWidget;
/// use quadraui::prelude::*;
///
/// struct Notes {
///     editor: EditorWidget,
/// }
///
/// impl View for Notes {
///     type Msg = quadraui::app::EditorInput;
///     fn view(&self) -> Node<Self::Msg> {
///         self.editor.node(|input| input)
///     }
///     fn update(&mut self, input: Self::Msg) -> Command {
///         self.editor.update(input);
///         Command::None
///     }
/// }
///
/// fn main() -> Result<(), quadraui::RunError> {
///     run_native(Notes {
///         editor: EditorWidget::vim("notes", "hello"),
///     })
/// }
/// ```
pub struct EditorWidget {
    id: WidgetId,
    /// Shared so [`EditorWidget::from_shared_session`] can build a second
    /// widget that aliases the same [`quadraui_editor::Editor`] (and
    /// through it the same documents, registers and global marks) rather
    /// than owning a separate one — see [`EditorWidget::shared_session`].
    /// A single-widget session (the common case, built by
    /// [`EditorWidget::new`]/[`EditorWidget::from_session`]) just holds
    /// the only `Rc` there is.
    session: Rc<RefCell<Session>>,
    /// The clipboard entry [`EditorWidget::copy`]/[`EditorWidget::cut`]
    /// write and [`EditorWidget::paste`] reads; the keymap's own
    /// clipboard effects reach the same entry through [`Host`].
    clipboard: Clipboard,
    view: ViewId,
    highlighter: Option<Highlighter>,
    line_numbers: bool,
    message: Option<String>,
    /// The `:`/`/`/`?` prompt's transient typed-so-far state while one is
    /// open; `None` the rest of the time.
    prompt: Option<Prompt>,
    /// The pattern [`quadraui_editor::Editor::last_search`] held the last
    /// time `:noh[lsearch]` ran, if it's still the most recent one — see
    /// [`EditorWidget::highlight_pattern`]. `:noh` itself has no opinion
    /// on what `*`/`#`/`gn`/`n`/`N` should keep doing (vim's own grammar,
    /// reached with no interception from this widget at all, already
    /// drives all of those through the session's own search state), only
    /// on whether this widget's own incremental-highlight paint should
    /// currently show it — so this names the pattern to hide rather than
    /// clearing the session's shared state outright, which the very next
    /// key would otherwise resync right back from the keymap's own
    /// memory of it. [`EditorWidget::run_search`] clears this
    /// unconditionally on the very next `/`/`?` this widget's own prompt
    /// submits, same as real vim turning `'hlsearch'` back on for any
    /// search command — even one that lands back on the pattern `:noh`
    /// just suppressed.
    hlsearch_suppressed_for: Option<String>,
    /// Whether a bare `:`/`/`/`?` keypress in vim's Normal mode opens the
    /// built-in prompt (on by default) — see
    /// [`EditorWidget::with_command_line`].
    auto_prompt: bool,
    /// Whether this widget re-indents the lines `=` (or `<`/`>`-style
    /// counted `==`, `gg=G`, Visual `=`) names, on by default — see
    /// [`EditorWidget::set_auto_reindent`]. An app that wants to drive
    /// its own indenter (an LSP `textDocument/rangeFormatting`, say)
    /// turns this off and reads the same `CommandId::INDENT`
    /// [`Effect::HostCommand`] back out of [`EditorWidget::update`]/
    /// [`EditorWidget::take_host_commands`] instead, the same place it
    /// would have gone with no built-in indenter at all.
    auto_reindent: bool,
    /// Set when the open `:` prompt was triggered from Visual mode (`:h
    /// v_:`) — the engine's own mode/selection is left exactly as Visual
    /// left it for as long as the prompt stays open, so
    /// [`Session::run_command_line`] still sees that selection and
    /// resolves `'<,'>` from it; once the prompt closes (submitted or
    /// cancelled), [`EditorWidget::update_prompt`] sends the engine a
    /// synthetic `<Esc>` to leave Visual for real, the way pressing `:`
    /// in real vim does up front. `false` whenever no prompt opened this
    /// way is in progress.
    prompt_leaves_visual: bool,
    /// Submitted `:` command lines, oldest first, `Up`/`Down` on the open
    /// prompt (`Prompt::history_up`/`Prompt::history_down`) browses —
    /// vim's own `:`-history (`:h cmdline-history`).
    cmdline_history: Vec<String>,
    /// Submitted `/`/`?` search patterns, oldest first — vim's own
    /// search history, shared by both directions the same way vim
    /// itself keeps one history for `/` and `?` together.
    search_history: Vec<String>,
    /// `Effect::HostCommand`s the active keymap routed straight to
    /// [`EditorHost::unknown_command`] (bypassing the `:` command line
    /// entirely — e.g. an unrecognised VS Code command) since the last
    /// [`EditorWidget::take_host_commands`] call. Distinct from a
    /// submitted `:` command line's own unhandled [`Effect::HostCommand`],
    /// which [`EditorWidget::update`] returns directly (see
    /// [`EditorWidget::run_command_line`]) — a binding exposing both as
    /// separate semantic events (a `:w`-style "command" vs. this
    /// "host_command") tells them apart by which of the two it came from.
    host_commands: Vec<(String, Vec<String>)>,
    /// The text a copy left on the clipboard since the last
    /// [`EditorWidget::take_copied_text`] call — see that method's own
    /// doc.
    copied_text: Option<String>,
    /// The palette [`EditorWidget::with_language`] maps a
    /// [`quadraui_syntax::Syntax`] scope name through, when the document
    /// carries one and no [`EditorWidget::with_highlighter`] override is
    /// set — see [`EditorWidget::with_theme`]. `Theme::default`'s dark
    /// palette until an app sets its own.
    #[cfg(feature = "syntax")]
    theme: Theme,
    /// Diagnostics, gutter signs, spell errors, ghost text, semantic
    /// tokens, blame and search matches anchored to this widget's own
    /// document — see [`EditorWidget::decorations_mut`]. Shifted (or
    /// dropped) by every edit [`EditorWidget::update`] makes, through
    /// [`Session::take_last_edits`], so a host never has to re-anchor a
    /// diagnostic itself just because a line moved.
    decorations: Decorations,
    /// Every edit [`EditorWidget::sync_decorations`] has drained from the
    /// session since [`EditorWidget::take_last_edits`] was last called, in
    /// order, capped at [`MAX_PENDING_EDITS`]. The widget drains
    /// [`Session::take_last_edits`] itself to shift [`Self::decorations`],
    /// so this is where a host that also mirrors the edits reads them.
    pending_edits: Vec<Edit>,
    /// Whether an edit was dropped off [`Self::pending_edits`]' front (or
    /// the session's own buffer overflowed) since
    /// [`EditorWidget::take_last_edits_overflowed`] was last called.
    pending_edits_overflowed: bool,
    /// Column width [`quadraui_editor::decorations::indent_guides::for_line`]
    /// draws a guide rule at every multiple of — `0` (the default) draws
    /// none, since this crate has no tabstop of its own to default to
    /// (each keymap's own `ctx` carries one, but neither is reachable
    /// generically here) — see [`EditorWidget::with_indent_width`].
    indent_width: usize,
    /// Refuses every edit with [`Self::message`] set, while leaving
    /// navigation, selection, search and copy untouched — see
    /// [`EditorWidget::set_read_only`].
    read_only: bool,
    /// The pattern and direction [`EditorWidget::find`] last searched
    /// for, [`EditorWidget::find_next`]/[`EditorWidget::find_prev`]'s own
    /// state — independent of [`quadraui_editor::Editor::last_search`],
    /// which only vim's native `/`/`?`/`*`/`#`/`gn` grammar drives (see
    /// [`EditorWidget::run_search`]'s own doc for why this widget's
    /// keymap-neutral find can't share that state: it has to work the
    /// same under a keymap, like `VsCodeKeymap`, with no search grammar
    /// of its own to drive it). `None` before the first [`EditorWidget::find`].
    last_find: Option<(String, bool)>,
    /// The drag/scrollbar gesture in progress, for
    /// [`EditorWidget::handle_ui_event_at`]'s own translation of a raw
    /// pointer [`UiEvent`] into the [`EditorEvent`] [`crate::Editor`]'s
    /// [`crate::interactive::Interactive::handle`] would report from
    /// inside a [`super::View`]/`FrameTree` host. A `View` host keeps the
    /// same state in [`crate::interactive::EventCx`]'s own per-widget
    /// store instead; this is its stand-in for a host with none.
    pointer_state: EditorState,
}

/// One input for an [`EditorWidget`], reported by its
/// [`EditorWidget::node`] and applied by [`EditorWidget::update`].
#[derive(Clone, Debug, PartialEq)]
pub struct EditorInput {
    kind: InputKind,
    /// The text area the editor was placed at, in (rows, cols).
    viewport: Option<(usize, usize)>,
}

#[derive(Clone, Debug, PartialEq)]
enum InputKind {
    Key {
        key: Key,
        mods: Modifiers,
    },
    Place {
        line: usize,
        col: usize,
        extend: bool,
    },
    /// A double-click: select the word (or the run of whitespace or
    /// punctuation) at `line`/`col`. `extend` (Shift held) keeps the
    /// current anchor and grows the selection to the far edge of that
    /// run instead of replacing it.
    SelectWord {
        line: usize,
        col: usize,
        extend: bool,
    },
    Scroll {
        lines: isize,
    },
    /// A left click on the gutter's fold-marker column — [`Self::node`]'s
    /// own `on_leaf` closure (and [`EditorWidget::handle_ui_event_at`]/
    /// [`EditorWidget::translate_input`]) only produce this for
    /// [`EditorHit::Gutter`]'s own marker column, never for a click
    /// anywhere else in the gutter. `line` isn't necessarily a fold
    /// header: the producer has no view or document to check against, so
    /// it fires for any row in that column. [`EditorWidget::update`]
    /// checks [`EditorWidget::fold_marker_at`] before resolving this
    /// through [`quadraui_editor::view::View::toggle_fold`] (vim's `za`);
    /// a click on a row with no marker places the cursor there instead,
    /// like a click anywhere else in the gutter.
    ToggleFold {
        line: usize,
    },
    /// Text that arrived from outside the process — a terminal's
    /// bracketed paste, a native Ctrl-V/Cmd-V, or a GTK/macOS/Win paste
    /// menu item — to insert at the primary cursor as one undo step,
    /// independent of the active keymap's own paste grammar. See
    /// [`EditorWidget::paste_clipboard_text`]. While the `:`/`/`/`?`
    /// prompt is open, this types into the prompt instead (its newlines
    /// and carriage returns dropped, since the prompt is always one
    /// line), the same as [`InputKind::Key`] already does for a typed
    /// character.
    Paste(String),
}

impl EditorInput {
    /// A key press, as the focused editor would report it.
    pub fn key(key: Key, mods: Modifiers) -> Self {
        Self {
            kind: InputKind::Key { key, mods },
            viewport: None,
        }
    }

    /// The key press this input carries, if it is one — for a view that
    /// takes some keys (a quit shortcut) before the editor sees them.
    pub fn as_key(&self) -> Option<(&Key, Modifiers)> {
        match &self.kind {
            InputKind::Key { key, mods } => Some((key, *mods)),
            _ => None,
        }
    }

    /// A pointer press or drag that places the primary cursor at
    /// `line`/`col` (0-indexed), extending the current selection to it
    /// instead of replacing it when `extend` is set (a held Shift, or a
    /// drag after the initial press).
    ///
    /// [`EditorWidget::node`] already builds this from the
    /// [`crate::primitives::editor::EditorEvent::Pointer`] a view's
    /// `FrameTree` routing reports; this constructor is for a host that
    /// places the cursor from its own pointer handling instead — one
    /// with no [`super::View`]/`FrameTree` of its own, translating a
    /// native pointer event straight into an [`EditorInput`]. Pair with
    /// [`EditorWidget::set_viewport_size`], since this carries no
    /// viewport of its own.
    pub fn place(line: usize, col: usize, extend: bool) -> Self {
        Self {
            kind: InputKind::Place { line, col, extend },
            viewport: None,
        }
    }

    /// A double-click that selects the word (or the run of whitespace or
    /// punctuation) at `line`/`col` (0-indexed). `extend` keeps the
    /// current anchor and grows the selection to the far edge of that
    /// run instead of replacing it (a held Shift).
    ///
    /// See [`EditorInput::place`] for who this is for.
    pub fn select_word(line: usize, col: usize, extend: bool) -> Self {
        Self {
            kind: InputKind::SelectWord { line, col, extend },
            viewport: None,
        }
    }

    /// A wheel scroll of `lines` (negative scrolls up/back, positive
    /// scrolls down/forward).
    ///
    /// See [`EditorInput::place`] for who this is for.
    pub fn scroll(lines: isize) -> Self {
        Self {
            kind: InputKind::Scroll { lines },
            viewport: None,
        }
    }

    /// `text` arriving from outside the process — [`UiEvent::ClipboardPaste`]
    /// — to insert at the primary cursor as one undo step.
    ///
    /// See [`EditorInput::place`] for who this is for.
    pub fn paste(text: String) -> Self {
        Self {
            kind: InputKind::Paste(text),
            viewport: None,
        }
    }
}

/// Collects the session's status messages and whatever `Effect::HostCommand`
/// the keymap sent straight to the host rather than through the `:`
/// command line.
///
/// It also answers the keymap's `Effect::ClipboardGet`/`ClipboardSet`
/// through the widget's own clipboard, so a key-driven copy and the
/// keymap-neutral [`EditorWidget::copy`]/[`EditorWidget::paste`] read
/// and write one shared entry. The keymap reaches that entry only through
/// those effects: VS Code's `Ctrl+C`/`Ctrl+X`/`Ctrl+V` do, while vim's
/// plain `y`/`d`/`p` use the engine's own unnamed register and only its
/// `"+`/`"*` yanks write here — so in vim the menu clipboard plays the
/// system clipboard's part, not the unnamed register's.
#[derive(Default)]
struct Host {
    message: Option<String>,
    host_commands: Vec<(String, Vec<String>)>,
    clipboard: Clipboard,
    /// The text a `ClipboardSet` effect just wrote, for
    /// [`EditorWidget::take_copied_text`] — see that method's own doc for
    /// why a keymap-driven copy needs this and [`EditorWidget::copy`]/
    /// [`EditorWidget::cut`] don't.
    copied_text: Option<String>,
}

/// The widget's in-process clipboard entry: text plus whether it is
/// vim's line-wise shape.
type Clipboard = Rc<RefCell<Option<(String, bool)>>>;

thread_local! {
    /// One clipboard per live session `Rc`, so every widget aliasing a
    /// session through [`EditorWidget::from_shared_session`] reads and
    /// writes the same entry — the way they share the session's
    /// registers. Keyed by a `Weak`, so a dropped session's entry is
    /// pruned rather than kept alive. `Rc` is `!Send`, so every widget
    /// over one session lives on one thread and this per-thread table
    /// always sees all of them.
    static SESSION_CLIPBOARDS: RefCell<Vec<(std::rc::Weak<RefCell<Session>>, Clipboard)>> =
        const { RefCell::new(Vec::new()) };
}

/// The clipboard every widget over `session` shares, created on first
/// use.
fn session_clipboard(session: &Rc<RefCell<Session>>) -> Clipboard {
    SESSION_CLIPBOARDS.with(|table| {
        let mut table = table.borrow_mut();
        table.retain(|(weak, _)| weak.strong_count() > 0);
        let weak = Rc::downgrade(session);
        if let Some((_, clip)) = table.iter().find(|(w, _)| w.ptr_eq(&weak)) {
            return Rc::clone(clip);
        }
        let clip = Clipboard::default();
        table.push((weak, Rc::clone(&clip)));
        clip
    })
}

/// `own`'s entry (see [`EditorWidget::clipboard`]), preferring the OS
/// clipboard when one is reachable — shared by [`Host::clipboard_get`]
/// (the keymap's `"+p`/`"*p`/`Ctrl+V`) and [`EditorWidget::paste`] (the
/// keymap-neutral menu/toolbar action), so a paste through either path
/// sees whatever another application just put on the real clipboard, not
/// only what this widget itself last wrote to `own`.
fn clipboard_entry(own: &Clipboard) -> Option<(String, bool)> {
    if let Some((text, linewise)) = os_clipboard_read() {
        // The OS clipboard carries no line-wise flag of its own. When
        // it still holds exactly what this editor last wrote there,
        // answer with the shape that write carried rather than the
        // trailing-`\n` heuristic a foreign write is read back
        // through — a char-wise copy of a bare line round-trips
        // unchanged either way, but keeping the known shape is never
        // wrong, where the heuristic would misread one ending in its
        // own newline.
        let linewise = own_shape(own, &text).unwrap_or(linewise);
        return Some((text, linewise));
    }
    own.borrow().clone()
}

/// The line-wise flag `own` holds for `text`, when `text` is exactly
/// what this editor last wrote to the clipboard — `None` for text some
/// other application put there.
fn own_shape(own: &Clipboard, text: &str) -> Option<bool> {
    match own.borrow().as_ref() {
        Some((own_text, linewise)) if own_text == text => Some(*linewise),
        _ => None,
    }
}

/// Writes `text` to `own` and, when one is reachable, the OS clipboard —
/// shared by [`Host::clipboard_set`] (the keymap's `Ctrl+C`/`Ctrl+X`/`"+`/
/// `"*`) and [`EditorWidget::copy`]/[`EditorWidget::cut`] (the
/// keymap-neutral menu/toolbar actions), so a copy through either path
/// reaches the same real clipboard another application can read back.
/// Returns `text` unchanged, for a caller that also wants it for
/// [`EditorWidget::copied_text`]/[`Host::copied_text`].
fn set_clipboard_entry(own: &Clipboard, text: String, linewise: bool) -> String {
    os_clipboard_write(&text);
    *own.borrow_mut() = Some((text.clone(), linewise));
    text
}

impl EditorHost for Host {
    fn clipboard_get(&mut self) -> Option<(String, bool)> {
        clipboard_entry(&self.clipboard)
    }

    fn clipboard_set(&mut self, text: String, linewise: bool) {
        self.copied_text = Some(set_clipboard_entry(&self.clipboard, text, linewise));
    }

    fn message(&mut self, text: String) {
        self.message = Some(text);
    }

    fn unknown_command(&mut self, name: String, args: Vec<String>) {
        self.host_commands.push((name, args));
    }
}

thread_local! {
    /// The OS clipboard [`Host::clipboard_get`]/[`Host::clipboard_set`]
    /// (VS Code's `Ctrl+C`/`Ctrl+X`/`Ctrl+V`, and vim's `"+`/`"*` writes,
    /// which route through the same [`quadraui_text::Effect::ClipboardSet`])
    /// and [`EditorWidget::from_shared_session`]'s own
    /// [`quadraui_editor::registers::ClipboardSource`] wiring (vim's
    /// `"+p`/`"*p` reads) both reach through [`os_clipboard_read`]/
    /// [`os_clipboard_write`] — the crate's own
    /// [`crate::backend::Clipboard`] trait object, the same one every
    /// platform service's `clipboard()` answers with, rather than a
    /// second, narrower clipboard client: a build with `tui` enabled gets
    /// [`crate::tui::services::TuiClipboard`]'s OSC 52 and native-tool
    /// legs (the ones a terminal over SSH or inside tmux needs), not just
    /// a local-desktop-only `arboard` handle.
    ///
    /// `None` until something is here: [`install_os_clipboard`] sets one
    /// explicitly (a test's fake — see `tests::FakeClipboard` — or a host
    /// that wants the exact instance `backend.services().clipboard()`
    /// already uses), and [`os_clipboard_handle`] falls back to building
    /// the real per-backend default itself the first time nothing has
    /// been installed. That fallback never runs under this crate's own
    /// unit-test build (see [`default_os_clipboard`]'s own `cfg`): those
    /// tests run in parallel threads of one process, and a real
    /// clipboard is shared across all of them (and with the developer's
    /// desktop), so one test's copy would land in another's paste. A test
    /// that wants the OS leg covered installs its own fake instead (see
    /// `tests::FakeClipboard`); every other test keeps exercising the
    /// in-process mirror, exactly as before.
    static OS_CLIPBOARD: RefCell<Option<Rc<dyn crate::backend::Clipboard>>> =
        const { RefCell::new(None) };
}

/// Installs `clipboard` as the OS leg every [`EditorWidget`] on this
/// thread reaches through from now on, replacing whatever was installed
/// (or defaulted — see [`default_os_clipboard`]) before. A test installs
/// an in-memory fake (`tests::FakeClipboard`) to cover
/// [`Host::clipboard_get`]/[`Host::clipboard_set`] and the vim `"+p`/
/// `"*p` register read without ever touching the real desktop clipboard;
/// a host embedding [`EditorWidget`] installs the real
/// [`crate::backend::Clipboard`] its own backend already built (from
/// `backend.services().clipboard()`'s own concrete type) instead of
/// [`default_os_clipboard`]'s freshly-opened one, when it wants this leg
/// to be the exact live instance rather than a second handle onto the
/// same clipboard.
pub fn install_os_clipboard(clipboard: Rc<dyn crate::backend::Clipboard>) {
    OS_CLIPBOARD.with(|cell| *cell.borrow_mut() = Some(clipboard));
}

/// The real per-backend [`crate::backend::Clipboard`] this build ships,
/// built once per thread the first time [`os_clipboard_handle`] finds
/// nothing installed: [`crate::tui::services::TuiClipboard`]'s OSC 52 and
/// native-tool legs when `tui` is enabled (the terminal-reachable one,
/// preferred over the other two since a `tui` build is the one case this
/// leg matters most for), [`crate::gtk::services::GtkClipboard`]'s
/// local-desktop one otherwise, then [`crate::macos::services::MacClipboard`]'s,
/// then [`crate::win::services::WinClipboard`]'s — a no-op off
/// `target_os = "windows"` (see its own doc), which is harmless here since
/// a `win` build only ever runs there. This crate's own unit-test build
/// (see [`maybe_default_os_clipboard`]) never calls this at all, leaving
/// the OS leg `None` until something installs one.
#[cfg(all(
    not(test),
    any(
        feature = "tui",
        feature = "gtk",
        all(feature = "macos", target_os = "macos"),
        feature = "win"
    )
))]
fn default_os_clipboard() -> Rc<dyn crate::backend::Clipboard> {
    #[cfg(feature = "tui")]
    {
        Rc::new(crate::tui::services::TuiClipboard::new())
    }
    #[cfg(all(not(feature = "tui"), feature = "gtk"))]
    {
        Rc::new(crate::gtk::services::GtkClipboard::new())
    }
    #[cfg(all(
        not(feature = "tui"),
        not(feature = "gtk"),
        feature = "macos",
        target_os = "macos"
    ))]
    {
        Rc::new(crate::macos::services::MacClipboard::new())
    }
    #[cfg(all(
        not(feature = "tui"),
        not(feature = "gtk"),
        not(all(feature = "macos", target_os = "macos")),
        feature = "win"
    ))]
    {
        Rc::new(crate::win::services::WinClipboard)
    }
}

/// [`default_os_clipboard`], when this build would ever call it (outside
/// this crate's own unit-test build, with at least one of `tui`/`gtk`/
/// `macos`/`win` enabled) — `None` otherwise. Kept separate so
/// [`os_clipboard_handle`] has one unconditional assignment to make
/// rather than a call cfg'd out entirely, which would leave its `RefMut`
/// binding's own `mut` unused on this crate's own unit-test build.
#[cfg(all(
    not(test),
    any(
        feature = "tui",
        feature = "gtk",
        all(feature = "macos", target_os = "macos"),
        feature = "win"
    )
))]
fn maybe_default_os_clipboard() -> Option<Rc<dyn crate::backend::Clipboard>> {
    Some(default_os_clipboard())
}

#[cfg(not(all(
    not(test),
    any(
        feature = "tui",
        feature = "gtk",
        all(feature = "macos", target_os = "macos"),
        feature = "win"
    )
)))]
fn maybe_default_os_clipboard() -> Option<Rc<dyn crate::backend::Clipboard>> {
    None
}

/// The OS clipboard leg [`os_clipboard_read`]/[`os_clipboard_write`] call
/// through — see [`OS_CLIPBOARD`]'s own doc. Builds and installs
/// [`default_os_clipboard`] on first use outside this crate's own
/// unit-test build; inside it, stays `None` until a test installs its own
/// fake through [`install_os_clipboard`].
fn os_clipboard_handle() -> Option<Rc<dyn crate::backend::Clipboard>> {
    OS_CLIPBOARD.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.is_none() {
            *slot = maybe_default_os_clipboard();
        }
        slot.clone()
    })
}

/// The OS clipboard's current plain text, and whether it reads as vim's
/// line-wise shape — inferred from a trailing `'\n'`, the same convention
/// [`EditorWidget::selected_text`]'s own line-wise branch writes a copy
/// with. `None` when no clipboard is installed or reachable, or it holds
/// nothing readable as text. A bare `fn`, so it doubles as
/// [`quadraui_editor::registers::ClipboardSource`] for
/// [`EditorWidget::from_shared_session`]'s own wiring — the OS leg it
/// reaches through is [`OS_CLIPBOARD`]'s thread-local, not a capture this
/// signature has no room to carry.
fn os_clipboard_read() -> Option<(String, bool)> {
    let handle = os_clipboard_handle()?;
    let text = handle.read_text()?;
    let linewise = text.ends_with('\n');
    Some((text, linewise))
}

/// Writes `text` to the OS clipboard leg, when one is installed or
/// defaulted — see [`os_clipboard_handle`]. A no-op otherwise. Best-effort
/// and silent on failure, same as every other leg this crate's own OS
/// clipboard integration documents (`quadraui/docs/CLIPBOARD.md`): there
/// is no way to confirm another application will ever read it back.
fn os_clipboard_write(text: &str) {
    if let Some(handle) = os_clipboard_handle() {
        handle.write_text(text);
    }
}

/// [`EditorWidget::read_only_guard_before`]'s snapshot, compared against
/// in [`EditorWidget::read_only_guard_after`]: the text, plus exactly
/// where the document's undo history stood, so the second half can tell
/// how far and which way the wrapped call moved it.
struct ReadOnlyGuard {
    text: String,
    history: HistoryPosition,
}

/// Where a document's undo history stands — the one signal that names
/// both direction and distance of a move through it, which
/// [`EditorWidget::can_undo`]/[`EditorWidget::can_redo`] alone can't
/// (`can_redo` is true after *every* undo, whether or not it already was
/// before).
#[derive(Clone, Copy, PartialEq, Eq)]
enum HistoryPosition {
    /// An [`UndoKind::Linear`] history with this many redo steps queued
    /// ([`Document::linear_redo_depth`]): every undo adds one, every
    /// redo takes one away, a fresh commit resets it to `0`.
    Linear(usize),
    /// An [`UndoKind::Tree`] history at this node
    /// ([`Document::undo_tree_current_id`]), `None` while the tree is
    /// still empty.
    Tree(Option<usize>),
}

impl EditorWidget {
    /// A session on `text` driven by `keymap`, addressed as `id`, with a
    /// linear undo history (`u`/`<C-r>` only; a fresh edit after an undo
    /// discards whatever was undone) — see
    /// [`EditorWidget::new_with_undo_kind`] to pick
    /// [`UndoKind::Tree`] instead.
    pub fn new(id: &str, text: &str, keymap: Box<dyn Keymap>) -> Self {
        Self::new_with_undo_kind(id, text, keymap, UndoKind::Linear)
    }

    /// A session on `text` driven by `keymap`, addressed as `id`, with
    /// `undo_kind` as the document's undo backend.
    ///
    /// [`UndoKind::Linear`] is [`EditorWidget::new`]'s default and stays
    /// the right choice for most apps: `u`/`<C-r>` already behave the way
    /// most editors do, and each step costs one buffer+marks snapshot —
    /// the same cost either backend pays, just kept only for the live
    /// branch instead of every branch ever committed. [`UndoKind::Tree`]
    /// keeps every branch reachable (an edit made after undoing no longer
    /// discards the undone future — see
    /// [`quadraui_editor::Document::undo_tree_jump_to`], which the
    /// built-in `:`-prompt's `:earlier`/`:later` step-count form is built
    /// on), at the cost of one such snapshot per abandoned branch too,
    /// retained for as long as the document stays open — worth it for an
    /// app that wants that history, but on a very large buffer a reason
    /// to stay with `Linear` unless the app actually uses it. `u`/`<C-r>`
    /// (vim) and `Ctrl-Z`/`Ctrl-Y` (VS Code) behave identically under
    /// either, since both route through [`quadraui_editor::Document::undo`]/
    /// [`quadraui_editor::Document::redo`], which only differ in which
    /// backend they step.
    pub fn new_with_undo_kind(
        id: &str,
        text: &str,
        keymap: Box<dyn Keymap>,
        undo_kind: UndoKind,
    ) -> Self {
        let mut session = Session::new();
        let document = session.open_document(text, undo_kind);
        let view = session.new_view(document, keymap);
        Self::from_session(id, session, view)
    }

    /// A session on `text` with vim keys.
    pub fn vim(id: &str, text: &str) -> Self {
        Self::new(id, text, Box::new(VimKeymap::new(Default::default())))
    }

    /// A session on `text` with VS Code keys.
    pub fn vscode(id: &str, text: &str) -> Self {
        Self::new(id, text, Box::new(VsCodeKeymap::new(Default::default())))
    }

    /// A session on `text`, starting with the vim keys
    /// ([`Self::vim`]) when `startup_keymap` is
    /// [`quadraui_editor::keymap::VIM_KEYMAP_NAME`] and with VS Code keys
    /// ([`Self::vscode`]) for anything else — the shape an app resolves
    /// its persisted [`quadraui_editor::keymap::KEYMAP_SETTING_KEY`]
    /// setting into once at launch. Any value other than `"vim"`
    /// (including an unset or misspelt one) starts with VS Code keys; an
    /// app with a different default keymap (e.g. `"excel"`) resolves the
    /// setting itself and builds its own `Box<dyn Keymap>` with
    /// [`Self::new`]. A later runtime switch through
    /// [`Self::apply_keymap_command`] (or [`Self::set_keymap`] directly)
    /// only ever changes this session: it never writes the setting back,
    /// so the next launch reads the same persisted value again.
    pub fn new_with_startup_keymap(id: &str, text: &str, startup_keymap: &str) -> Self {
        if startup_keymap == quadraui_editor::keymap::VIM_KEYMAP_NAME {
            Self::vim(id, text)
        } else {
            Self::vscode(id, text)
        }
    }

    /// Shows `view` of an existing `session`, addressed as `id`. The
    /// widget owns `session` outright; see
    /// [`EditorWidget::from_shared_session`] for a second widget that
    /// aliases another widget's own session instead of taking ownership
    /// of a new one.
    pub fn from_session(id: &str, session: Session, view: ViewId) -> Self {
        Self::from_shared_session(id, Rc::new(RefCell::new(session)), view)
    }

    /// Shows `view` of `session`, addressed as `id`, aliasing whatever
    /// else already holds `session` rather than owning a session of its
    /// own — the shared/Rc-based counterpart to
    /// [`EditorWidget::from_session`]. Get `session` from an existing
    /// widget's own [`EditorWidget::shared_session`] to build a second
    /// widget over the same documents, registers, global marks and
    /// [`EditorWidget::clipboard`] entry: open
    /// a new [`quadraui_editor::Editor::new_view`] on the document the
    /// first widget already shows (a split view of one buffer) or pass
    /// the exact same [`ViewId`] back (two widgets rendering, and
    /// routing input for, the identical view — e.g. a minimap pane next
    /// to the main editor). An edit applied through either widget's
    /// [`EditorWidget::update`] (or any other mutating method) is visible
    /// from the other immediately, since both now hold the same
    /// `Rc<RefCell<Editor>>` — exactly the consistency
    /// [`quadraui_editor::Editor::new_view`]'s own multi-view support
    /// already keeps for several views of one document inside a single
    /// `Editor`; this only lets two widgets share that one `Editor`
    /// instance instead of each requiring its own.
    pub fn from_shared_session(id: &str, session: Rc<RefCell<Session>>, view: ViewId) -> Self {
        // Vim's `"+p`/`"*p` read through `Registers::get_register`, not
        // through `Host` — wiring the same OS clipboard leg `Host` uses
        // here too (`os_clipboard_read`, a no-op until something is
        // installed or defaulted — see that function's own doc), so both
        // read the one real clipboard. A harmless re-set when a second
        // widget shares `session`: the one that got there first already
        // set it to the same function.
        session
            .borrow_mut()
            .registers_mut()
            .set_clipboard_source(os_clipboard_read);
        Self {
            id: WidgetId::new(id),
            clipboard: session_clipboard(&session),
            session,
            view,
            highlighter: None,
            line_numbers: true,
            message: None,
            prompt: None,
            hlsearch_suppressed_for: None,
            auto_prompt: true,
            auto_reindent: true,
            prompt_leaves_visual: false,
            cmdline_history: Vec::new(),
            search_history: Vec::new(),
            host_commands: Vec::new(),
            copied_text: None,
            #[cfg(feature = "syntax")]
            theme: Theme::default(),
            decorations: Decorations::new(),
            pending_edits: Vec::new(),
            pending_edits_overflowed: false,
            indent_width: 0,
            read_only: false,
            last_find: None,
            pointer_state: EditorState::default(),
        }
    }

    /// A [`Host`] wired to this widget's clipboard.
    fn new_host(&self) -> Host {
        Host {
            clipboard: Rc::clone(&self.clipboard),
            ..Host::default()
        }
    }

    /// The widget's own in-process clipboard entry — the text
    /// [`Self::copy`]/[`Self::cut`] (or the keymap's own copy/cut keys)
    /// last stored, and whether it is vim's line-wise shape. `None` until
    /// something has been copied through this widget. Deliberately
    /// narrower than [`Self::paste`]'s own read (which also sees the real
    /// OS clipboard when one is reachable): this is "what this widget
    /// itself last put there", for a host that wants that distinction
    /// rather than the merged view a paste acts on.
    pub fn clipboard(&self) -> Option<(String, bool)> {
        self.clipboard.borrow().clone()
    }

    /// A clone of this widget's session handle, to alias from a second
    /// [`EditorWidget`] via [`EditorWidget::from_shared_session`] — see
    /// that constructor's own doc for what sharing it means. Cheap: it
    /// clones the `Rc`, not the session itself.
    pub fn shared_session(&self) -> Rc<RefCell<Session>> {
        Rc::clone(&self.session)
    }

    /// Sets the function that computes each line's syntax spans. Takes
    /// precedence over [`EditorWidget::with_language`] when both are set —
    /// an app with its own highlighter (LSP semantic tokens, say) is never
    /// second-guessed by the tree-sitter one.
    pub fn with_highlighter(
        mut self,
        highlighter: impl Fn(usize, &str) -> Vec<EditorStyledSpan> + 'static,
    ) -> Self {
        self.highlighter = Some(Box::new(highlighter));
        self
    }

    /// Attaches tree-sitter syntax highlighting for `language` to the
    /// session's document (see [`quadraui_syntax::Syntax`]): every
    /// [`EditorWidget::descriptor`] built afterwards carries that
    /// document's own per-line highlight spans, each one's scope name
    /// (`"keyword"`, `"string"`, …) mapped to a colour through
    /// [`EditorWidget::with_theme`]'s [`Theme`] (see
    /// [`syntax_scope_color`]) — never a literal colour. Edits, undo/redo
    /// and [`EditorWidget::set_text`] keep the attached tree in sync
    /// automatically; [`quadraui_editor::Document::attach_syntax`] (and
    /// the sync `quadraui-editor` already wires into every edit path) does
    /// the work, this only calls it. [`EditorWidget::with_highlighter`]
    /// overrides this when both are set.
    #[cfg(feature = "syntax")]
    pub fn with_language(self, language: SyntaxLanguage) -> Self {
        self.with_syntax(Syntax::new_for_language(language))
    }

    /// [`Self::with_language`], attaching a caller-built [`Syntax`]
    /// directly instead of one this widget default-constructs — for a
    /// host that wants a non-default
    /// [`Syntax::set_parse_budget`]/[`Syntax::set_parse_clock`] (a test
    /// needing a deterministic budget, say) or a custom highlight query
    /// ([`Syntax::new_for_language_with_query`]).
    #[cfg(feature = "syntax")]
    pub fn with_syntax(self, syntax: Syntax) -> Self {
        let doc_id = self.session_view().map(|v| v.document());
        if let Some(doc_id) = doc_id {
            if let Some(mut doc) = self.doc_mut(doc_id) {
                doc.attach_syntax(syntax);
            }
        }
        self
    }

    /// Whether this widget's attached [`Syntax`] has a parse that ran out
    /// of its [`Syntax::parse_budget`] and is waiting to finish —
    /// [`Syntax::is_stale`], reached through the session's current
    /// document. Always `false` with no attached `Syntax`
    /// ([`Self::with_language`]/[`Self::with_syntax`] was never called,
    /// or the `syntax` feature is off).
    ///
    /// Call [`Self::continue_pending_syntax`] from your own idle/tick
    /// hook while this reports `true` — see
    /// `docs/EDITOR_WIDGET_EMBEDDING.md`'s "Finishing a parse that ran
    /// out of budget" for where that hook lives in each of this module's
    /// embedding shapes.
    #[cfg(feature = "syntax")]
    pub fn pending_syntax(&self) -> bool {
        self.session_view()
            .and_then(|view| self.doc(view.document()))
            .and_then(|doc| doc.syntax().map(Syntax::is_stale))
            .unwrap_or(false)
    }

    /// Gives a pending parse ([`Self::pending_syntax`]) one more bounded
    /// slice to finish in — [`Syntax::continue_parse`], reached through
    /// the session's current document. Returns whether it finished:
    /// `true` means the highlights a fresh [`Self::descriptor`] builds
    /// next now catch up to the current text, so the caller should
    /// repaint; `false` means [`Self::pending_syntax`] is still `true`
    /// and another call (from the same idle/tick hook) is needed to make
    /// further progress. A no-op returning `false` with nothing pending.
    ///
    /// This never changes the document's text or undo history — a
    /// continuation finishes parsing text [`Self::pending_syntax`] went
    /// true applying, it never applies a new edit of its own — so it is
    /// safe to call on every idle/tick regardless of what else just
    /// happened to the session.
    #[cfg(feature = "syntax")]
    pub fn continue_pending_syntax(&mut self) -> bool {
        let Some(doc_id) = self.session_view().map(|view| view.document()) else {
            return false;
        };
        let Some(mut doc) = self.doc_mut(doc_id) else {
            return false;
        };
        let Some(syntax) = doc.syntax_mut() else {
            return false;
        };
        if !syntax.is_stale() {
            return false;
        }
        matches!(
            syntax.continue_parse(),
            SyntaxReparseOutcome::Full | SyntaxReparseOutcome::Incremental { .. }
        )
    }

    /// Sets the [`Theme`] [`EditorWidget::with_language`] maps syntax
    /// scope names through (`Theme::default`'s dark palette until this is
    /// called). Call again whenever the app's own theme changes — the
    /// widget keeps no live link to it, only the last value passed here.
    #[cfg(feature = "syntax")]
    pub fn with_theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }

    /// Shows or hides the line-number gutter (shown by default).
    pub fn with_line_numbers(mut self, line_numbers: bool) -> Self {
        self.line_numbers = line_numbers;
        self
    }

    /// Shows or hides the line-number gutter on a widget already in use —
    /// the non-consuming form of [`EditorWidget::with_line_numbers`], for
    /// a host that toggles the gutter from a setting at runtime.
    pub fn set_line_numbers(&mut self, line_numbers: bool) {
        self.line_numbers = line_numbers;
    }

    /// Whether the line-number gutter is shown.
    pub fn line_numbers(&self) -> bool {
        self.line_numbers
    }

    /// Sets the column width [`Self::decorations`]' indent guides draw a
    /// rule at every multiple of (`0`, the default, draws none) — see
    /// [`Self::indent_width`]'s own field doc for why this widget has no
    /// tabstop of its own to default to.
    pub fn with_indent_width(mut self, indent_width: usize) -> Self {
        self.indent_width = indent_width;
        self
    }

    /// Sets the indent-guide column width on a widget already in use —
    /// the non-consuming form of [`EditorWidget::with_indent_width`], for
    /// a host that toggles indent guides from a setting at runtime.
    pub fn set_indent_width(&mut self, indent_width: usize) {
        self.indent_width = indent_width;
    }

    /// The column width [`Self::decorations`]' indent guides draw a rule
    /// at every multiple of — `0` means none.
    pub fn indent_width(&self) -> usize {
        self.indent_width
    }

    /// The diagnostics, gutter signs, spell errors, ghost text, semantic
    /// tokens, blame and search-match layers this widget paints through
    /// the [`crate::Editor`] primitive — see [`Self::decorations_mut`] for
    /// how a host populates them.
    pub fn decorations(&self) -> &Decorations {
        &self.decorations
    }

    /// The mutable counterpart of [`Self::decorations`]: a host pushes a
    /// diagnostic, gutter sign, ghost-text suggestion, semantic token,
    /// blame line or search match straight onto the layer it belongs to
    /// (`editor.decorations_mut().diagnostics.insert(range, diagnostic)`,
    /// …) and every [`Self::descriptor`] built afterwards paints it. Every
    /// layer shifts (or, per its own module doc, drops) with the edits
    /// [`Self::update`] makes from then on — nothing further to call.
    pub fn decorations_mut(&mut self) -> &mut Decorations {
        &mut self.decorations
    }

    /// Sets `line`'s inline annotation (the [`Decorations::blame`] layer
    /// every line's `annotation_runs` paints from), replacing whatever
    /// annotation that line already had rather than stacking a second
    /// one beside it. Returns the new entry's id.
    pub fn set_annotation(&mut self, line: usize, text: String) -> DecorationId {
        let blame = &mut self.decorations.blame;
        let stale: Vec<DecorationId> = blame
            .iter()
            .filter(|(_, range, _)| range.start.line == line)
            .map(|(id, _, _)| id)
            .collect();
        for id in stale {
            blame.remove(id);
        }
        blame.insert(Range::new(Pos::new(line, 0), Pos::new(line, 0)), text)
    }

    /// The `()`/`[]`/`{}` pair the primary cursor sits on, in buffer
    /// positions (open, close), or `None` when it isn't on one or that
    /// one has no match — the unclipped form of the descriptor's
    /// viewport-mapped `bracket_match_positions`.
    pub fn bracket_match(&self) -> Option<(Pos, Pos)> {
        let view = self.session_view()?;
        let doc = self.doc(view.document())?;
        bracket_match::find_match(&doc, view.selections().primary().head)
    }

    /// Drains every edit this widget's session has made to the document
    /// since this was last called, in order — the widget-level
    /// counterpart of [`Session::take_last_edits`]. The widget itself
    /// drains the session's buffer after each input to shift
    /// [`Self::decorations`], so a host mirroring the document's edits
    /// reads them here rather than from [`Self::session_mut`].
    pub fn take_last_edits(&mut self) -> Vec<Edit> {
        self.sync_decorations();
        std::mem::take(&mut self.pending_edits)
    }

    /// Drains whether [`Self::take_last_edits`] is missing at least one
    /// edit (dropped off the front of a buffer that was never drained) —
    /// the widget-level counterpart of
    /// [`Session::take_last_edits_overflowed`]. A host mirroring the
    /// document treats `true` as "re-fetch the whole text".
    pub fn take_last_edits_overflowed(&mut self) -> bool {
        self.sync_decorations();
        std::mem::take(&mut self.pending_edits_overflowed)
    }

    /// Whether this widget refuses edits — see [`Self::set_read_only`].
    pub fn read_only(&self) -> bool {
        self.read_only
    }

    /// Turns read-only mode on or off: while on, [`Self::dispatch_key`]/
    /// [`Self::run_command_line`]/[`Self::cut`]/[`Self::paste`]/
    /// [`Self::undo`]/[`Self::redo`] all refuse to change the document and
    /// set [`Self::message`] to say so, while navigation, selection,
    /// search and [`Self::copy`] keep working exactly as they do on a
    /// writable widget — a viewer or diff pane's own text stays frozen
    /// with no separate, narrower API to drive it. [`Self::set_text`] is
    /// unaffected: a host loading new content into a read-only viewer is
    /// not the user editing it.
    pub fn set_read_only(&mut self, read_only: bool) {
        self.read_only = read_only;
    }

    /// Turns the built-in `:`/`/`/`?` Normal-mode trigger on (the
    /// default) or off. An app that wants its own trigger key — or none
    /// at all, e.g. a VS Code-keymap host with no vim-style `:`-command
    /// convention of its own — turns this off and drives
    /// [`EditorWidget::open_command_line`]/[`EditorWidget::open_search`]
    /// from whatever key it chooses; the prompt itself, its rendering
    /// hooks and its incremental highlight work the same either way.
    pub fn with_command_line(mut self, enabled: bool) -> Self {
        self.auto_prompt = enabled;
        self
    }

    /// Whether `=` re-indents automatically — see [`Self::auto_reindent`]'s
    /// own field doc.
    pub fn auto_reindent(&self) -> bool {
        self.auto_reindent
    }

    /// Turns automatic `=` re-indenting on (the default) or off. An app
    /// that turns this off still sees every `=`'s `CommandId::INDENT`
    /// [`Effect::HostCommand`] — from [`Self::update`] directly, or from
    /// [`Self::take_host_commands`] for one the active keymap routed
    /// straight past it — to drive its own indenter with instead.
    pub fn set_auto_reindent(&mut self, enabled: bool) {
        self.auto_reindent = enabled;
    }

    /// The id the widget is addressed by.
    pub fn id(&self) -> WidgetId {
        self.id
    }

    /// The editing session, borrowed through the `Rc<RefCell<_>>`
    /// [`EditorWidget::from_shared_session`] lets two widgets share — see
    /// that constructor's own doc. Drop the returned guard (end the
    /// statement/block holding it) before calling any `&mut self`
    /// [`EditorWidget`] method, including on a second widget aliasing the
    /// same session: holding it across one panics the same way a second
    /// `RefCell::borrow_mut` on an outstanding borrow always does.
    pub fn session(&self) -> Ref<'_, Session> {
        self.session.borrow()
    }

    /// The editing session, mutably, for a change this widget has no
    /// method for — see [`EditorWidget::session`]'s own doc for the
    /// guard's lifetime.
    pub fn session_mut(&mut self) -> RefMut<'_, Session> {
        self.session.borrow_mut()
    }

    /// The id of the session view this widget shows.
    pub fn view_id(&self) -> ViewId {
        self.view
    }

    /// This widget's own view, if `self.view` is still open on the
    /// session — borrowed, not copied, so every field read goes through
    /// the one [`RefCell::borrow`] this makes; see [`EditorWidget::doc`]
    /// for the document a view names.
    fn session_view(&self) -> Option<Ref<'_, SessionView>> {
        Ref::filter_map(self.session.borrow(), |s| s.view(self.view)).ok()
    }

    /// The mutable counterpart of [`EditorWidget::session_view`].
    fn session_view_mut(&self) -> Option<RefMut<'_, SessionView>> {
        RefMut::filter_map(self.session.borrow_mut(), |s| s.view_mut(self.view)).ok()
    }

    /// `id`'s document, if it's still open on the session.
    fn doc(&self, id: DocumentId) -> Option<Ref<'_, Document>> {
        Ref::filter_map(self.session.borrow(), |s| s.document(id)).ok()
    }

    /// The mutable counterpart of [`EditorWidget::doc`]. Deprecated the
    /// same way [`quadraui_editor::Editor::document_mut`] is: nothing
    /// afterwards re-maps another view sharing this document, shifts its
    /// fold regions, or clamps any view's selections back inside
    /// whatever changed — see [`EditorWidget::edit_doc`], which every
    /// write this widget makes now goes through instead. Kept only for a
    /// read-then-write that isn't itself a text edit (attaching a
    /// `Syntax` tree in [`EditorWidget::with_language`], its only caller).
    #[cfg(feature = "syntax")]
    fn doc_mut(&self, id: DocumentId) -> Option<RefMut<'_, Document>> {
        RefMut::filter_map(self.session.borrow_mut(), |s| s.document_mut(id)).ok()
    }

    /// Runs `f` against `id`'s document through the session's
    /// [`quadraui_editor::Editor::edit_document`], naming this widget's
    /// own view as the edit's origin: every *other* view sharing the
    /// document gets its selections and fold regions re-mapped by
    /// whatever `f` applied, and every view — this one included — is
    /// clamped back inside the document's content afterwards. `&self`,
    /// like [`EditorWidget::doc_mut`]: the session's `RefCell` lets this
    /// run while another field of the widget is read or written in the
    /// same statement, which a `&mut self` receiver here could not
    /// borrow-check around.
    fn edit_doc<R>(&self, id: DocumentId, f: impl FnOnce(&mut Document) -> R) -> Option<R> {
        self.session
            .borrow_mut()
            .edit_document(id, Some(self.view), f)
    }

    /// The document's whole text.
    pub fn text(&self) -> String {
        self.session_view()
            .and_then(|v| self.doc(v.document()))
            .map(|d| d.text())
            .unwrap_or_default()
    }

    /// The view's selections; the primary one holds the cursor.
    pub fn selections(&self) -> Option<Ref<'_, Selections>> {
        self.session_view()
            .map(|view| Ref::map(view, SessionView::selections))
    }

    /// `name`'s current content in the session's own shared register
    /// store (`quadraui_editor::Editor::registers`) — under vim keys, its
    /// unnamed register (`'"'`) after a `y`/`d`, a named one (`'a'`-`'z'`),
    /// a numbered one, … `None` when the register has never been written.
    /// The store is shared by every view and document the session holds,
    /// so this answers the same regardless of which keymap is driving
    /// `self.view` right now.
    pub fn register(&self, name: char) -> Option<(String, bool)> {
        self.session.borrow().registers().get_register(name)
    }

    /// The session's shared `:map`/`:unmap` table
    /// (`quadraui_editor::Editor::mappings_text`), serialised the same
    /// way `:Keymaps`' own scratch buffer is — what a host seeds a
    /// `quadraui_editor::keymap::mapping::KEYMAPS_EDIT_COMMAND` buffer
    /// with, and what it persists across restarts. Reload it with
    /// [`EditorWidget::set_mappings_text`].
    pub fn mappings_text(&self) -> String {
        self.session.borrow().mappings_text()
    }

    /// Replaces the session's shared mapping table from `text` — a
    /// host's `:Keymaps` save handler, or a startup load of a persisted
    /// table. Mirrors `quadraui_editor::keymap::mapping::MappingTable::load_from_text`'s
    /// own error reporting: one message per malformed line, 1-based,
    /// and the table is left unchanged on any error.
    pub fn set_mappings_text(&mut self, text: &str) -> Result<(), Vec<String>> {
        let mut mappings = self.session.borrow().mappings().clone();
        mappings.load_from_text(text)?;
        self.session.borrow_mut().set_mappings(mappings);
        Ok(())
    }

    /// The keymap's name for its current mode (`"Normal"`, `"Insert"`, …);
    /// empty until it reports one. While the built-in `:` command line or
    /// `/`/`?` search prompt is open, this reports `"Command"`/`"Search"`
    /// instead of whatever the keymap itself is in — a status line built
    /// from this one method (the pattern
    /// `quadraui::examples::common::editor_widget`'s own demo uses)
    /// reflects the prompt with no special-casing of its own. Owned
    /// rather than borrowed: the session's own mode label lives behind
    /// the `RefCell` [`EditorWidget::from_shared_session`] lets two
    /// widgets share, so it can't be returned as a reference tied to
    /// `&self` the way the `"Command"`/`"Search"` arms can.
    pub fn mode_label(&self) -> String {
        match self.prompt.as_ref().map(|p| p.kind) {
            Some(PromptKind::Command) => "Command".to_string(),
            Some(PromptKind::SearchForward | PromptKind::SearchBackward) => "Search".to_string(),
            None => self
                .session_view()
                .map_or_else(String::new, |v| v.mode_label().to_string()),
        }
    }

    /// Which prompt (`:` command line or `/`/`?` search) is open, if any.
    pub fn prompt_kind(&self) -> Option<PromptKind> {
        self.prompt.as_ref().map(|p| p.kind)
    }

    /// The text typed into the open prompt so far, without its leading
    /// `:`/`/`/`?` glyph (see [`PromptKind::glyph`]) — `None` when no
    /// prompt is open.
    pub fn prompt_input(&self) -> Option<String> {
        self.prompt.as_ref().map(Prompt::text)
    }

    /// The open prompt's own cursor, as a byte offset into
    /// [`Self::prompt_input`] — `None` when no prompt is open. `Left`/
    /// `Right`/`Home`/`End` move it; it isn't always at the end of the
    /// line (an app painting the prompt as a
    /// [`crate::primitives::command_line::CommandLine`] feeds this
    /// straight to `CommandLine::cursor_offset`).
    pub fn prompt_cursor(&self) -> Option<usize> {
        self.prompt.as_ref().map(Prompt::cursor_byte_offset)
    }

    /// Opens the built-in `:` command line, as if the user had just
    /// pressed `:` in vim's Normal mode — for an app driving its own
    /// trigger key (see [`EditorWidget::with_command_line`]) or a
    /// VS Code-keymap host that wants the same command line anyway.
    pub fn open_command_line(&mut self) {
        self.prompt = Some(Prompt::new(PromptKind::Command));
    }

    /// Opens the built-in search prompt, `forward` for `/` or backward
    /// for `?` — see [`EditorWidget::open_command_line`].
    pub fn open_search(&mut self, forward: bool) {
        self.prompt = Some(Prompt::new(if forward {
            PromptKind::SearchForward
        } else {
            PromptKind::SearchBackward
        }));
    }

    /// Closes whichever prompt is open without acting on it, the same as
    /// the user pressing Escape while typing one.
    pub fn cancel_prompt(&mut self) {
        self.prompt = None;
    }

    /// The active keymap's name: `"vim"` or `"vscode"`.
    pub fn keymap_name(&self) -> &'static str {
        self.session_view().map_or("", |v| v.keymap_name())
    }

    /// The status-bar keymap indicator: the active keymap's name in
    /// brackets, followed for a modal keymap by its mode between dashes —
    /// `"[vim] -- Insert --"`, `"[vscode]"`. This is the mode-indicator
    /// convention decision D-039 names: an app with a status bar shows
    /// this segment (or its own rendering of [`Self::keymap_name`] and
    /// [`Self::mode_label`] in the same shape), so a keymap switch through
    /// [`Self::apply_keymap_command`] is visible at once. vim's empty
    /// Normal-mode label reads `Normal`.
    pub fn keymap_indicator(&self) -> String {
        let name = self.keymap_name();
        if name != quadraui_editor::keymap::VIM_KEYMAP_NAME {
            return format!("[{name}]");
        }
        let mode = self.mode_label();
        let mode = if mode.is_empty() { "Normal" } else { &mode };
        format!("[{name}] -- {mode} --")
    }

    /// The last status message the keymap reported.
    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    /// Swaps the keymap, keeping the selections and closing whatever the
    /// outgoing keymap left open (a vim Insert session's undo group).
    /// Drops any chord the session's own mapping resolution is mid-way
    /// through buffering for this view — [`Session::set_keymap`] already
    /// does this itself, since it was resolved against the outgoing
    /// keymap's modes, and replaying it through the new keymap would run
    /// keys it never saw pressed.
    pub fn set_keymap(&mut self, keymap: Box<dyn Keymap>) {
        let mut host = self.new_host();
        self.session
            .borrow_mut()
            .set_keymap(&mut host, self.view, keymap);
        self.take_host(host);
    }

    /// Whether a vim Insert/Replace session is holding a document undo
    /// group open across `handle_key` calls, until its `<Esc>`. VS Code's
    /// typing burst is the other group held open this way; it closes
    /// without a key, through `Editor::close_undo_burst`.
    fn has_open_insert_session(&self) -> bool {
        self.keymap_name() == quadraui_editor::keymap::VIM_KEYMAP_NAME
            && matches!(self.mode_label().as_str(), "Insert" | "Replace")
    }

    /// Closes an open VS Code typing burst, then an open vim
    /// Insert/Replace session ([`Self::has_open_insert_session`]), so [`Document::undo`]/
    /// [`Document::redo`], which both refuse while its undo group is
    /// open, can act. It sends the session's own `<Esc>` straight to the
    /// keymap ([`Self::run_key`]), bypassing the mapping table, so the
    /// same keymap instance ends the session the way a user's `<Esc>`
    /// would: the engine's registers, marks, search pattern, macros, `.`
    /// repeat and host context all carry on, and the mode reads
    /// `"Normal"` again. Any chord the session was mid-way through
    /// buffering for this view is dropped. In every other state this
    /// does nothing at all.
    fn close_open_group(&mut self) {
        let mut host = self.new_host();
        // A burst's close is only an `UndoGroupEnd`, which leaves nothing
        // unhandled.
        let _ = self
            .session
            .borrow_mut()
            .close_undo_burst(&mut host, self.view);
        self.take_host(host);
        if !self.has_open_insert_session() {
            return;
        }
        self.session.borrow_mut().drop_pending_mapping(self.view);
        self.run_key(
            TextKey::Named(quadraui_text::NamedKey::Escape),
            TextModifiers::default(),
        );
    }

    /// The message [`Self::read_only_guard_after`]/[`Self::refuse_if_read_only`]
    /// leave in [`Self::message`] for a blocked edit.
    const READ_ONLY_MESSAGE: &'static str = "Cannot edit: read-only";

    /// Sets [`Self::message`] and returns `true` when [`Self::read_only`]
    /// is set, for a direct editing method ([`Self::cut`],
    /// [`Self::paste_into_primary`], [`Self::undo`], [`Self::redo`]) that
    /// always either edits the document or restores a prior state of it —
    /// unlike [`Self::dispatch_key`]/[`Self::run_command_line`], which let
    /// a key or `:` line through unconditionally since the very same one
    /// means "navigate" in one keymap (or ex form) and "edit" in another;
    /// see [`Self::read_only_guard_before`] for those two instead. `false`
    /// (do nothing else) when the widget isn't read-only.
    fn refuse_if_read_only(&mut self) -> bool {
        if self.read_only {
            self.message = Some(Self::READ_ONLY_MESSAGE.to_string());
        }
        self.read_only
    }

    /// Starts the guard [`Self::dispatch_key`]/[`Self::run_command_line`]
    /// wrap a keymap-driven key or `:` command line in — the one shape
    /// this widget can't classify ahead of time as "edits" or "doesn't"
    /// (vim's `dd` edits, `j` doesn't; `:d` edits, `:42` doesn't; `u`
    /// restores an older state). Closes any dangling undo group first
    /// ([`Self::close_open_group`]), so whatever edit the wrapped call
    /// makes (if it makes one at all) commits as its own isolated step
    /// rather than silently joining one already open. Returns the
    /// snapshot to compare against after, or `None` when
    /// [`Self::read_only`] is unset, in which case the wrapped call runs
    /// exactly as a writable widget's would, with
    /// [`Self::read_only_guard_after`] then a no-op.
    fn read_only_guard_before(&mut self) -> Option<ReadOnlyGuard> {
        if !self.read_only {
            return None;
        }
        self.close_open_group();
        Some(ReadOnlyGuard {
            text: self.text(),
            history: self.history_position()?,
        })
    }

    /// Where this widget's document's undo history stands right now —
    /// see [`HistoryPosition`]. `None` with no view/document to read.
    fn history_position(&self) -> Option<HistoryPosition> {
        let view = self.session_view()?;
        let doc = self.doc(view.document())?;
        Some(match doc.linear_redo_depth() {
            Some(depth) => HistoryPosition::Linear(depth),
            None => HistoryPosition::Tree(doc.undo_tree_current_id()),
        })
    }

    /// [`Self::read_only_guard_before`]'s other half: if the wrapped call
    /// changed the text or moved the undo history, closes whatever group
    /// it left open ([`Self::close_open_group`]) and walks the history
    /// back to exactly where `before` recorded it, through the same
    /// machinery a real `u`/`Ctrl-R` ([`Self::step_history`]) uses.
    ///
    /// `u`/`Ctrl-Z`/`Ctrl-R` apply their own `Document::undo`/`redo`
    /// *inside* the call this wraps (`Editor::apply_effects`'s
    /// `Effect::Undo`/`Effect::Redo` handling), so the correction's
    /// direction depends on what the call did, read off [`HistoryPosition`]:
    ///
    /// - **Linear, more redos queued than before:** the call undid that
    ///   many steps; redoing exactly that many puts every step back.
    /// - **Linear, otherwise:** the call either redid some steps (fewer
    ///   queued) or committed a fresh edit (none queued, as one step,
    ///   since the group was closed going in); undoing until the text
    ///   matches again, at most as many steps as the redos it consumed
    ///   (or one, for an edit), restores it. The redo history an edit
    ///   discarded stays discarded — a linear history has nowhere to keep
    ///   it.
    /// - **Tree:** jumps straight back to the recorded node
    ///   ([`Document::undo_tree_jump_to`]), whatever the call did; a
    ///   refused edit's node stays behind as an abandoned branch, the way
    ///   every edit made after an undo does on a tree.
    ///
    /// The correction itself never touches
    /// [`quadraui_editor::Editor::take_last_edits`] (restoring a
    /// snapshot replays no edit, same as a real `u`/`Ctrl-Z`), but the
    /// refused call's own forward edit did; this drains and discards
    /// that now-undone edit before it can reach [`Self::sync_decorations`]
    /// and shift (or drop) a decoration by a change that no longer
    /// exists. Sets [`Self::message`] to say the edit was refused. A
    /// no-op when `before` is `None` (read-only was off going in) or the
    /// call touched neither the text nor the history.
    fn read_only_guard_after(&mut self, before: Option<ReadOnlyGuard>) {
        let Some(before) = before else {
            return;
        };
        self.close_open_group();
        let Some(after) = self.history_position() else {
            return;
        };
        if self.text() == before.text && after == before.history {
            return;
        }
        match (before.history, after) {
            (HistoryPosition::Linear(was), HistoryPosition::Linear(now)) if now > was => {
                for _ in was..now {
                    if !self.step_history(false) {
                        break;
                    }
                }
            }
            (HistoryPosition::Linear(was), HistoryPosition::Linear(now)) => {
                let max_steps = (was - now).max(1);
                let mut steps = 0;
                while steps < max_steps && self.text() != before.text && self.step_history(true) {
                    steps += 1;
                }
            }
            (HistoryPosition::Tree(Some(node)), HistoryPosition::Tree(_)) => {
                self.jump_to_undo_node(node);
            }
            _ => {
                self.step_history(true);
            }
        }
        let mut session = self.session.borrow_mut();
        let _ = session.take_last_edits();
        let _ = session.take_last_edits_overflowed();
        drop(session);
        self.message = Some(Self::READ_ONLY_MESSAGE.to_string());
    }

    /// Restores undo-tree node `node` ([`Document::undo_tree_jump_to`])
    /// and collapses this view's selections to a bare cursor, the way
    /// [`Self::step_history`] leaves them after a single step.
    fn jump_to_undo_node(&mut self, node: usize) {
        let Some(doc_id) = self.session_view().map(|v| v.document()) else {
            return;
        };
        if self.edit_doc(doc_id, |doc| doc.undo_tree_jump_to(node)) != Some(true) {
            return;
        }
        if let Some(mut view) = self.session_view_mut() {
            let head = view.selections().primary().head;
            view.set_selections(Selections::single(Selection::new(head, head)));
        }
    }

    /// Applies a `keymap.toggle` / `keymap.set` [`Effect::HostCommand`] to
    /// this widget's own session, switching between the two keymaps this
    /// crate ships (`"vim"` and `"vscode"`) through [`Self::set_keymap`] —
    /// the reference integration decision D-039 asks every app wiring
    /// `quadraui_editor::keymap::KeymapCommand` to copy. `name`/`args` are
    /// the command id and arguments from [`Self::take_host_commands`], or
    /// from an unhandled [`Effect::HostCommand`] [`Self::update`]/a
    /// submitted `:` command line returned (the `:set keymap=` ex form
    /// surfaces as the same command id — see
    /// [`quadraui_editor::keymap::KeymapCommand::from_command`]).
    ///
    /// Returns the keymap now driving the view: switched for
    /// [`quadraui_editor::keymap::KeymapCommand::Toggle`]/`Set`, unchanged
    /// for `Query` (which also sets [`Self::message`] to
    /// `keymap=<name>`, the report `:set keymap?` shows). Returns `None` when `name`/`args` isn't a keymap
    /// command at all, or names a keymap this widget has no built-in for
    /// (an app with its own third keymap, e.g. `"excel"`, parses
    /// `name`/`args` with `KeymapCommand::from_command` itself and builds
    /// its own `Box<dyn Keymap>` instead of calling this method).
    ///
    /// This only ever switches the running session — it never reads or
    /// writes the persisted startup setting
    /// ([`quadraui_editor::keymap::KEYMAP_SETTING_KEY`]), which an app
    /// applies once at launch through [`Self::new_with_startup_keymap`].
    pub fn apply_keymap_command(&mut self, name: &str, args: &[String]) -> Option<&'static str> {
        use quadraui_editor::keymap::{KeymapCommand, VIM_KEYMAP_NAME};
        const DEFAULT_KEYMAP: &str = "vscode";
        let cmd = KeymapCommand::from_command(name, args)?;
        let current = self.keymap_name();
        let Some(target) = cmd.target(current, DEFAULT_KEYMAP) else {
            // `KeymapCommand::Query`: report the current keymap as a
            // status message, switching nothing.
            self.message = Some(format!("keymap={current}"));
            return Some(current);
        };
        match target {
            VIM_KEYMAP_NAME => {
                self.set_keymap(Box::new(VimKeymap::new(Default::default())));
                Some(VIM_KEYMAP_NAME)
            }
            DEFAULT_KEYMAP => {
                self.set_keymap(Box::new(VsCodeKeymap::new(Default::default())));
                Some(DEFAULT_KEYMAP)
            }
            _ => None,
        }
    }

    /// This widget's own current value for `option` — [`Self::line_numbers`]
    /// for [`quadraui_editor::view_option::ViewOption::Number`], the
    /// session view's own [`quadraui_editor::View::wrap`] for `Wrap`
    /// (`false` once the view itself is gone).
    fn view_option(&self, option: quadraui_editor::view_option::ViewOption) -> bool {
        use quadraui_editor::view_option::ViewOption;
        match option {
            ViewOption::Number => self.line_numbers,
            ViewOption::Wrap => self.session_view().is_some_and(|v| v.wrap()),
        }
    }

    /// Applies a `number`/`wrap` [`quadraui_editor::view_option::ViewOptionCommand`]
    /// to this widget's own gutter/[`quadraui_editor::View::set_wrap`] —
    /// the counterpart [`Self::apply_view_option_command`] calls on
    /// itself before handing the same command on to
    /// [`Self::take_host_commands`].
    fn set_view_option(&mut self, option: quadraui_editor::view_option::ViewOption, value: bool) {
        use quadraui_editor::view_option::ViewOption;
        match option {
            ViewOption::Number => self.set_line_numbers(value),
            ViewOption::Wrap => {
                if let Some(mut view) = self.session_view_mut() {
                    view.set_wrap(value);
                }
            }
        }
    }

    /// Applies a `number`/`wrap` [`Effect::HostCommand`] to this widget's
    /// own session — [`Self::run_command_line`] calls this on every
    /// `:set number`/`:set nonumber`/`:set wrap`/… token's own command
    /// id/args before [`Self::update`] ever sees it, since (unlike
    /// [`Self::apply_keymap_command`], which the app must call itself —
    /// there's no single right keymap for this widget to switch to on
    /// its own) there's only one way a view option applies to this
    /// widget's own session. `name`/`args` are the command id and
    /// arguments [`quadraui_editor::view_option::ViewOptionCommand::from_command`]
    /// parses — the same shape [`Self::take_host_commands`] drains, so a
    /// host with more than one `EditorWidget` (or one that persists the
    /// setting) calls this again on each of its other editors with the
    /// same `name`/`args` to keep them in step, the way
    /// [`Self::apply_keymap_command`]'s own doc describes for `keymap`.
    ///
    /// Returns the option's new value: unchanged for
    /// [`quadraui_editor::view_option::ViewOptionCommand::Query`] (which
    /// also sets [`Self::message`] to `number`/`nonumber` or
    /// `wrap`/`nowrap`, the report `:set number?`/`:set wrap?` shows, the
    /// same `name`/`no{name}` shape vim's own boolean options report).
    /// Returns `None` when `name`/`args` isn't a view-option command at
    /// all.
    pub fn apply_view_option_command(&mut self, name: &str, args: &[String]) -> Option<bool> {
        use quadraui_editor::view_option::ViewOptionCommand;
        let cmd = ViewOptionCommand::from_command(name, args)?;
        let option = cmd.option();
        let current = self.view_option(option);
        let value = match cmd {
            ViewOptionCommand::Query(_) => {
                let name = option.name();
                self.message = Some(if current {
                    name.to_string()
                } else {
                    format!("no{name}")
                });
                return Some(current);
            }
            ViewOptionCommand::Set(_, value) => value,
            ViewOptionCommand::Toggle(_) => !current,
        };
        self.set_view_option(option, value);
        Some(value)
    }

    /// Applies every `view.number`/`view.wrap` [`Effect::HostCommand`] in
    /// `effects` to this widget's own session right away through
    /// [`Self::apply_view_option_command`], recording each one into
    /// [`Self::host_commands`] so [`Self::take_host_commands`] still
    /// reports it — see that method's own doc for why a view option
    /// applies itself unconditionally rather than waiting for the app's
    /// own choice the way a keymap command does. Everything else in
    /// `effects` comes back unchanged, in order.
    fn apply_view_option_commands(&mut self, effects: Vec<Effect>) -> Vec<Effect> {
        use quadraui_editor::view_option::ViewOptionCommand;
        let mut unhandled = Vec::with_capacity(effects.len());
        for effect in effects {
            if let Effect::HostCommand(name, args) = &effect {
                if ViewOptionCommand::from_command(name, args).is_some() {
                    self.apply_view_option_command(name, args);
                    self.host_commands.push((name.clone(), args.clone()));
                    continue;
                }
            }
            unhandled.push(effect);
        }
        unhandled
    }

    /// Runs [`Self::reindent_lines_at`] for every `=`-reindent
    /// (`CommandId::INDENT`) command in [`Self::host_commands`] that
    /// [`Self::take_host`] just merged in — `=` reaches the keymap's
    /// grammar the same way `<`/`>`/`gd`/`Ctrl-W` do
    /// ([`quadraui_editor::host::EditorHost::unknown_command`], not a
    /// [`Self::update`]-returned [`Effect::HostCommand`] the way a
    /// submitted `:` line's own unhandled command does), so this is
    /// [`Self::apply_view_option_commands`]'s counterpart for that path
    /// rather than `update`'s own returned-effects one. A no-op while
    /// [`Self::auto_reindent`] is off — the command stays in
    /// [`Self::host_commands`] either way, for [`Self::take_host_commands`]
    /// to report, so an app with its own indenter still sees it.
    fn apply_pending_indent_commands(&mut self) {
        if !self.auto_reindent {
            return;
        }
        let pending = std::mem::take(&mut self.host_commands);
        for (name, args) in pending {
            if CommandId::new(name.clone()) == CommandId::INDENT {
                if let [start, end] = args.as_slice() {
                    if let (Ok(start), Ok(end)) = (start.parse(), end.parse()) {
                        self.reindent_lines_at(start, end);
                        continue;
                    }
                }
            }
            self.host_commands.push((name, args));
        }
    }

    /// This view's [`quadraui_editor::View::indent_settings`], converted
    /// into the [`quadraui_editor::IndentSettings`]
    /// [`Document::reindent_lines`] itself takes — the three fields both
    /// shapes carry, under the vim-flavoured names every keymap's own
    /// options round-trip through (see [`Keymap::indent_settings`]'s own
    /// doc).
    fn indent_settings(&self, view: &SessionView) -> quadraui_editor::IndentSettings {
        let ctx = view.indent_settings();
        quadraui_editor::IndentSettings {
            shiftwidth: ctx.shiftwidth,
            tabstop: ctx.tabstop,
            expandtab: ctx.expandtab,
        }
    }

    /// The buffer-edit half of `=`: re-indents `start_line..=end_line`
    /// through [`Document::reindent_lines`] as one undo step, then lands
    /// the cursor on the range's first line at its first non-blank
    /// column — the same convention [`quadraui_vim::operator_shift_join::shift_lines`]
    /// uses for `<`/`>` (`:h =` gives `=` no convention of its own beyond
    /// "leaves the cursor on the first line"). A no-op (returns `false`)
    /// while read-only, or with no view/document to reindent.
    fn reindent_lines_at(&mut self, start_line: usize, end_line: usize) -> bool {
        if self.refuse_if_read_only() {
            return false;
        }
        let Some(view) = self.session_view() else {
            return false;
        };
        let doc_id = view.document();
        let settings = self.indent_settings(&view);
        drop(view);
        let changed = self
            .edit_doc(doc_id, |doc| {
                doc.reindent_lines(start_line, end_line, &settings)
            })
            .unwrap_or(false);
        let line = start_line.min(self.line_count().saturating_sub(1));
        let col = self
            .doc(doc_id)
            .and_then(|doc| {
                doc.line(line)
                    .map(|l| l.chars().take_while(|c| c.is_whitespace()).count())
            })
            .unwrap_or(0);
        let target = Pos::new(line, col);
        if changed {
            if let Some(mut view) = self.session_view_mut() {
                view.note_host_undo_step(target);
            }
        }
        self.jump_to(target);
        self.scroll_to_cursor();
        changed
    }

    /// Re-indents the lines the primary selection covers (just the
    /// cursor's own line for a bare cursor) as one undo step, through the
    /// same [`Document::reindent_lines`] vim's own `=` drives — for a menu
    /// item or keybinding an app wires under either keymap, since neither
    /// ships an `=`-shaped grammar of its own under VS Code's bindings.
    /// Returns whether anything changed.
    pub fn reindent_selection(&mut self) -> bool {
        let Some(view) = self.session_view() else {
            return false;
        };
        let (lo, hi) = ordered(*view.selections().primary());
        drop(view);
        self.reindent_lines_at(lo.line, hi.line)
    }

    /// The node showing this editor. `message` wraps each input it
    /// reports in the view's own message type.
    pub fn node<M: 'static>(&self, message: impl Fn(EditorInput) -> M + 'static) -> Node<M> {
        let fold_col = self.gutter_cells().saturating_sub(1);
        widget::<M, Editor>(self.descriptor(Rect::default())).on_leaf(move |cx, event| {
            let (rows, cols) = cx.cells();
            let kind = input_for(cx.id, cx.focused, event, fold_col)?;
            Some(message(EditorInput {
                kind,
                viewport: Some((rows, cols)),
            }))
        })
    }

    /// Applies one input to the session, returning the effects the
    /// keymap produced that the session left for the host (a jump to
    /// another file, an unknown command, …).
    pub fn update(&mut self, input: EditorInput) -> Vec<Effect> {
        if let Some((rows, cols)) = input.viewport {
            let cols = cols.saturating_sub(self.gutter_cells());
            if let Some(mut view) = self.session_view_mut() {
                view.set_viewport_size(rows.max(1), cols.max(1));
            }
        }
        let unhandled = match input.kind {
            InputKind::Key { key, mods } => {
                // Every keypress starts from a clean slate: whatever
                // message the *previous* key (or a direct call like
                // `Self::undo`) left behind has already been seen, and a
                // key that sets no new one of its own (plain navigation,
                // say) should read as "nothing to report" rather than
                // still showing it stale.
                self.message = None;
                if self.prompt.is_some() {
                    self.drop_pending_mapping();
                    let unhandled = self.update_prompt(key, mods);
                    self.sync_decorations();
                    return unhandled;
                }
                if let Some(kind) = self.prompt_trigger(&key, mods) {
                    self.drop_pending_mapping();
                    // `:` from Visual mode (`:h v_:`) pre-fills `'<,'>`
                    // and leaves the engine's own mode/selection alone
                    // for now — see `Self::prompt_leaves_visual`'s own
                    // doc for why the Visual exit itself waits until the
                    // prompt closes rather than happening here. `/`/`?`
                    // from Visual mode (`:h v_/`) stay in Visual whether
                    // the prompt submits or is cancelled, so neither
                    // pre-fills a range nor sets that flag: the engine's
                    // own selection is already exactly what a plain
                    // `<Esc>` on it would leave.
                    let visual_range = self.visual_mode_active() && kind == PromptKind::Command;
                    self.prompt_leaves_visual = visual_range;
                    let mut prompt = Prompt::new(kind);
                    if visual_range {
                        prompt.set_text("'<,'>");
                    }
                    self.prompt = Some(prompt);
                    return Vec::new();
                }
                // `n`/`N` reach the keymap exactly like any other key
                // below — no widget-level repeat of their own: vim's
                // native grammar already reads whichever search (a `/`/
                // `?` this widget's own prompt submitted, or a `*`/`#`/
                // `gn` it never saw at all) the session's shared search
                // state ([`quadraui_editor::Editor::last_search`]) last
                // pointed at, so a second, widget-owned copy of "the last
                // search" can never drift from it.
                self.dispatch_key(key, mods)
            }
            InputKind::Place { line, col, extend } => {
                self.drop_pending_mapping();
                self.place_cursor(line, col, extend);
                Vec::new()
            }
            InputKind::SelectWord { line, col, extend } => {
                self.drop_pending_mapping();
                self.select_word(line, col, extend);
                Vec::new()
            }
            InputKind::Scroll { lines } => {
                self.drop_pending_mapping();
                self.scroll_by(lines);
                return Vec::new();
            }
            InputKind::ToggleFold { line } => {
                self.drop_pending_mapping();
                // `input_for` fires this for any click in the gutter's
                // fold column, whether or not `line` actually shows a
                // marker there (it has no view/document to check against).
                // Gate on the marker here, where both are reachable: a
                // click on the blank spare column next to a fold's body
                // line must not resolve through `View::toggle_fold`'s own
                // enclosing-fold search, which also matches body lines and
                // would close the fold wrapped around whatever was
                // clicked. A click on a non-foldable row instead places
                // the cursor there, like any other gutter click.
                if self.fold_marker_at(line).is_some() {
                    self.toggle_fold_at(line);
                } else {
                    self.place_cursor(line, 0, false);
                }
                return Vec::new();
            }
            InputKind::Paste(text) => {
                self.drop_pending_mapping();
                if let Some(prompt) = self.prompt.as_mut() {
                    for c in text.chars().filter(|c| *c != '\n' && *c != '\r') {
                        prompt.push(c);
                    }
                } else {
                    self.paste_clipboard_text(&text);
                }
                self.sync_decorations();
                return Vec::new();
            }
        };
        self.sync_decorations();
        self.scroll_to_cursor();
        unhandled
    }

    /// Feeds every edit this call's input just made into
    /// [`Self::decorations`], through [`Session::take_last_edits`] — the
    /// same drain [`quadraui_editor::view::Editor`] already keeps for
    /// re-mapping every other view's selections and fold regions, so a
    /// diagnostic or gutter sign this widget is showing shifts (or, per
    /// [`Decorations`]'s own module doc, drops) right along with them.
    /// Clears every layer outright instead of shifting it when the drain
    /// itself says it dropped an edit off the front
    /// ([`Session::take_last_edits_overflowed`]): a decoration anchored
    /// to a position [`Decorations::notify_edit`] never saw shift for is
    /// worse than one the host just has to re-push.
    fn sync_decorations(&mut self) {
        let mut session = self.session.borrow_mut();
        let edits = session.take_last_edits();
        let overflowed = session.take_last_edits_overflowed();
        drop(session);
        if overflowed {
            self.decorations = Decorations::new();
            self.pending_edits_overflowed = true;
        } else if !edits.is_empty() {
            self.decorations.notify_edits(&edits);
        }
        self.pending_edits.extend(edits);
        if self.pending_edits.len() > MAX_PENDING_EDITS {
            let overflow = self.pending_edits.len() - MAX_PENDING_EDITS;
            self.pending_edits.drain(0..overflow);
            self.pending_edits_overflowed = true;
        }
    }

    /// Drops any chord the session's own mapping resolution is mid-way
    /// through buffering for this view (see
    /// [`quadraui_editor::Editor::dispatch_key`]) without running it — a
    /// pointer action, a keymap switch, or anything else that isn't the
    /// chord's own next key.
    fn drop_pending_mapping(&mut self) {
        self.session.borrow_mut().drop_pending_mapping(self.view);
    }

    /// Resolves one key against the session's own mapping table and
    /// active keymap — [`Session::dispatch_key`] owns the whole chord
    /// table (`ExState::mappings`)/ex-command/replay wiring a mapping's
    /// rhs needs; this widget only supplies the `Host` plumbing every
    /// session call needs. See that method's own doc for the resolution
    /// itself.
    fn dispatch_key(&mut self, key: Key, mods: Modifiers) -> Vec<Effect> {
        let guard = self.read_only_guard_before();
        let mut host = self.new_host();
        let effects =
            self.session
                .borrow_mut()
                .dispatch_key(&mut host, self.view, key.into(), mods.into());
        self.take_host(host);
        self.read_only_guard_after(guard);
        effects
    }

    /// Runs one key straight through the session's active keymap,
    /// bypassing the mapping table entirely — for
    /// [`EditorWidget::close_open_group`]'s own synthetic `<Esc>`, a
    /// session key this widget sends on the user's behalf rather than
    /// one it actually pressed. [`Session::handle_key`] already steps
    /// any replay the key starts and runs any `:` line the keymap (or a
    /// replayed key) produces, so there's nothing left for this wrapper
    /// to do beyond the `Host` plumbing every session call needs.
    fn run_key(&mut self, key: TextKey, mods: TextModifiers) -> Vec<Effect> {
        let mut host = self.new_host();
        let effects = self
            .session
            .borrow_mut()
            .handle_key(&mut host, self.view, key, mods);
        self.take_host(host);
        effects
    }

    /// `:`/`/`/`?` in vim's Normal mode, and all three from Visual mode
    /// too (`:h v_:`, `:h v_/`), open the built-in prompt — real vim's
    /// own trigger keys, and the only ones this widget binds itself (VS
    /// Code mode has no `:`-command convention of its own — an app
    /// wanting a find/command surface there drives
    /// [`EditorWidget::open_command_line`]/[`EditorWidget::open_search`]
    /// from whatever key it chooses instead). A `/`/`?` opened from
    /// Visual mode submits through the exact same
    /// [`EditorWidget::run_search`] leg a Normal-mode one does: the vim
    /// engine's own motion-landing helper only ever moves a Visual
    /// selection's `head`, keeping `anchor` where Visual was entered, so
    /// nothing here has to special-case extending the selection itself —
    /// unlike `:`, which leaves Visual once the line runs
    /// ([`Self::prompt_leaves_visual`]), a search from Visual mode stays
    /// in it, matched or not. `None` when
    /// [`EditorWidget::with_command_line`] has turned the trigger off, a
    /// chord/count is still pending, or `key` isn't one of the three.
    fn prompt_trigger(&self, key: &Key, mods: Modifiers) -> Option<PromptKind> {
        if !self.auto_prompt || self.keymap_name() != "vim" || mods.ctrl || mods.alt || mods.cmd {
            return None;
        }
        let in_normal = matches!(self.mode_label().as_str(), "" | "Normal");
        let in_visual = self.visual_mode_active();
        if !in_normal && !in_visual {
            return None;
        }
        if self
            .session_view()
            .is_some_and(|v| v.has_pending_normal_input())
        {
            return None;
        }
        match key {
            Key::Char(':') => Some(PromptKind::Command),
            Key::Char('/') => Some(PromptKind::SearchForward),
            Key::Char('?') => Some(PromptKind::SearchBackward),
            _ => None,
        }
    }

    /// Whether the engine is currently in one of vim's three Visual
    /// modes (`v`/`V`/`Ctrl-V`) — true independent of whether a prompt is
    /// open, unlike [`EditorWidget::mode_label`], which reports
    /// `"Command"`/`"Search"` once one is.
    fn visual_mode_active(&self) -> bool {
        matches!(
            self.session_view()
                .map_or_else(String::new, |v| v.mode_label().to_string())
                .as_str(),
            "Visual" | "VisualLine" | "VisualBlock"
        )
    }

    /// Applies one key to the open prompt: types into it, moves its
    /// cursor (`Left`/`Right`/`Home`/`End`), edits it in bulk (`Ctrl-U`
    /// clears to the start, `Ctrl-W` deletes the word before the
    /// cursor), browses its history (`Up`/`Down`), or Enter/Escape/
    /// Backspace act on it (Backspace on an already-empty line cancels
    /// it, vim's own convention). Once the prompt closes this way (by
    /// submitting or cancelling, not by a plain keystroke that leaves it
    /// open), a prompt opened from Visual mode
    /// ([`Self::prompt_leaves_visual`]) sends the engine a synthetic
    /// `<Esc>` to leave Visual for real — its effects append to whatever
    /// this call already produced (a submitted `:` command line's own
    /// unhandled effects, via [`EditorWidget::submit_prompt`]).
    fn update_prompt(&mut self, key: Key, mods: Modifiers) -> Vec<Effect> {
        if mods.ctrl && !mods.alt && !mods.cmd {
            match key {
                Key::Char('u') => {
                    if let Some(prompt) = self.prompt.as_mut() {
                        prompt.clear_to_start();
                    }
                }
                Key::Char('w') => {
                    if let Some(prompt) = self.prompt.as_mut() {
                        prompt.delete_word_back();
                    }
                }
                _ => {}
            }
            return Vec::new();
        }
        if mods.alt || mods.cmd {
            return Vec::new();
        }
        let mut effects = match key {
            Key::Named(NamedKey::Escape) => {
                self.prompt = None;
                Vec::new()
            }
            Key::Named(NamedKey::Enter) => {
                let Some(prompt) = self.prompt.take() else {
                    return Vec::new();
                };
                self.submit_prompt(prompt)
            }
            Key::Named(NamedKey::Backspace) => {
                let cancel = self.prompt.as_mut().map(Prompt::backspace).unwrap_or(false);
                if cancel {
                    self.prompt = None;
                }
                Vec::new()
            }
            Key::Named(NamedKey::Left) => {
                if let Some(prompt) = self.prompt.as_mut() {
                    prompt.move_left();
                }
                Vec::new()
            }
            Key::Named(NamedKey::Right) => {
                if let Some(prompt) = self.prompt.as_mut() {
                    prompt.move_right();
                }
                Vec::new()
            }
            Key::Named(NamedKey::Home) => {
                if let Some(prompt) = self.prompt.as_mut() {
                    prompt.move_home();
                }
                Vec::new()
            }
            Key::Named(NamedKey::End) => {
                if let Some(prompt) = self.prompt.as_mut() {
                    prompt.move_end();
                }
                Vec::new()
            }
            Key::Named(NamedKey::Up) => {
                if let Some(prompt) = self.prompt.as_mut() {
                    let history: &[String] = match prompt.kind {
                        PromptKind::Command => &self.cmdline_history,
                        PromptKind::SearchForward | PromptKind::SearchBackward => {
                            &self.search_history
                        }
                    };
                    prompt.history_up(history);
                }
                Vec::new()
            }
            Key::Named(NamedKey::Down) => {
                if let Some(prompt) = self.prompt.as_mut() {
                    let history: &[String] = match prompt.kind {
                        PromptKind::Command => &self.cmdline_history,
                        PromptKind::SearchForward | PromptKind::SearchBackward => {
                            &self.search_history
                        }
                    };
                    prompt.history_down(history);
                }
                Vec::new()
            }
            Key::Char(c) => {
                if let Some(prompt) = self.prompt.as_mut() {
                    prompt.push(c);
                }
                Vec::new()
            }
            _ => Vec::new(),
        };
        if self.prompt.is_none() && self.prompt_leaves_visual {
            self.prompt_leaves_visual = false;
            effects.extend(self.run_key(
                TextKey::Named(quadraui_text::NamedKey::Escape),
                TextModifiers::default(),
            ));
        }
        effects
    }

    /// Submits the prompt that was just closed: runs a `:` command line
    /// through [`EditorWidget::run_command_line`], or starts (or
    /// restarts, for an empty line re-using the last pattern — vim's own
    /// convention) a `/`/`?` search. A non-empty line is appended to
    /// [`Self::cmdline_history`]/[`Self::search_history`] first, unless
    /// it repeats the history's own most recent entry — vim's own
    /// `:`-history never grows for a line that would just be an
    /// immediate duplicate of the last one.
    ///
    /// The keys the prompt consumed (`:`/`/`/`?`, the line, `<CR>`) never
    /// reached the keymap, so they are handed to
    /// [`Session::record_keys`] first: a vim macro being recorded keeps
    /// them, and replays them through the engine's own command line.
    fn submit_prompt(&mut self, prompt: Prompt) -> Vec<Effect> {
        let text = prompt.text();
        let trigger = match prompt.kind {
            PromptKind::Command => ':',
            PromptKind::SearchForward => '/',
            PromptKind::SearchBackward => '?',
        };
        let keys: Vec<(TextKey, TextModifiers)> = std::iter::once(trigger)
            .chain(text.chars())
            .map(|c| (TextKey::Char(c), TextModifiers::default()))
            .chain(std::iter::once((
                TextKey::Named(quadraui_text::NamedKey::Enter),
                TextModifiers::default(),
            )))
            .collect();
        self.session.borrow_mut().record_keys(self.view, &keys);
        let history = match prompt.kind {
            PromptKind::Command => &mut self.cmdline_history,
            PromptKind::SearchForward | PromptKind::SearchBackward => &mut self.search_history,
        };
        if !text.is_empty() && history.last().map(String::as_str) != Some(text.as_str()) {
            history.push(text.clone());
        }
        match prompt.kind {
            PromptKind::Command => self.run_command_line(&text),
            PromptKind::SearchForward => self.run_search(text, true),
            PromptKind::SearchBackward => self.run_search(text, false),
        }
    }

    /// Whether `line` (the `:` command line just submitted, its leading
    /// `:` not yet stripped) is a spelling of `:noh[lsearch]` — checked
    /// ahead of [`execute_line`] itself, since the ex-core layer has no
    /// concept of search highlighting to clear (its clearing is this
    /// widget's own `:noh`-independent [`EditorWidget::search`] state).
    fn is_nohlsearch_command(line: &str) -> bool {
        let line = line.strip_prefix(':').unwrap_or(line).trim_start();
        let end = line
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(line.len());
        let name = &line[..end];
        name.len() >= 3 && "nohlsearch".starts_with(name)
    }

    /// Runs one `:` command line against the session's document through
    /// [`execute_line`], applying whatever it produces that names this
    /// widget's own view directly (a bare-range jump moves the cursor, an
    /// error or status line becomes [`EditorWidget::message`], a `number`/
    /// `wrap` token goes straight to [`Self::apply_view_option_commands`])
    /// and returning everything else unhandled — a `:w`/`:q`/plugin
    /// command surfaces as [`Effect::HostCommand`] for the app to
    /// interpret, same as a keymap-originated effect from
    /// [`EditorWidget::update`].
    fn run_command_line(&mut self, line: &str) -> Vec<Effect> {
        if Self::is_nohlsearch_command(line) {
            self.hlsearch_suppressed_for = self
                .session
                .borrow()
                .last_search()
                .map(|(pattern, _)| pattern.to_string());
        }
        let guard = self.read_only_guard_before();
        let mut host = self.new_host();
        let effects = self
            .session
            .borrow_mut()
            .run_command_line(&mut host, self.view, line);
        self.take_host(host);
        self.scroll_to_cursor();
        self.read_only_guard_after(guard);
        self.apply_view_option_commands(effects)
    }

    /// Moves the primary cursor to `pos`, collapsing every other
    /// selection — the "stay in this document" half of [`Effect::Jump`],
    /// also used by a bare `:<n>` range and a `/`/`?` search match.
    fn jump_to(&mut self, pos: Pos) {
        if let Some(mut view) = self.session_view_mut() {
            view.set_selections(Selections::cursor(pos));
        }
    }

    /// Submits a `/`/`?` search for `pattern`, direction `forward`,
    /// through [`Session::submit_search`] — vim's own engine state is the
    /// single source of truth for the match jumped to and the pattern
    /// `n`/`N`/`*`/`#` repeat, so this widget only forwards the request
    /// and applies whatever host-facing effect (a jump, an `E486`
    /// message) comes back.
    ///
    /// Clears [`Self::hlsearch_suppressed_for`] first: vim turns
    /// `'hlsearch'` back on for *any* search command, including one that
    /// lands back on the exact pattern a prior `:noh` suppressed.
    fn run_search(&mut self, pattern: String, forward: bool) -> Vec<Effect> {
        self.hlsearch_suppressed_for = None;
        let mut host = self.new_host();
        let effects = self
            .session
            .borrow_mut()
            .submit_search(&mut host, self.view, &pattern, forward);
        self.take_host(host);
        self.scroll_to_cursor();
        effects
    }

    /// The pattern live for incremental highlight: the open search
    /// prompt's own in-progress text, or (once it's closed) the
    /// session's last search — vim's own `'hlsearch'`, kept highlighted
    /// until a new search changes the pattern or `:noh` suppresses this
    /// one. `None` while a `:` command line (not a search) is open,
    /// there's never been a search, or `:noh` just suppressed exactly
    /// this pattern (a later search that lands back on the same pattern
    /// un-suppresses it, same as a genuinely new one).
    fn highlight_pattern(&self) -> Option<String> {
        if let Some(prompt) = &self.prompt {
            return prompt.is_search().then(|| prompt.text());
        }
        let pattern = self
            .session
            .borrow()
            .last_search()
            .map(|(pattern, _)| pattern.to_string())?;
        if self.hlsearch_suppressed_for.as_deref() == Some(pattern.as_str()) {
            return None;
        }
        Some(pattern)
    }

    /// `doc`'s attached [`quadraui_syntax::Syntax`] highlights for just the
    /// buffer lines `rows_plan` actually shows, as `(first_line, lines)` —
    /// `lines[i]` is buffer line `first_line + i`'s spans, each already
    /// mapped through [`Self::theme`] to an [`EditorStyledSpan`]. `None`
    /// when [`Self::with_highlighter`] overrides it, no `Syntax` is
    /// attached, the `syntax` feature is off, or `rows_plan` is empty (no
    /// rows to highlight at all). See [`Self::descriptor`], the only
    /// caller — computed once per descriptor build, not once per line, and
    /// over just `rows_plan`'s own line range
    /// ([`quadraui_syntax::Syntax::visible_line_highlights`]) rather than
    /// the whole document.
    #[cfg(feature = "syntax")]
    fn syntax_lines(
        &self,
        doc: &Document,
        rows_plan: &[quadraui_editor::view::VisualRow],
    ) -> Option<(usize, Vec<Vec<EditorStyledSpan>>)> {
        if self.highlighter.is_some() {
            return None;
        }
        let syntax = doc.syntax()?;
        let first_line = rows_plan.iter().map(|row| row.line).min()?;
        let last_line = rows_plan.iter().map(|row| row.line).max()?;
        Some((
            first_line,
            syntax
                .visible_line_highlights(first_line, last_line + 1)
                .into_iter()
                .map(|line| {
                    line.into_iter()
                        .map(|h| EditorStyledSpan {
                            start_byte: h.start_byte,
                            end_byte: h.end_byte,
                            style: Style {
                                fg: syntax_scope_color(&h.scope, &self.theme),
                                bg: None,
                                bold: false,
                                italic: false,
                                font_scale: 1.0,
                            },
                        })
                        .collect()
                })
                .collect(),
        ))
    }

    #[cfg(not(feature = "syntax"))]
    fn syntax_lines(
        &self,
        _doc: &Document,
        _rows_plan: &[quadraui_editor::view::VisualRow],
    ) -> Option<(usize, Vec<Vec<EditorStyledSpan>>)> {
        None
    }

    /// Undoes (`undo`) or redoes one step of the document's history and
    /// pulls the selections back inside the restored text, reporting
    /// whether there was a step to take — behind the keymap-neutral
    /// [`Self::undo`]/[`Self::redo`]. Closes an open vim Insert/Replace
    /// session or VS Code typing burst first ([`Self::close_open_group`]),
    /// since [`Document::undo`]/[`Document::redo`] both refuse while its
    /// undo group is open.
    fn step_history(&mut self, undo: bool) -> bool {
        let Some(doc_id) = self.session_view().map(|v| v.document()) else {
            return false;
        };
        self.close_open_group();
        let changed = self
            .edit_doc(doc_id, |doc| if undo { doc.undo() } else { doc.redo() })
            .unwrap_or(false);
        if !changed {
            self.message = Some(if undo {
                "Already at oldest change".into()
            } else {
                "Already at newest change".into()
            });
            return false;
        }
        // `edit_doc` has already clamped every view's selections
        // (this one included) back inside the restored document; collapse
        // this view's own to a bare cursor at its already-clamped head,
        // same as vim/VS Code leave no selection standing after undo/redo.
        if let Some(mut view) = self.session_view_mut() {
            let mut sels = view.selections().clone();
            sels.map(|sel| Selection::cursor(sel.head));
            view.set_selections(sels);
        }
        true
    }

    /// The gutter's width in cells: the line numbers plus one space.
    fn gutter_cells(&self) -> usize {
        if self.line_numbers {
            self.line_count().to_string().len() + 1
        } else {
            0
        }
    }

    fn take_host(&mut self, host: Host) {
        if host.message.is_some() {
            self.message = host.message;
        }
        self.host_commands.extend(host.host_commands);
        if host.copied_text.is_some() {
            self.copied_text = host.copied_text;
        }
        self.apply_pending_indent_commands();
    }

    /// Drains the `Effect::HostCommand`s the active keymap sent straight to
    /// the host since the last call — see [`Host`]'s own doc for how this
    /// differs from a submitted `:` command line's own unhandled
    /// `Effect::HostCommand`, which [`EditorWidget::update`] returns
    /// directly instead.
    pub fn take_host_commands(&mut self) -> Vec<(String, Vec<String>)> {
        std::mem::take(&mut self.host_commands)
    }

    /// Drains every key chord the active keymap declined since the last
    /// call — [`quadraui_editor::Editor::take_unhandled_keys`]'s own
    /// [`quadraui_text::KeyOutcome::Unhandled`], reported for a key typed
    /// straight into [`Self::update`] and for one a macro or dot-repeat
    /// replay, or one of this crate's own `:map`-style mappings, ran on
    /// its own behalf. Each entry is one chord, in the order it was
    /// declined — one key for most (an unbound `K`), two for `ZZ`/`ZQ`
    /// (vim reserves both for a host to bind: this widget makes neither
    /// mean anything on its own, so an app wanting `ZZ` to save-and-close
    /// reads it from here and calls its own save). A key this widget's
    /// own `:`/`/`/`?` prompt consumed, or one still pending inside a
    /// chord/count/mapping, never appears here.
    pub fn take_unhandled_keys(&mut self) -> Vec<Vec<(Key, Modifiers)>> {
        self.session
            .borrow_mut()
            .take_unhandled_keys(self.view)
            .into_iter()
            .map(|chord| {
                chord
                    .into_iter()
                    .map(|(k, m)| (k.into(), m.into()))
                    .collect()
            })
            .collect()
    }

    /// Drains the text a copy since the last call left on the clipboard —
    /// a keymap-driven one (VS Code's `Ctrl+C`/`Ctrl+X`, vim's `"+`/`"*`
    /// yanks) via [`Self::update`], or a menu/toolbar one via
    /// [`Self::copy`]/[`Self::cut`] — so a host can show its own copy
    /// confirmation the way [`crate::runtime`]'s own Ctrl-C interception
    /// lets a plain text field's host do by reacting to
    /// [`crate::UiEvent::TextCopied`]: call this after [`Self::update`]
    /// (or right after [`Self::copy`]/[`Self::cut`] returns `true`) and,
    /// if it answers `Some`, react to it exactly as that broadcast event,
    /// e.g. by dispatching [`crate::UiEvent::TextCopied`] onward through
    /// a [`crate::runner::AppLogic`] built directly on this widget, or by
    /// setting the same "Copied!" status a [`super::View`] would show for
    /// one. `None` when nothing has been copied since the last call.
    pub fn take_copied_text(&mut self) -> Option<String> {
        self.copied_text.take()
    }

    /// [`Self::take_copied_text`], wrapped as the broadcast event itself
    /// — [`crate::UiEvent::TextCopied`] — rather than the bare `String` a
    /// host would otherwise wrap by hand. For a host built directly on
    /// [`crate::runner::AppLogic`], which already holds a `&mut dyn
    /// Backend` inside `handle` to dispatch through: call this right
    /// after [`Self::update`] (or [`Self::copy`]/[`Self::cut`]) and, if
    /// it answers `Some`, dispatch it through `app.handle(event,
    /// backend)` exactly as [`crate::runtime`]'s own Ctrl-C interception
    /// dispatches a plain text field's copy. A [`super::View`] has no
    /// `&mut dyn Backend` inside its own `update` to dispatch an event
    /// through — see [`Self::take_copied_text`]'s own doc for that case
    /// instead (reacting to the drained text directly, e.g. a "Copied!"
    /// status). `None` when nothing has been copied since the last call.
    ///
    /// ```
    /// use quadraui::app::EditorWidget;
    /// use quadraui::backend::Backend;
    /// use quadraui::runner::AppLogic;
    ///
    /// fn confirm_copy(
    ///     editor: &mut EditorWidget,
    ///     app: &mut dyn AppLogic<AreaId = ()>,
    ///     backend: &mut dyn Backend,
    /// ) {
    ///     if let Some(event) = editor.take_copied_event() {
    ///         app.handle(event, backend);
    ///     }
    /// }
    /// ```
    pub fn take_copied_event(&mut self) -> Option<crate::UiEvent> {
        self.take_copied_text().map(crate::UiEvent::TextCopied)
    }

    /// Replaces the whole document's text in one undo step, placing the
    /// cursor at the start — a host-driven "load new content" operation
    /// (e.g. a `Document.setText` call from a binding) rather than a
    /// buffer edit the keymap itself produced. Neither `Edit` here can
    /// fail (both target the document's own current bounds), so this
    /// discards [`Self::try_set_text`]'s `Result` rather than widening
    /// this method's own signature; call `try_set_text` directly to see
    /// it instead.
    pub fn set_text(&mut self, text: &str) {
        let _ = self.try_set_text(text);
    }

    /// [`Self::set_text`], reporting a failed [`Document::apply`] instead
    /// of silently discarding it. `Ok(())` when no document is open to
    /// replace, the same no-op [`Self::set_text`] falls back to in that
    /// case.
    pub fn try_set_text(&mut self, text: &str) -> Result<(), EditError> {
        let Some(doc_id) = self.session_view().map(|v| v.document()) else {
            return Ok(());
        };
        let last = self.line_count().saturating_sub(1);
        let end = Pos::new(last, self.line_len(last));
        let result = self
            .edit_doc(doc_id, |doc| {
                doc.begin_undo_group();
                let result = doc
                    .apply(Edit::delete(Range::new(Pos::new(0, 0), end)))
                    .and_then(|()| doc.apply(Edit::insert(Pos::new(0, 0), text)));
                doc.end_undo_group();
                result
            })
            .unwrap_or(Ok(()));
        self.jump_to(Pos::new(0, 0));
        result
    }

    /// The primary cursor's character offset from the start of the
    /// document, counting each line's own trailing newline as one
    /// character — the same convention a `Document.getCursorOffset`
    /// binding call reports.
    pub fn cursor_offset(&self) -> usize {
        let Some(head) = self.selections().map(|s| s.primary().head) else {
            return 0;
        };
        (0..head.line).map(|l| self.line_len(l) + 1).sum::<usize>() + head.col
    }

    /// Undoes one step of the document's history, independent of the
    /// active keymap — the same [`Document::undo`] vim's `u`/`Ctrl-R` and
    /// VS Code's `Ctrl-Z` reach through their keymaps' own
    /// `Effect::Undo`/`Effect::Redo` — callable directly for a host's own
    /// menu/toolbar with no key to synthesize. Returns whether there was
    /// anything to undo; see [`Self::can_undo`] to check first.
    pub fn undo(&mut self) -> bool {
        if self.refuse_if_read_only() {
            return false;
        }
        let changed = self.step_history(true);
        self.scroll_to_cursor();
        changed
    }

    /// [`Self::undo`]'s counterpart; see [`Self::can_redo`] to check
    /// first.
    pub fn redo(&mut self) -> bool {
        if self.refuse_if_read_only() {
            return false;
        }
        let changed = self.step_history(false);
        self.scroll_to_cursor();
        changed
    }

    /// Whether [`Self::undo`] has a step to take right now — for a host's
    /// menu/toolbar to grey the action out instead of calling it and
    /// getting a no-op (with its own "Already at oldest change" message).
    pub fn can_undo(&self) -> bool {
        self.session_view()
            .and_then(|v| self.doc(v.document()))
            .is_some_and(|d| d.can_undo())
    }

    /// [`Self::can_undo`]'s counterpart. While a vim Insert/Replace
    /// session that has already edited the text is open, this can answer
    /// `true` for a redo that [`Self::redo`] then reports as a no-op:
    /// closing that session commits its edits as a new undo step, which
    /// discards the redo history.
    pub fn can_redo(&self) -> bool {
        self.session_view()
            .and_then(|v| self.doc(v.document()))
            .is_some_and(|d| d.can_redo())
    }

    /// Replaces every selection with one spanning the whole document,
    /// from its very start to its very end — independent of either
    /// keymap's own "select all" grammar (VS Code's `Ctrl+A`; vim has
    /// none built in), reachable with no key to synthesize.
    pub fn select_all(&mut self) {
        let last = self.line_count().saturating_sub(1);
        let end = Pos::new(last, self.line_len(last));
        if let Some(mut view) = self.session_view_mut() {
            view.set_selections(Selections::single(Selection::new(Pos::new(0, 0), end)));
        }
    }

    /// Copies the primary selection's text onto the session's in-process
    /// clipboard (see [`Self::clipboard`]) and, when one is reachable,
    /// the real OS clipboard (see [`os_clipboard_write`]'s own doc) —
    /// independent of the active keymap: the same text a keymap-driven
    /// `Ctrl-C`/vim `y` would leave there, reachable with no key to
    /// synthesize. In vim's Visual modes this is the exact text the
    /// engine's own `y` would yank (see [`Self::selected_text`]), not
    /// [`Selection::range`]'s half-open span, which is one character
    /// short of a Visual-mode selection's inclusive `head`. Acts on the
    /// primary selection only — folding several selections' text into
    /// one clipboard entry the way VS Code's own `Ctrl+C` does is that
    /// keymap's own grammar, not this neutral path's. `false` (a no-op)
    /// if the primary selection is a bare cursor, so there is nothing
    /// selected to copy.
    pub fn copy(&mut self) -> bool {
        let Some((text, linewise)) = self.selected_text() else {
            return false;
        };
        self.copied_text = Some(set_clipboard_entry(&self.clipboard, text, linewise));
        true
    }

    /// [`Self::copy`]'s text, then deletes it as one undo step — VS
    /// Code's own `Ctrl+X`, reachable with no key to synthesize. `false`
    /// (a no-op) under the same condition as [`Self::copy`].
    pub fn cut(&mut self) -> bool {
        if self.refuse_if_read_only() {
            return false;
        }
        let Some((text, linewise)) = self.selected_text() else {
            return false;
        };
        let Some(view) = self.session_view() else {
            return false;
        };
        let doc_id = view.document();
        let ranges = self.visual_edit_ranges(&view);
        drop(view);
        let Some(start) = ranges.first().map(|r| r.start) else {
            return false;
        };
        let deleted = self
            .edit_doc(doc_id, |doc| {
                doc.begin_undo_group();
                let mut ok = true;
                for range in &ranges {
                    if doc.apply(Edit::delete(*range)).is_err() {
                        ok = false;
                        break;
                    }
                }
                doc.end_undo_group();
                ok
            })
            .unwrap_or(false);
        if !deleted {
            return false;
        }
        self.copied_text = Some(set_clipboard_entry(&self.clipboard, text, linewise));
        self.jump_to(start);
        self.scroll_to_cursor();
        true
    }

    /// Inserts the widget's clipboard text at the primary cursor — VS
    /// Code's own `Ctrl+V`, reachable with no key to synthesize, and the
    /// counterpart of [`Self::copy`]/[`Self::cut`]. Reads through
    /// [`clipboard_entry`], the same OS-aware lookup the keymap's own
    /// `"+p`/`"*p`/`Ctrl+V` use (see [`Self::clipboard`]'s own doc for
    /// why [`Self::clipboard`] itself stays the narrower in-process-only
    /// read), so this also pastes back whatever another application just
    /// put on the real clipboard. See [`Self::paste_into_primary`] for
    /// exactly where it lands. `false` (a no-op) if the clipboard is
    /// empty — nothing has been copied or cut yet, through this path, a
    /// keymap's own, or another application, in the session's lifetime.
    pub fn paste(&mut self) -> bool {
        let Some((text, linewise)) = clipboard_entry(&self.clipboard) else {
            return false;
        };
        self.paste_into_primary(&text, linewise)
    }

    /// `text` arriving from outside the process ([`UiEvent::ClipboardPaste`]
    /// — a terminal's bracketed paste, a native Ctrl-V/Cmd-V the runtime
    /// intercepted ahead of this widget, a GTK/macOS/Win paste menu item,
    /// or a host feeding [`EditorInput::paste`] directly) at the primary
    /// cursor, as one undo step, independent of the active keymap's own
    /// paste grammar — the same insert-over-the-selection shape
    /// [`Self::paste`] gives VS Code's `Ctrl+V`, but reached with no `"+`/
    /// `"*` register or keymap binding in the way, so it applies the same
    /// in vim's Insert and Normal modes too (the driver test
    /// `docs/PRIMITIVE_RULES.md`'s "ship a `tui_*` test" rule asks for).
    /// Char-wise, unless `text` is exactly what this editor itself last
    /// copied: then it keeps that copy's line-wise shape, so a VS Code
    /// whole-line `Ctrl+C` pasted back through the runtime's own Ctrl-V
    /// interception still lands as a whole line.
    fn paste_clipboard_text(&mut self, text: &str) -> bool {
        let linewise = own_shape(&self.clipboard, text).unwrap_or(false);
        self.paste_into_primary(text, linewise)
    }

    /// The shared body of [`Self::paste`]/[`Self::paste_clipboard_text`]:
    /// inserts `text` at the primary cursor, replacing the primary
    /// selection first if it isn't a bare cursor, as one undo step. The
    /// selection it replaces is computed the same way [`Self::cut`]'s
    /// deletion is, so pasting over a vim Visual-mode selection clears the
    /// whole thing, inclusive `head` and all, rather than leaving its last
    /// character behind. Over a vim Visual-line selection it replaces the
    /// selected lines' content in place, as vim's own `Vp` does: the
    /// pasted text takes their place as whole lines (`linewise`'s own
    /// trailing `\n` dropped, since the replaced lines' line break stays),
    /// so neither the line after the selection nor the one before it is
    /// joined onto the paste. At a bare cursor a `linewise` paste goes in as
    /// whole line(s) above the cursor's line, as VS Code's own paste of a
    /// whole-line copy does, landing the cursor at the first pasted line's
    /// start; over any other non-empty selection it replaces that selection
    /// in place, like a char-wise paste. `false` (a no-op) if `text` is
    /// empty.
    fn paste_into_primary(&mut self, text: &str, linewise: bool) -> bool {
        if text.is_empty() || self.refuse_if_read_only() {
            return false;
        }
        let Some(view) = self.session_view() else {
            return false;
        };
        let doc_id = view.document();
        let line_kind = visual_kind(&view) == Some(SelectionKind::Line);
        let (lo, hi) = ordered(*view.selections().primary());
        let mut ranges = self.visual_edit_ranges(&view);
        drop(view);
        let mut insert = text;
        if line_kind {
            ranges = vec![Range::new(
                Pos::new(lo.line, 0),
                Pos::new(hi.line, self.line_len(hi.line)),
            )];
            if linewise {
                insert = insert.strip_suffix('\n').unwrap_or(insert);
            }
        }
        let Some(mut start) = ranges.first().map(|r| r.start) else {
            return false;
        };
        let above = linewise && !line_kind && ranges.iter().all(|r| r.start == r.end);
        if above {
            start = Pos::new(start.line, 0);
        }
        let inserted = self
            .edit_doc(doc_id, |doc| {
                doc.begin_undo_group();
                let mut deleted = true;
                for range in &ranges {
                    if range.start != range.end && doc.apply(Edit::delete(*range)).is_err() {
                        deleted = false;
                        break;
                    }
                }
                let inserted = deleted
                    && (insert.is_empty() || doc.apply(Edit::insert(start, insert)).is_ok());
                doc.end_undo_group();
                inserted
            })
            .unwrap_or(false);
        if !inserted {
            return false;
        }
        self.jump_to(if line_kind || above {
            start
        } else {
            insert_end_pos(start, insert)
        });
        self.scroll_to_cursor();
        true
    }

    /// Replaces the half-open character range `start..end` — the same
    /// offset convention as [`Self::cursor_offset`] — with `text`, as one
    /// undo step, independent of the active keymap and of the current
    /// selection, and leaves the primary cursor just after the inserted
    /// text. For a completion popup's "accept" action: replace the typed
    /// prefix [`Self::word_at_cursor`] found with the chosen item's full
    /// text, without synthesizing one Backspace key event per prefix
    /// character and a separate [`Self::paste`].
    ///
    /// `start`/`end` are clamped to the document's length and swapped if
    /// `start > end`, rather than rejected: a caller's own tracked offset
    /// going stale by the time it calls this (the document changed
    /// underneath it) is a normal race for a completion popup to lose,
    /// not a host error worth a `Result`. `false` (a no-op) if the
    /// document is read-only, or the clamped range is already empty and
    /// `text` is too.
    pub fn replace_range(&mut self, start: usize, end: usize, text: &str) -> bool {
        if self.refuse_if_read_only() {
            return false;
        }
        let Some(doc_id) = self.session_view().map(|v| v.document()) else {
            return false;
        };
        let total = self.char_len();
        let (start, end) = {
            let start = start.min(total);
            let end = end.min(total);
            if start <= end {
                (start, end)
            } else {
                (end, start)
            }
        };
        if start == end && text.is_empty() {
            return false;
        }
        let start_pos = self.pos_from_offset(start);
        let end_pos = self.pos_from_offset(end);
        let changed = self
            .edit_doc(doc_id, |doc| {
                doc.begin_undo_group();
                let mut ok = start_pos == end_pos
                    || doc
                        .apply(Edit::delete(Range::new(start_pos, end_pos)))
                        .is_ok();
                ok = ok && (text.is_empty() || doc.apply(Edit::insert(start_pos, text)).is_ok());
                doc.end_undo_group();
                ok
            })
            .unwrap_or(false);
        if !changed {
            return false;
        }
        self.jump_to(insert_end_pos(start_pos, text));
        self.scroll_to_cursor();
        true
    }

    /// The identifier run (`char_class` `Word`: alphanumeric or `_`)
    /// immediately before the primary cursor, and the character offset —
    /// [`Self::cursor_offset`]'s own convention, suitable for
    /// [`Self::replace_range`]'s `start` — where it begins. `("", ` the
    /// cursor's own offset `)` when the cursor has no such character
    /// right before it (the line starts, or the previous character is
    /// whitespace/punctuation) — a completion popup's own cue that there
    /// is no prefix to replace, only a position to insert at.
    pub fn word_at_cursor(&self) -> (String, usize) {
        let Some(head) = self.session_view().map(|v| v.selections().primary().head) else {
            return (String::new(), 0);
        };
        let chars: Vec<char> = self.line_text(head.line).chars().collect();
        let col = head.col.min(chars.len());
        let mut start_col = col;
        while start_col > 0 && char_class(chars[start_col - 1]) == CharClass::Word {
            start_col -= 1;
        }
        let prefix: String = chars[start_col..col].iter().collect();
        let start_offset = self.cursor_offset() - prefix.chars().count();
        (prefix, start_offset)
    }

    /// The document's total character count, under [`Self::cursor_offset`]'s
    /// own convention (each line's own trailing newline counted as one
    /// character) — [`Self::replace_range`]'s own clamp bound.
    fn char_len(&self) -> usize {
        let last = self.line_count().saturating_sub(1);
        (0..last).map(|l| self.line_len(l) + 1).sum::<usize>() + self.line_len(last)
    }

    /// The inverse of [`Self::cursor_offset`]: the buffer position
    /// `offset` characters from the document's start, under that same
    /// convention. Clamps onto the document's last position when `offset`
    /// runs past [`Self::char_len`] — callers that already clamp against
    /// [`Self::char_len`] themselves ([`Self::replace_range`]) never
    /// exercise that clamp, but it keeps this total rather than partial.
    fn pos_from_offset(&self, offset: usize) -> Pos {
        let last = self.line_count().saturating_sub(1);
        let mut remaining = offset;
        for line in 0..=last {
            let len = self.line_len(line);
            if line == last || remaining <= len {
                return Pos::new(line, remaining.min(len));
            }
            remaining -= len + 1;
        }
        Pos::new(0, 0)
    }

    /// The primary selection's text, and whether it is vim's line-wise
    /// shape (for [`Self::copy`]/[`Self::cut`] to pass straight to
    /// [`Self::clipboard`]) — `None` if it's a bare
    /// cursor, so there's nothing to copy/cut.
    ///
    /// Outside vim's Visual modes this is exactly [`Selection::range`]'s
    /// half-open span. In Visual/Visual-line/Visual-block mode it instead
    /// matches what the vim engine's own `y` would put in a register
    /// (`quadraui_vim::visual`'s own doc: "`head` names the *last*
    /// selected character, not one past it"): Char includes the
    /// selection's inclusive `head`; Visual-line always returns every
    /// selected line in full, each ending in `\n` even when the selection
    /// stops mid-line or the last selected line is the buffer's own last
    /// (vim's linewise register convention, `:h linewise`); Visual-block
    /// returns each row's own inclusive-column slice, newline-joined —
    /// its characters, not a register shape a flat clipboard can carry
    /// back as a column on paste.
    ///
    /// Public so a host with no reachable OS clipboard of its own through
    /// this crate (every `quadraui-py`/`quadraui-node` build — see those
    /// crates' own `code_editor.rs`) can still implement a Copy/Cut menu
    /// item: read the text here, hand it to whatever real clipboard API
    /// that host has (`pyperclip`, Electron's `clipboard`, …), then call
    /// [`Self::copy`]/[`Self::cut`] for the matching in-session effect.
    pub fn selected_text(&self) -> Option<(String, bool)> {
        let view = self.session_view()?;
        let kind = visual_kind(&view);
        let (lo, hi) = ordered(*view.selections().primary());
        let ranges = self.visual_edit_ranges(&view);
        drop(view);
        if kind == Some(SelectionKind::Line) {
            let mut out = String::new();
            for line in lo.line..=hi.line {
                out.push_str(&self.line_text(line));
                out.push('\n');
            }
            return Some((out, true));
        }
        if ranges.iter().all(|r| r.start == r.end) && kind != Some(SelectionKind::Block) {
            return None;
        }
        let rows: Vec<String> = ranges.iter().map(|r| self.text_of_range(*r)).collect();
        Some((rows.join("\n"), false))
    }

    /// The buffer range(s) [`Self::cut`]/[`Self::paste`] edit for `view`'s
    /// current primary selection — [`Self::selected_text`]'s own
    /// per-[`SelectionKind`] span, minus the text, since an edit needs a
    /// [`Range`] rather than a copy of what it covers. Always at least one
    /// range; a Visual-block selection returns one per row, each on its
    /// own line, so deleting them in any order never moves another's
    /// `Pos`.
    fn visual_edit_ranges(&self, view: &SessionView) -> Vec<Range> {
        let sel = *view.selections().primary();
        let Some(kind) = visual_kind(view) else {
            return vec![sel.range()];
        };
        let (lo, hi) = ordered(sel);
        match kind {
            SelectionKind::Char => {
                let end_col = (hi.col + 1).min(self.line_len(hi.line));
                vec![Range::new(lo, Pos::new(hi.line, end_col))]
            }
            SelectionKind::Line => {
                let last = self.line_count().saturating_sub(1);
                let range = if hi.line < last {
                    Range::new(Pos::new(lo.line, 0), Pos::new(hi.line + 1, 0))
                } else if lo.line > 0 {
                    Range::new(
                        Pos::new(lo.line - 1, self.line_len(lo.line - 1)),
                        Pos::new(hi.line, self.line_len(hi.line)),
                    )
                } else {
                    Range::new(
                        Pos::new(lo.line, 0),
                        Pos::new(hi.line, self.line_len(hi.line)),
                    )
                };
                vec![range]
            }
            SelectionKind::Block => {
                let (lo_col, hi_col) = (lo.col.min(hi.col), lo.col.max(hi.col));
                (lo.line..=hi.line)
                    .map(|line| {
                        let len = self.line_len(line);
                        let start = lo_col.min(len);
                        let end = (hi_col + 1).min(len).max(start);
                        Range::new(Pos::new(line, start), Pos::new(line, end))
                    })
                    .collect()
            }
        }
    }

    /// The text a half-open [`Range`] spans, lines joined with `\n`.
    fn text_of_range(&self, range: Range) -> String {
        if range.start.line == range.end.line {
            let line = self.line_text(range.start.line);
            return line
                .chars()
                .skip(range.start.col)
                .take(range.end.col - range.start.col)
                .collect();
        }
        let mut out: String = self
            .line_text(range.start.line)
            .chars()
            .skip(range.start.col)
            .collect();
        for line in (range.start.line + 1)..range.end.line {
            out.push('\n');
            out.push_str(&self.line_text(line));
        }
        out.push('\n');
        out.extend(self.line_text(range.end.line).chars().take(range.end.col));
        out
    }

    /// Selects the next match of `pattern`, searching `forward` (or
    /// backward) from the primary cursor and wrapping around the
    /// document — a host's own find UI (a menu, toolbar, or a non-`View`
    /// embedding's own search box), independent of the active keymap: it
    /// works the same under `VsCodeKeymap`, which has no native `/`/`?`
    /// grammar of its own for [`Self::open_search`] to drive. Scrolls the
    /// match into view and remembers `pattern`/`forward` for
    /// [`Self::find_next`]/[`Self::find_prev`]. `false` (a no-op, leaving
    /// the selection where it was) for an empty or invalid `pattern`, or
    /// one matching nothing in the document.
    pub fn find(&mut self, pattern: &str, forward: bool) -> bool {
        self.last_find = Some((pattern.to_string(), forward));
        self.find_from_cursor(pattern, forward)
    }

    /// Repeats [`Self::find`]'s last search in the same direction —
    /// vim's own `n`, but for this widget's keymap-neutral find. `false`
    /// (a no-op) if [`Self::find`] has never run, or the pattern no
    /// longer matches anything.
    pub fn find_next(&mut self) -> bool {
        let Some((pattern, forward)) = self.last_find.clone() else {
            return false;
        };
        self.find_from_cursor(&pattern, forward)
    }

    /// Repeats [`Self::find`]'s last search in the opposite direction —
    /// vim's own `N` — without changing the direction
    /// [`Self::find_next`] repeats next. `false` under the same
    /// condition as [`Self::find_next`].
    pub fn find_prev(&mut self) -> bool {
        let Some((pattern, forward)) = self.last_find.clone() else {
            return false;
        };
        self.find_from_cursor(&pattern, !forward)
    }

    /// [`Self::find`]/[`Self::find_next`]/[`Self::find_prev`]'s shared
    /// body: selects the next match of `pattern` from the primary
    /// cursor through [`quadraui_editor::ex::search::find_match`] —
    /// keymap-neutral, column-level search built for exactly this host —
    /// then scrolls it into view.
    fn find_from_cursor(&mut self, pattern: &str, forward: bool) -> bool {
        let Some(view) = self.session_view() else {
            return false;
        };
        let doc_id = view.document();
        // The match's own start, not its end (`head`): searching again
        // from the end would let a backward search immediately re-select
        // the match it's already on (its start still sits strictly
        // before its own end), since `find_match` only excludes matches
        // starting at or after `from` going backward.
        let from = view.selections().primary().anchor;
        drop(view);
        let Some(doc) = self.doc(doc_id) else {
            return false;
        };
        let Some(start) = quadraui_editor::ex::search::find_match(&doc, from, pattern, forward)
        else {
            return false;
        };
        let Some(end) = match_end(&doc, start, pattern) else {
            return false;
        };
        drop(doc);
        if let Some(mut view) = self.session_view_mut() {
            view.set_selections(Selections::single(Selection::new(start, end)));
        }
        self.scroll_to_pos(start);
        true
    }

    /// Replaces the primary selection with `replacement`, as one undo
    /// step, independent of the active keymap — pair with [`Self::find`]
    /// to replace the match it just selected, VS Code's own "Replace"
    /// button. `false` (a no-op) if the primary selection is a bare
    /// cursor (nothing to replace) or the document is read-only.
    pub fn replace(&mut self, replacement: &str) -> bool {
        if self.refuse_if_read_only() {
            return false;
        }
        let Some(view) = self.session_view() else {
            return false;
        };
        let doc_id = view.document();
        let range = view.selections().primary().range();
        drop(view);
        if range.start == range.end {
            return false;
        }
        let end = insert_end_pos(range.start, replacement);
        let ok = self
            .edit_doc(doc_id, |doc| {
                doc.begin_undo_group();
                let ok = doc.apply(Edit::delete(range)).is_ok()
                    && (replacement.is_empty()
                        || doc.apply(Edit::insert(range.start, replacement)).is_ok());
                doc.end_undo_group();
                ok
            })
            .unwrap_or(false);
        if !ok {
            return false;
        }
        self.jump_to(end);
        self.scroll_to_cursor();
        true
    }

    /// Replaces every match of `pattern` in the document with
    /// `replacement`, as one undo step, independent of the active
    /// keymap — VS Code's own "Replace All". Returns the number of
    /// matches replaced (`0` for an empty/invalid `pattern`, no match,
    /// or a read-only document).
    pub fn replace_all(&mut self, pattern: &str, replacement: &str) -> usize {
        if pattern.is_empty() || self.refuse_if_read_only() {
            return 0;
        }
        let Some(doc_id) = self.session_view().map(|v| v.document()) else {
            return 0;
        };
        let Some(doc) = self.doc(doc_id) else {
            return 0;
        };
        let Ok(compiled) = quadraui_editor::ex::search::compile_search(pattern) else {
            return 0;
        };
        // Collected up front, in document order: once the edit loop
        // below starts deleting/inserting, later ranges would otherwise
        // shift out from under positions collected mid-loop.
        let mut matches = Vec::new();
        for line in 0..doc.line_count() {
            for (start_byte, end_byte) in
                quadraui_editor::ex::search::line_matches_compiled(&doc, line, &compiled)
            {
                let text = doc.line(line).unwrap_or_default();
                let text = text.trim_end_matches(['\n', '\r']);
                matches.push((
                    Pos::new(line, byte_to_char_col(text, start_byte)),
                    Pos::new(line, byte_to_char_col(text, end_byte)),
                ));
            }
        }
        drop(doc);
        if matches.is_empty() {
            return 0;
        }
        let count = matches.len();
        self.edit_doc(doc_id, |doc| {
            doc.begin_undo_group();
            // Applied back to front so an earlier match's position is
            // never shifted by a later one's own delete/insert.
            for (start, end) in matches.iter().rev() {
                if doc.apply(Edit::delete(Range::new(*start, *end))).is_ok()
                    && !replacement.is_empty()
                {
                    let _ = doc.apply(Edit::insert(*start, replacement));
                }
            }
            doc.end_undo_group();
        });
        count
    }

    /// Inserts `text` at the primary cursor as one undo step, replacing
    /// the primary selection first if it isn't a bare cursor — the same
    /// insert-over-the-selection shape [`Self::paste`] gives, but for
    /// text the host builds itself (a snippet, a generated id) rather
    /// than the clipboard, independent of the active keymap. `false` (a
    /// no-op) if `text` is empty or the document is read-only.
    pub fn insert_at_cursor(&mut self, text: &str) -> bool {
        self.paste_into_primary(text, false)
    }

    /// Scrolls just far enough to show `line`/`col` (0-indexed, clamped
    /// to the document's own end) without moving the cursor or
    /// selection — a host's own "reveal" action (a search-results list
    /// or diagnostics panel jumping to a hit it isn't selecting), distinct
    /// from [`Self::find`], which does move the selection.
    pub fn reveal(&mut self, line: usize, col: usize) {
        let line = line.min(self.line_count().saturating_sub(1));
        let col = col.min(self.line_len(line));
        self.scroll_to_pos(Pos::new(line, col));
    }

    /// Runs the command named `id` — the ids
    /// [`Self::apply_keymap_command`] already recognises (`keymap.toggle`/
    /// `keymap.set`/`keymap.query`) plus this widget's own keymap-neutral
    /// actions (`undo`, `redo`, `cut`, `copy`, `paste`, `select_all`,
    /// `find.next`, `find.prev`) — for a host's command palette or menu
    /// to bind directly, with no per-command glue of its own. `args` are
    /// passed straight through to [`Self::apply_keymap_command`] for a
    /// keymap command; every id handled directly here takes none.
    /// Returns whether the command changed anything, the same convention
    /// as the method it dispatches to; `false` for an id this widget
    /// doesn't recognise under either path.
    pub fn run_command(&mut self, id: &str, args: &[String]) -> bool {
        match id {
            "undo" => self.undo(),
            "redo" => self.redo(),
            "cut" => self.cut(),
            "copy" => self.copy(),
            "paste" => self.paste(),
            "select_all" => {
                self.select_all();
                true
            }
            "find.next" => self.find_next(),
            "find.prev" => self.find_prev(),
            _ => self.apply_keymap_command(id, args).is_some(),
        }
    }

    /// Routes one [`UiEvent`] for a host with no [`super::View`]/`FrameTree`
    /// of its own — an [`super::AppLogic`] host that paints
    /// [`Self::descriptor`] through [`crate::backend::Backend::draw_primitive`]
    /// directly instead of putting [`Self::node`] in a `Node` tree.
    /// `rect` is the rect the editor was last painted at, in cell
    /// rows/columns — the unit [`Self::descriptor`] itself takes, and
    /// `1.0`/`1.0` cell metrics, the same TUI already paints at. See
    /// [`Self::handle_ui_event_at`] for a pixel backend (GTK/macOS/Win),
    /// whose paint rect is in pixels instead. `focused` is whatever the
    /// host's own focus tracking says about this widget right now — both
    /// are what [`Self::node`]'s `on_leaf` closure derives from the
    /// runtime for a `View` host instead, the translation this method
    /// makes public for one with no `FrameTree` to derive it from. A
    /// pointer press, drag, double-click or wheel over `rect` resolves
    /// through the same [`crate::Editor`] primitive [`Self::node`]
    /// otherwise drives (see [`Self::translate_pointer`]), so clicking
    /// and scrolling work the same as a `View` host's own routing.
    /// Returns the same [`Effect`]s [`Self::update`] does.
    pub fn handle_ui_event(&mut self, event: &UiEvent, rect: Rect, focused: bool) -> Vec<Effect> {
        self.handle_ui_event_at(event, rect, focused, 1.0, 1.0)
    }

    /// [`Self::handle_ui_event`], for a pixel backend: converts `rect`
    /// from pixels into rows/columns with `cell_width`/`line_height`
    /// first — the same conversion [`Self::descriptor_at`] applies to
    /// build the descriptor `rect` was painted from (pass
    /// [`crate::backend::Backend::measure`]'s own metrics).
    pub fn handle_ui_event_at(
        &mut self,
        event: &UiEvent,
        rect: Rect,
        focused: bool,
        cell_width: f32,
        line_height: f32,
    ) -> Vec<Effect> {
        let synthetic;
        let event = match self.translate_pointer(event, rect, cell_width, line_height) {
            Some(editor_event) => {
                synthetic = UiEvent::Editor(self.id, editor_event);
                &synthetic
            }
            None => event,
        };
        let fold_col = self.gutter_cells().saturating_sub(1);
        let Some(kind) = input_for(self.id(), focused, event, fold_col) else {
            return Vec::new();
        };
        let rows = (rect.height / line_height.max(1.0)).floor().max(0.0) as usize;
        let cols = (rect.width / cell_width.max(1.0)).floor().max(0.0) as usize;
        self.update(EditorInput {
            kind,
            viewport: Some((rows, cols)),
        })
    }

    /// Translates `event` into the [`EditorInput`] [`Self::update`]
    /// applies, for a host whose own generic native-leaf pointer routing
    /// has already resolved a raw pointer/wheel gesture into
    /// [`UiEvent::Editor`] against this widget's own [`Self::id`] (so
    /// there is no hit-testing left to do, unlike
    /// [`Self::handle_ui_event_at`], which still has to translate a raw
    /// pointer [`UiEvent`] itself) — `quadraui-binding-core`'s
    /// `CodeEditorHandle::handle_event` is that host. Also recognises a
    /// `KeyPressed`/`CharTyped`/[`UiEvent::ClipboardPaste`] the same way
    /// [`Self::node`]'s own `on_leaf` closure would for a focused
    /// [`super::View`]/`FrameTree` host; `focused` is always `true` here
    /// since a caller with no `FrameTree` of its own has already decided
    /// whether to route `event` to this widget at all before calling
    /// this. `None` for an event this widget has nothing to do with.
    pub fn translate_input(&self, event: &UiEvent) -> Option<EditorInput> {
        let kind = input_for(self.id, true, event, self.gutter_cells().saturating_sub(1))?;
        Some(EditorInput {
            kind,
            viewport: None,
        })
    }

    /// `event` resolved through [`crate::Editor`]'s own
    /// [`Interactive::handle`], against the layout it would paint at
    /// `rect`/`cell_width`/`line_height` — the same resolution a
    /// [`super::View`]/`FrameTree` runtime performs before
    /// [`crate::UiEvent::Editor`] ever reaches [`input_for`]. `None` for
    /// an event that is not one of the four raw pointer/wheel
    /// [`UiEvent`]s the primitive turns into its own
    /// [`crate::primitives::editor::EditorEvent`] (left for
    /// [`Self::handle_ui_event_at`] to pass through unchanged — a key or
    /// paste, or a pointer gesture the primitive itself ignores), one
    /// outside `rect` with no drag of this widget's own in progress (the
    /// primitive's own [`crate::primitives::editor::EditorLayout::hit_test`]
    /// already resolves everywhere inside `rect` to
    /// [`EditorHit::Empty`], but a wheel gesture carries no such
    /// bounds-check of its own, so this method applies one), or one the
    /// primitive answers with [`crate::Handled::Ignored`]/`Consumed`.
    ///
    /// Tracks the drag/scrollbar gesture itself in
    /// [`Self::pointer_state`], the same state [`EventCx`]'s own
    /// per-widget store would keep for a `View` host — so a drag or
    /// scrollbar thumb still follows the pointer once it leaves `rect`,
    /// exactly as [`crate::interactive::EventHost::capture_pointer`]
    /// keeps routing it there for that host.
    ///
    /// [`EventCx`]: crate::interactive::EventCx
    fn translate_pointer(
        &mut self,
        event: &UiEvent,
        rect: Rect,
        cell_width: f32,
        line_height: f32,
    ) -> Option<EditorEvent> {
        let position = pointer_position(event)?;
        let dragging =
            self.pointer_state.drag_anchor.is_some() || self.pointer_state.scrollbar_drag.is_some();
        let follows_capture =
            dragging && matches!(event, UiEvent::MouseMoved { .. } | UiEvent::MouseUp { .. });
        if !rect.contains(position) && !follows_capture {
            return None;
        }
        let descriptor = self.descriptor_with_cell_metrics(rect, cell_width, line_height);
        let ctx = LayoutCtx::new(line_height, cell_width, false);
        let layout = Primitive::layout(&descriptor, &ctx, rect);
        let subs = Interactive::sub_regions(&descriptor, &layout);
        let routed = widget_host::routed_event(event, rect, &subs)?;
        let units = ctx.units();
        let driven = widget_host::drive(
            &descriptor,
            self.id,
            &mut self.pointer_state,
            &routed,
            &layout,
            units,
        );
        match driven.handled {
            crate::Handled::Event(editor_event) => Some(editor_event),
            _ => None,
        }
    }

    /// Sets the view's known viewport size directly — for a host that
    /// drives [`EditorInput`]s with no viewport of their own (e.g. a
    /// binding wrapping this widget outside [`EditorWidget::node`]'s own
    /// tree, whose `on_leaf` closure is what normally reports it) and
    /// still wants [`EditorWidget::update`]'s own scroll-to-cursor
    /// behaviour to track the real rendered size.
    pub fn set_viewport_size(&mut self, rows: usize, cols: usize) {
        let cols = cols.saturating_sub(self.gutter_cells());
        if let Some(mut view) = self.session_view_mut() {
            view.set_viewport_size(rows.max(1), cols.max(1));
        }
    }

    fn line_count(&self) -> usize {
        self.session_view()
            .and_then(|v| self.doc(v.document()))
            .map_or(1, |d| d.line_count().max(1))
    }

    fn line_len(&self, line: usize) -> usize {
        self.session_view()
            .and_then(|v| self.doc(v.document()))
            .and_then(|d| {
                d.line(line)
                    .map(|l| l.trim_end_matches('\n').chars().count())
            })
            .unwrap_or(0)
    }

    fn place_cursor(&mut self, line: usize, col: usize, extend: bool) {
        let line = line.min(self.line_count() - 1);
        let pos = Pos::new(line, col.min(self.line_len(line)));
        let Some(mut view) = self.session_view_mut() else {
            return;
        };
        let anchor = if extend {
            view.selections().primary().anchor
        } else {
            pos
        };
        view.set_selections(Selections::single(Selection::new(anchor, pos)));
    }

    /// A line's text, with no trailing newline.
    fn line_text(&self, line: usize) -> String {
        self.session_view()
            .and_then(|v| self.doc(v.document()))
            .and_then(|d| {
                d.line(line)
                    .map(|l| l.trim_end_matches(['\n', '\r']).to_string())
            })
            .unwrap_or_default()
    }

    /// A double-click's selection: the run of word, whitespace or
    /// punctuation characters at `line`/`col`. `extend` (Shift held) keeps
    /// the current anchor and grows to whichever edge of that run is
    /// farther from it; otherwise the run itself becomes the selection.
    fn select_word(&mut self, line: usize, col: usize, extend: bool) {
        let line = line.min(self.line_count() - 1);
        let text = self.line_text(line);
        let (start, end) = word_bounds(&text, col);
        let Some(mut view) = self.session_view_mut() else {
            return;
        };
        let word_start = Pos::new(line, start);
        let word_end = Pos::new(line, end);
        let (anchor, head) = if extend {
            let anchor = view.selections().primary().anchor;
            let head = if word_end > anchor {
                word_end
            } else {
                word_start
            };
            (anchor, head)
        } else {
            (word_start, word_end)
        };
        view.set_selections(Selections::single(Selection::new(anchor, head)));
    }

    fn scroll_by(&mut self, lines: isize) {
        // `scroll_top` indexes the wrap/fold row plan, which has more
        // rows than buffer lines once wrap is on, so the clamp has to
        // use the plan's own length or the last wrapped rows are
        // unreachable by wheel/scrollbar. Scoped so the shared `view`/
        // `doc` borrows below end before `session_view_mut` needs the
        // session exclusively.
        let last = {
            let Some(view) = self.session_view() else {
                return;
            };
            match self.doc(view.document()) {
                Some(doc) => view.visible_row_count(&doc).saturating_sub(1),
                None => self.line_count().saturating_sub(1),
            }
        };
        if let Some(mut view) = self.session_view_mut() {
            let top = view.scroll_top().saturating_add_signed(lines).min(last);
            let left = view.scroll_left();
            view.set_scroll(top, left);
        }
    }

    /// The gutter fold marker `line` carries right now, by
    /// [`quadraui_editor::view::View::fold_marker_at`] — `None` means
    /// `line` isn't foldable at all, the same question [`Self::update`]'s
    /// `ToggleFold` arm gates on before it calls [`Self::toggle_fold_at`],
    /// so a click on the gutter's spare column next to a line that shows
    /// no marker falls through to placing the cursor instead of resolving
    /// through [`quadraui_editor::view::View::toggle_fold`]'s own
    /// enclosing-fold search, which (unlike the marker) also matches a
    /// fold's body lines.
    fn fold_marker_at(&self, line: usize) -> Option<bool> {
        let view = self.session_view()?;
        let doc = self.doc(view.document())?;
        view.fold_marker_at(&doc, line)
    }

    /// Toggles the fold headed at buffer `line`, like vim's `za` — the
    /// gutter marker's own click target. Reached through
    /// [`quadraui_editor::Editor::toggle_fold`] rather than
    /// [`Self::session_view_mut`]/[`Self::doc`] separately: both borrow
    /// the same `self.session` `RefCell`, so holding a view and its
    /// document at once (what [`quadraui_editor::view::View::toggle_fold`]
    /// itself needs) has to go through one call that holds the session
    /// exclusively and reads both of its fields directly.
    fn toggle_fold_at(&mut self, line: usize) {
        let view = self.view;
        self.session_mut().toggle_fold(view, line);
    }

    /// Scrolls just far enough to show the primary cursor.
    fn scroll_to_cursor(&mut self) {
        let Some(head) = self.session_view().map(|v| v.selections().primary().head) else {
            return;
        };
        self.scroll_to_pos(head);
    }

    /// Scrolls just far enough to show `pos`, without moving the cursor
    /// or selection — [`Self::scroll_to_cursor`]'s own body, generalised
    /// for [`Self::reveal`] to call against a position that isn't
    /// necessarily where the primary cursor sits.
    fn scroll_to_pos(&mut self, pos: Pos) {
        // `scroll_top` is an index into the wrap/fold row plan, not a
        // buffer line, so `pos` has to be resolved through the same plan
        // `descriptor`/`View::hit_test` use before comparing it against
        // `scroll_top` — otherwise a wrapped line above it pushes its
        // visual row past the buffer-line count `ensure_visible` expects
        // and the view stops following it. The shared `view`/`doc`
        // borrows this needs are scoped to end before `session_view_mut`
        // takes the session exclusively below.
        let (top, left) = {
            let Some(view) = self.session_view() else {
                return;
            };
            let Some(doc) = self.doc(view.document()) else {
                return;
            };
            let (rows, cols) = view.viewport_size();
            let pos_row = view.row_index_for_pos(&doc, pos);
            let wrap = view.wrap();
            let scroll_top = view.scroll_top();
            let scroll_left = view.scroll_left();

            let top = ensure_visible(scroll_top, rows, pos_row);
            // A wrapped row already fits the viewport's width, so there
            // is nothing to scroll horizontally while wrap is on.
            let left = if wrap {
                0
            } else {
                ensure_visible(scroll_left, cols, pos.col)
            };
            (top, left)
        };
        if let Some(mut view) = self.session_view_mut() {
            view.set_scroll(top, left);
        }
    }

    /// The [`crate::Editor`] descriptor for the current state, at `rect`
    /// in character rows/columns — the same unit the TUI backend paints
    /// in, and the unit [`Self::set_viewport_size`] takes. Pixel
    /// backends (GTK, macOS, Win), where [`Editor::rect`] is pixel-space,
    /// must call [`Self::descriptor_at`] instead, which converts a pixel
    /// rect to rows/columns before building the row plan; calling this
    /// method with a pixel rect wraps hundreds of columns too wide.
    ///
    /// `rect` is the row plan's own wrap width/height when it carries a
    /// real size (both dimensions positive), not just the field this
    /// descriptor's `rect` ends up at: the view's own
    /// [`quadraui_editor::View::viewport_size`] only updates when a host
    /// round-trips a rendered size back through [`Self::update`]/
    /// [`Self::set_viewport_size`], which lags one frame behind on the
    /// very first frame (still at its `80`-column default) and the frame
    /// right after a resize (still at the pre-resize size). A `rect` of
    /// `Rect::default()` — [`Self::node`]'s own call, which has no size
    /// to give yet — falls back to the view's last-reported size exactly
    /// as before.
    pub fn descriptor(&self, rect: Rect) -> Editor {
        self.descriptor_with_cell_metrics(rect, 1.0, 1.0)
    }

    /// The [`crate::Editor`] descriptor for the current state, at the
    /// pixel-space rect `rect`, converting it to rows/columns with
    /// `cell_width`/`line_height` before building the row plan — the
    /// same `rect / cell_width`/`rect / line_height` conversion the
    /// runtime applies when it reports `EditorInput::viewport` through
    /// the usual [`Self::node`]/[`Self::update`] round trip. A GTK/macOS/
    /// Win host that already knows the pixel bounds it is about to paint
    /// at (the first frame, or the one right after a resize, before that
    /// round trip reports the new size back) calls this instead of
    /// [`Self::descriptor`] to avoid wrapping one frame late at the
    /// view's stale or default width. TUI, where a cell already is the
    /// unit [`Self::descriptor`] takes, has no need for this.
    pub fn descriptor_at(&self, rect: Rect, cell_width: f32, line_height: f32) -> Editor {
        self.descriptor_with_cell_metrics(rect, cell_width, line_height)
    }

    fn descriptor_with_cell_metrics(
        &self,
        rect: Rect,
        cell_width: f32,
        line_height: f32,
    ) -> Editor {
        let mut editor = Editor::new(self.id, rect);
        let Some((view_rows, view_cols)) = self.session_view().map(|v| v.viewport_size()) else {
            return editor;
        };
        let has_bounds = rect.width > 0.0 && rect.height > 0.0;
        let rows = if has_bounds {
            ((rect.height / line_height.max(1.0)).floor() as usize).max(1)
        } else {
            view_rows
        };
        let cols = if has_bounds {
            ((rect.width / cell_width.max(1.0)).floor() as usize)
                .saturating_sub(self.gutter_cells())
                .max(1)
        } else {
            view_cols
        };
        // The row plan this view's wrap/fold state resolves to — one
        // entry per wrap segment of a visible line, or one entry
        // standing in for a whole closed fold. With wrap off it's one
        // row per buffer line, so `top`/`total_lines` below carry the
        // same meaning they always did; with wrap on, [`CellSurface`]
        // consumers get one [`EditorLine`] per visual row instead of
        // silently losing every line past the first wrapped one.
        //
        // Wraps at `cols` — `rect`'s own width when given one, not
        // necessarily `view`'s last-reported [`View::viewport_size`] —
        // see this method's own doc comment. `View::visible_rows` reads
        // its wrap width from the view's own viewport size, so a `cols`
        // that differs is set on the view only for the duration of the
        // plan's build and restored right after; the view's reported
        // size is unchanged once this method returns.
        let resized = cols != view_cols;
        if resized {
            if let Some(mut view) = self.session_view_mut() {
                view.set_viewport_size(view_rows, cols);
            }
        }
        // Built, and every selection head resolved to its row, while
        // `cols` (not necessarily the view's own last-reported width —
        // see this method's own doc comment) is applied: a wrap segment
        // boundary [`View::row_index_for_pos`] reads below depends on
        // that width, so it has to agree with the window
        // [`View::visible_rows_window`] builds here, not the view's
        // normal, possibly-stale one restored right after. Only the
        // window a frame actually paints is built and cloned — never
        // every row `scroll_top` could index into, the way a full
        // `View::visible_rows` would for a 100,000-line document.
        let frame = self.session_view().and_then(|view| {
            let doc = self.doc(view.document())?;
            let total_rows = view.visible_row_count(&doc).max(1);
            let top = view.scroll_top().min(total_rows - 1);
            // `rows` floors at `MIN_ROWS`: a tall first frame with no
            // reported size yet (and no `rect` to fall back to either)
            // still gets a full page instead of clipping to nothing.
            let end = total_rows.min(top + rows.max(MIN_ROWS));
            let rows_plan = view.visible_rows_window(&doc, top, end - top);
            let head_rows: Vec<usize> = view
                .selections()
                .iter()
                .map(|sel| view.row_index_for_pos(&doc, sel.head))
                .collect();
            Some((total_rows, top, end, rows_plan, head_rows))
        });
        if resized {
            if let Some(mut view) = self.session_view_mut() {
                view.set_viewport_size(view_rows, view_cols);
            }
        }
        let Some((total_rows, top, end, rows_plan, head_rows)) = frame else {
            return editor;
        };
        let Some(view) = self.session_view() else {
            return editor;
        };
        let Some(doc) = self.doc(view.document()) else {
            return editor;
        };
        let primary = *view.selections().primary();
        let digits = self.gutter_cells().saturating_sub(1);
        // The open search prompt's own in-progress text, or the last
        // submitted search once it's closed — what every visible line's
        // `spans` highlights alongside `self.highlighter`'s/the attached
        // `Syntax`'s own, below.
        // Compiled once for the whole visible range, not once per visible
        // line: `quadraui_editor::line_matches` recompiles its regex on
        // every call, which would make `'hlsearch'` highlighting cost
        // `O(visible lines)` *compiles* per frame instead of one.
        let compiled_search = self
            .highlight_pattern()
            .and_then(|pattern| quadraui_editor::compile_search(&pattern).ok());
        // Computed once for the visible window, not per line (calling it
        // from inside the `map` below would make building this descriptor
        // quadratic in line count), and over just that window's own byte
        // range rather than the whole document — `Syntax::line_highlights`
        // re-extracts captures over the whole document's text on every
        // call, which is exactly the whole-file cost
        // `Syntax::visible_line_highlights` exists to avoid. `None` when
        // there's no attached `Syntax` (or the `syntax` feature is off), or
        // an explicit `with_highlighter` overrides it.
        let syntax_lines = self.syntax_lines(&doc, &rows_plan);
        // Asked once for the whole visible window, not per row: the batch
        // reads each buffer line at most once, where a per-row query
        // re-reads the line below every row for its indent check.
        let fold_markers = if self.line_numbers {
            let lines: Vec<usize> = rows_plan.iter().map(|row| row.line).collect();
            view.fold_markers(&doc, &lines)
        } else {
            vec![None; rows_plan.len()]
        };
        editor.lines = rows_plan
            .iter()
            .zip(fold_markers)
            .map(|(row, fold_marker)| {
                self.editor_line_for_row(
                    fold_marker,
                    &doc,
                    row,
                    digits,
                    primary.head.line,
                    &compiled_search,
                    &syntax_lines,
                )
            })
            .collect();
        editor.total_lines = total_rows;
        editor.scroll_top = top;
        // A wrapped line has nothing to scroll horizontally — every
        // visual row already fits the viewport's own width.
        editor.scroll_left = if view.wrap() { 0 } else { view.scroll_left() };
        // `Document::max_line_chars` caches this across frames: an
        // unedited frame (a pure cursor move, a scroll) reads the cached
        // value instead of re-scanning every line, the same way
        // `self.line_len` already does for one line at a time.
        editor.max_col = if view.wrap() { 0 } else { doc.max_line_chars() };
        editor.gutter_char_width = self.gutter_cells();
        editor.is_active = true;
        editor.cursorline = true;
        // Gates the gutter's git column — the rasteriser only tints the
        // line-number digit with a gutter sign's own colour when this is
        // set (`paint_gutter_row`'s own doc), the same way `line_numbers`
        // being off already gates the whole gutter through
        // `gutter_char_width`.
        editor.has_git_diff = !self.decorations.gutter_signs.is_empty();
        // Worst diagnostic severity per buffer line, over every
        // diagnostic this widget holds — not just the visible
        // window's own `editor.lines`, matching the gutter glyph's own
        // whole-buffer scrollbar-adjacent convention (a line scrolled
        // off-screen can still show a diagnostic once scrolled back
        // into view with no extra frame to recompute it in).
        editor.diagnostic_gutter = self.diagnostic_gutter_map();
        // The bracket pair under the primary cursor, mapped onto
        // whichever visible row(s) its own buffer line(s) landed on —
        // dropped outright once either side scrolls off-screen, same as
        // `on_screen` above already does for a selection head.
        editor.bracket_match_positions =
            bracket_match_positions(&editor.lines, bracket_match::find_match(&doc, primary.head));

        let visual = visual_kind(&view);
        // vim's own cursor shape per mode: a bar in Insert, an underline
        // mid-Replace (`R`'s own convention — it's about to overwrite
        // the character under it, not push text in before it), a block
        // everywhere else (Normal, Visual, …); VS Code keys show no
        // mode distinction at all, always a bar.
        let cursor_shape = if view.keymap_name() == "vim" {
            match view.mode_label() {
                "Insert" => CursorShape::Bar,
                "Replace" => CursorShape::Underline,
                _ => CursorShape::Block,
            }
        } else {
            CursorShape::Bar
        };
        // Places a selection head already resolved to its row (`idx`,
        // one of `head_rows`, computed above at this frame's own wrap
        // width) and its own buffer column on screen, in the window
        // `rows_plan` actually holds — `None` once `idx` falls outside
        // `[top, end)`, the same "not on screen" case
        // `quadraui_editor::view::row_index_for` over a full plan would
        // have left for the caller to filter by range.
        let on_screen = |idx: usize, col: usize| {
            if idx < top || idx >= end {
                return None;
            }
            let row = rows_plan.get(idx - top)?;
            Some(CursorPos {
                view_line: idx - top,
                col: col.saturating_sub(row.seg_start),
            })
        };
        editor.cursor = on_screen(
            head_rows[view.selections().primary_index()],
            primary.head.col,
        )
        .map(|pos| EditorCursor {
            pos,
            shape: cursor_shape,
        });
        editor.selection = selection_of(&primary, visual, |l| self.line_len(l));
        let primary_index = view.selections().primary_index();
        for (i, sel) in view.selections().iter().enumerate() {
            if i == primary_index {
                continue;
            }
            editor
                .extra_cursors
                .extend(on_screen(head_rows[i], sel.head.col));
            editor
                .extra_selections
                .extend(selection_of(sel, visual, |l| self.line_len(l)));
        }
        editor
    }

    /// Builds one [`EditorLine`] for `row` of `doc`'s wrap/fold row plan:
    /// a fold header shows its whole line standing in for the hidden
    /// body below it, and a wrap segment shows just its own slice of the
    /// buffer line's text, with the highlighter/syntax/search spans
    /// computed over the full line clipped and shifted onto it.
    /// `fold_marker` is `row.line`'s entry from
    /// [`quadraui_editor::view::View::fold_markers`], which the caller
    /// resolves for the whole visible window at once.
    #[allow(clippy::too_many_arguments)]
    fn editor_line_for_row(
        &self,
        fold_marker: Option<bool>,
        doc: &Document,
        row: &quadraui_editor::view::VisualRow,
        digits: usize,
        current_line: usize,
        compiled_search: &Option<quadraui_editor::CompiledSearch>,
        syntax_lines: &Option<(usize, Vec<Vec<EditorStyledSpan>>)>,
    ) -> EditorLine {
        let raw = doc.line(row.line).unwrap_or_default();
        let text = raw.trim_end_matches('\n');
        // `TextBuffer::line_len` reads the rope's own per-line char count
        // in O(log line count) rather than decoding `text` to count it —
        // the one pass over a multi-megabyte line this method can't
        // avoid (`doc.line` above, to actually have its bytes) doesn't
        // need a second, redundant one just to size it.
        let char_count = doc.buffer().line_len(row.line);
        let seg_start = row.seg_start.min(char_count);
        let seg_end = row.seg_end.clamp(seg_start, char_count);
        let is_wrap_continuation = !row.is_fold_header && seg_start > 0;

        let full_spans = {
            let mut spans = self
                .highlighter
                .as_ref()
                .map_or_else(Vec::new, |h| h(row.line, text));
            if let Some(line_spans) = syntax_lines
                .as_ref()
                .and_then(|(first_line, lines)| lines.get(row.line.checked_sub(*first_line)?))
            {
                spans.extend(line_spans.iter().cloned());
            }
            if let Some(compiled) = compiled_search {
                spans.extend(cmdline::match_spans(
                    quadraui_editor::line_matches_compiled(doc, row.line, compiled),
                ));
            }
            spans
        };

        let (segment_text, spans) = if seg_start == 0 && seg_end == char_count {
            (text.to_string(), full_spans)
        } else {
            let char_bytes = char_byte_offsets(text);
            let start_byte = char_bytes[seg_start];
            let end_byte = char_bytes[seg_end];
            let segment_text = text[start_byte..end_byte].to_string();
            let spans = full_spans
                .into_iter()
                .filter_map(|span| {
                    let start = span.start_byte.max(start_byte);
                    let end = span.end_byte.min(end_byte);
                    (start < end).then_some(EditorStyledSpan {
                        start_byte: start - start_byte,
                        end_byte: end - start_byte,
                        style: span.style,
                    })
                })
                .collect();
            (segment_text, spans)
        };

        let mut line = EditorLine {
            raw_text: segment_text,
            // No trailing space on a plain row: the pixel painter
            // right-aligns this inside `gutter_char_width` and keeps its
            // own one-column gap (`Editor::gutter_text` doc,
            // `paint_pixels::paint_gutter_row`). A foldable row spends
            // that same spare column on its fold marker instead of
            // leaving it blank — `'+'` for a closed header, `'-'` for one
            // that's open but foldable — one column over from where a
            // vim-style gutter usually puts it, since this gutter's spare
            // column already sits at the line-number's own far end rather
            // than in front of it.
            gutter_text: if self.line_numbers && !is_wrap_continuation {
                let digits = format!("{:>digits$}", row.line + 1);
                match fold_marker {
                    Some(true) => format!("{digits}+"),
                    Some(false) => format!("{digits}-"),
                    None => digits,
                }
            } else {
                String::new()
            },
            spans,
            line_idx: row.line,
            is_current_line: row.line == current_line,
            is_fold_header: row.is_fold_header,
            folded_line_count: row.folded_line_count,
            git_diff: None,
            diff_status: None,
            diagnostics: Vec::new(),
            spell_errors: Vec::new(),
            is_breakpoint: false,
            is_conditional_bp: false,
            is_dap_current: false,
            is_wrap_continuation,
            segment_col_offset: seg_start,
            annotation: None,
            annotation_runs: Vec::new(),
            ghost_suffix: None,
            is_ghost_continuation: false,
            indent_guides: Vec::new(),
            colorcolumns: Vec::new(),
        };
        // Every decoration layer's columns are against the buffer line's
        // own full text, same as `full_spans` above — a wrap segment's
        // own `raw_text` is a shorter slice of it, so a decoration whose
        // range reaches past this segment would land on a column that
        // doesn't exist in `line.raw_text`. Showing decorations only on
        // the unwrapped (or first, whole) segment avoids that rather than
        // re-deriving which segment each one's range actually falls in.
        if seg_start == 0 && seg_end == char_count {
            self.decorate_line(&mut line, text);
        }
        line
    }

    /// Worst diagnostic severity per buffer line, over every entry in
    /// [`Self::decorations`]'s own diagnostic layer — [`crate::Editor::diagnostic_gutter`]'s
    /// own shape. [`DiagnosticSeverity`]'s `Ord` numbers `Error` lowest
    /// (LSP's own 1–4 scale), so a line touched by several diagnostics
    /// keeps the worst with a plain `min`.
    fn diagnostic_gutter_map(&self) -> std::collections::HashMap<usize, DiagnosticSeverity> {
        let mut map = std::collections::HashMap::new();
        for (_, range, diag) in self.decorations.diagnostics.iter() {
            let sev = diagnostic_severity(diag.severity);
            for line_idx in range.start.line..=range.end.line {
                map.entry(line_idx)
                    .and_modify(|cur: &mut DiagnosticSeverity| *cur = (*cur).min(sev))
                    .or_insert(sev);
            }
        }
        map
    }

    /// Paints every [`Self::decorations`] layer that touches buffer line
    /// `line.line_idx` onto `line`'s own fields — diagnostics, spell
    /// errors, a gutter sign, blame, ghost text, indent guides and the
    /// semantic-token/search-match spans [`Decorations`]'s own module doc
    /// documents the z-order for (appended after whatever `line.spans`
    /// already carries, so a later one — already true of
    /// [`EditorWidget::editor_line_for_row`]'s own syntax/search spans —
    /// wins on any column both cover). `text` is the buffer line's own
    /// full, untruncated text (not `line.raw_text`, which may already be
    /// a shorter wrap segment — see the only caller).
    fn decorate_line(&self, line: &mut EditorLine, text: &str) {
        let line_idx = line.line_idx;
        let char_len = text.chars().count();
        line.diagnostics = self
            .decorations
            .diagnostics
            .on_line(line_idx)
            .map(|(_, start, end, d)| DiagnosticMark {
                start_col: start,
                end_col: end.unwrap_or(char_len),
                severity: diagnostic_severity(d.severity),
                message: d.message.clone(),
            })
            .collect();
        line.spell_errors = self
            .decorations
            .spell_errors
            .on_line(line_idx)
            .map(|(_, start, end, ())| SpellMark {
                start_col: start,
                end_col: end.unwrap_or(char_len),
            })
            .collect();
        if let Some((_, _, sign)) = self
            .decorations
            .gutter_signs
            .iter()
            .find(|(_, range, _)| range.start.line == line_idx)
        {
            line.git_diff = Some(git_line_status(sign.status));
        }
        if let Some((_, _, blame)) = self
            .decorations
            .blame
            .iter()
            .find(|(_, range, _)| range.start.line == line_idx)
        {
            line.annotation_runs = vec![AnnotationRun {
                text: blame.clone(),
                fg: None,
            }];
        }
        if let Some((_, _, ghost)) = self
            .decorations
            .ghost_text
            .iter()
            .find(|(_, range, _)| range.start.line == line_idx)
        {
            line.ghost_suffix = Some(ghost.clone());
        }
        if self.indent_width > 0 {
            line.indent_guides = indent_guides::for_line(text, self.indent_width);
        }
        let byte_offsets = char_byte_offsets(text);
        let col_to_byte = |col: usize| byte_offsets.get(col).copied().unwrap_or(text.len());
        for (_, start, end, token) in self.decorations.semantic_tokens.on_line(line_idx) {
            let (start_byte, end_byte) = (col_to_byte(start), col_to_byte(end.unwrap_or(char_len)));
            if start_byte < end_byte {
                line.spans.push(EditorStyledSpan {
                    start_byte,
                    end_byte,
                    style: decoration_style(token.style),
                });
            }
        }
        let search_ranges: Vec<(usize, usize)> = self
            .decorations
            .search_matches
            .on_line(line_idx)
            .filter_map(|(_, start, end, ())| {
                let (s, e) = (col_to_byte(start), col_to_byte(end.unwrap_or(char_len)));
                (s < e).then_some((s, e))
            })
            .collect();
        line.spans.extend(cmdline::match_spans(search_ranges));
    }
}

/// `text`'s char boundaries as byte offsets, one entry per char plus a
/// final entry for `text.len()` — so char index `i` (up to and including
/// `text.chars().count()`) maps to byte offset `offsets[i]` in O(1),
/// letting a wrap segment's `[seg_start, seg_end)` char range slice
/// `text` and translate byte-offset spans onto it without re-scanning.
fn char_byte_offsets(text: &str) -> Vec<usize> {
    let mut offsets: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    offsets.push(text.len());
    offsets
}

/// `pair`'s `(open, close)` buffer positions converted to the
/// `(view_line, col)` pairs [`crate::Editor::bracket_match_positions`]
/// wants, against the currently visible `lines` — [`crate::Editor`]'s own
/// "up to 2 entries" convention, so a pair whose buffer line has scrolled
/// off-screen is silently dropped rather than carried as a position with
/// nothing on-screen to paint it at.
fn bracket_match_positions(lines: &[EditorLine], pair: Option<(Pos, Pos)>) -> Vec<(usize, usize)> {
    let Some((open, close)) = pair else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (view_line, line) in lines.iter().enumerate() {
        if line.line_idx == open.line {
            out.push((view_line, open.col));
        }
        if line.line_idx == close.line {
            out.push((view_line, close.col));
        }
    }
    out
}

/// The most edits [`EditorWidget::take_last_edits`] keeps un-drained, so
/// a host that never reads them doesn't grow the buffer for the widget's
/// whole lifetime.
const MAX_PENDING_EDITS: usize = 4096;

/// This crate's own [`DiagnosticSeverity`], for `quadraui_editor`'s —
/// the boundary [`EditorWidget::decorate_line`] converts through, since
/// `quadraui_editor::decorations` carries no dependency on this crate's
/// widget-primitive types (see that module's own doc).
fn diagnostic_severity(sev: EdDiagnosticSeverity) -> DiagnosticSeverity {
    match sev {
        EdDiagnosticSeverity::Error => DiagnosticSeverity::Error,
        EdDiagnosticSeverity::Warning => DiagnosticSeverity::Warning,
        EdDiagnosticSeverity::Information => DiagnosticSeverity::Information,
        EdDiagnosticSeverity::Hint => DiagnosticSeverity::Hint,
    }
}

/// This crate's own [`GitLineStatus`], for `quadraui_editor`'s — see
/// [`diagnostic_severity`].
fn git_line_status(status: EdGitLineStatus) -> GitLineStatus {
    match status {
        EdGitLineStatus::Added => GitLineStatus::Added,
        EdGitLineStatus::Modified => GitLineStatus::Modified,
        EdGitLineStatus::Deleted => GitLineStatus::Deleted,
    }
}

/// This crate's own [`Style`], for `quadraui_editor`'s
/// [`DecorationStyle`] — see [`diagnostic_severity`].
fn decoration_style(s: DecorationStyle) -> Style {
    let (r, g, b, a) = s.fg;
    Style {
        fg: crate::types::Color::rgba(r, g, b, a),
        bg: s
            .bg
            .map(|(r, g, b, a)| crate::types::Color::rgba(r, g, b, a)),
        bold: s.bold,
        italic: s.italic,
        font_scale: s.font_scale,
    }
}

/// Maps a [`quadraui_syntax::Syntax`] highlight scope — the query's
/// capture name (`"keyword"`, `"string"`, `"function.call"`, …; see
/// `quadraui_syntax::SyntaxLanguage::query_source`) — to a colour on
/// `theme`.
///
/// `quadraui::Theme` carries no per-token syntax field of its own (see
/// [`Theme::from_vscode_json`]'s own doc for why: those stay app-side),
/// so each scope picks the closest-fitting *generic* field rather than a
/// literal colour — this is the "theme path" [`EditorWidget::with_language`]
/// promises instead of [`EditorWidget::with_highlighter`]'s free-form
/// per-span colour. Only the segment before a `.` matters (`"keyword.control"`
/// -> `"keyword"`, `"function.call"` -> `"function"`): the query's finer
/// sub-captures have no finer-grained `Theme` field to tell them apart
/// from their base category. An unrecognised base falls back to
/// `theme.foreground`, same as plain text.
#[cfg(feature = "syntax")]
fn syntax_scope_color(scope: &str, theme: &Theme) -> crate::types::Color {
    match scope.split('.').next().unwrap_or(scope) {
        "keyword" => theme.accent_fg,
        "string" | "regex" => theme.match_fg,
        "comment" => theme.muted_fg,
        "number" | "boolean" | "constant" => theme.warning_fg,
        "type" => theme.link_fg,
        "function" | "macro" | "method" => theme.header_fg,
        "attribute" | "lifetime" | "module" => theme.accent_fg,
        "operator" | "punctuation" | "escape" => theme.muted_fg,
        _ => theme.foreground,
    }
}

/// `event`'s pointer position, for one of the four raw mouse
/// [`UiEvent`]s [`EditorWidget::translate_pointer`] resolves — `None`
/// for every other event, including the already-resolved
/// [`UiEvent::Editor`] a `View` host's own `FrameTree` reports.
fn pointer_position(event: &UiEvent) -> Option<crate::event::Point> {
    match event {
        UiEvent::MouseDown { position, .. }
        | UiEvent::MouseUp { position, .. }
        | UiEvent::MouseMoved { position, .. }
        | UiEvent::DoubleClick { position, .. }
        | UiEvent::Scroll { position, .. } => Some(*position),
        _ => None,
    }
}

/// The input `event` is for the editor `id`, if any. `fold_col` is the
/// gutter column [`EditorWidget::gutter_cells`] reserves for the fold
/// marker ([`EditorWidget::editor_line_for_row`]'s own doc) — a left
/// click there reports [`InputKind::ToggleFold`] rather than
/// [`InputKind::Place`], whether or not the clicked row actually shows a
/// marker: this function has no view or document to check against, so
/// [`EditorWidget::update`] is where that distinction (and the fall back
/// to placing the cursor) is made.
fn input_for(id: WidgetId, focused: bool, event: &UiEvent, fold_col: usize) -> Option<InputKind> {
    match event {
        UiEvent::KeyPressed { key, modifiers, .. } if focused => Some(InputKind::Key {
            key: key.clone(),
            mods: *modifiers,
        }),
        UiEvent::CharTyped(c) if focused => Some(InputKind::Key {
            key: Key::Char(*c),
            mods: Modifiers::default(),
        }),
        UiEvent::ClipboardPaste(text) if focused => Some(InputKind::Paste(text.clone())),
        UiEvent::Editor(target, event) if *target == id => match event {
            EditorEvent::Pointer {
                hit:
                    EditorHit::Gutter {
                        line_idx,
                        gutter_col,
                    },
                kind: PointerKind::Down(crate::MouseButton::Left),
                ..
            } if *gutter_col == fold_col => Some(InputKind::ToggleFold { line: *line_idx }),
            // A fast double-click still arrives as one `Down` (handled
            // above) followed by this `DoubleClick`, not a second `Down`
            // — so without this arm, clicking the fold column twice
            // quickly toggles it once and then selects a word instead of
            // toggling it back.
            EditorEvent::Pointer {
                hit:
                    EditorHit::Gutter {
                        line_idx,
                        gutter_col,
                    },
                kind: PointerKind::DoubleClick(crate::MouseButton::Left),
                ..
            } if *gutter_col == fold_col => Some(InputKind::ToggleFold { line: *line_idx }),
            EditorEvent::Pointer {
                hit,
                col,
                kind: PointerKind::DoubleClick(crate::MouseButton::Left),
                mods,
            } => {
                let line = match hit {
                    EditorHit::BufferPos { line, .. } => *line,
                    EditorHit::Gutter { line_idx, .. } => *line_idx,
                    _ => return None,
                };
                Some(InputKind::SelectWord {
                    line,
                    col: if matches!(hit, EditorHit::Gutter { .. }) {
                        0
                    } else {
                        *col
                    },
                    extend: mods.shift,
                })
            }
            EditorEvent::Pointer {
                hit,
                col,
                kind,
                mods,
            } => {
                let line = match hit {
                    EditorHit::BufferPos { line, .. } => *line,
                    EditorHit::Gutter { line_idx, .. } => *line_idx,
                    _ => return None,
                };
                let extend = match kind {
                    PointerKind::Down(crate::MouseButton::Left) => mods.shift,
                    PointerKind::Move => true,
                    _ => return None,
                };
                Some(InputKind::Place {
                    line,
                    col: if matches!(hit, EditorHit::Gutter { .. }) {
                        0
                    } else {
                        *col
                    },
                    extend,
                })
            }
            EditorEvent::Wheel { dy, .. } if *dy != 0.0 => Some(InputKind::Scroll {
                lines: if *dy > 0.0 { -3 } else { 3 },
            }),
            _ => None,
        },
        _ => None,
    }
}

/// A character's class for double-click word selection: a run of the same
/// class is what a double-click on one of its characters selects.
#[derive(PartialEq, Eq)]
enum CharClass {
    Word,
    Space,
    Other,
}

/// Where the cursor lands after inserting `text` at `pos` — the end of
/// the inserted text itself, used by [`EditorWidget::paste`] since
/// applying an [`Edit::insert`] moves nothing but the buffer: past
/// `text`'s last `'\n'` the column starts fresh at `0` on the new line
/// that newline opened; with none, it continues from `pos.col`.
fn insert_end_pos(pos: Pos, text: &str) -> Pos {
    match text.rsplit_once('\n') {
        Some((_, after)) => Pos::new(pos.line + text.matches('\n').count(), after.chars().count()),
        None => Pos::new(pos.line, pos.col + text.chars().count()),
    }
}

/// The end of the match [`quadraui_editor::ex::search::find_match`] found
/// starting at `start` — that function reports only a match's start, so
/// [`EditorWidget::find_from_cursor`] re-resolves the same pattern's spans
/// on `start`'s own line through
/// [`quadraui_editor::ex::search::line_matches`] to find the one
/// beginning there, converting its end byte offset back to a char column.
/// `None` if `start`'s line has no such span — a `pattern` that changed
/// (or stopped matching) between the two calls.
fn match_end(doc: &Document, start: Pos, pattern: &str) -> Option<Pos> {
    let text = doc.line(start.line)?;
    let text = text.trim_end_matches(['\n', '\r']);
    let start_byte = char_to_byte_col(text, start.col);
    let (_, end_byte) = quadraui_editor::ex::search::line_matches(doc, start.line, pattern)
        .into_iter()
        .find(|&(s, _)| s == start_byte)?;
    Some(Pos::new(start.line, byte_to_char_col(text, end_byte)))
}

/// A byte offset into `text`, as a char column — the inverse of
/// [`char_to_byte_col`].
fn byte_to_char_col(text: &str, byte: usize) -> usize {
    text[..byte.min(text.len())].chars().count()
}

/// A char column into `text`, as a byte offset — the inverse of
/// [`byte_to_char_col`].
fn char_to_byte_col(text: &str, col: usize) -> usize {
    text.char_indices()
        .nth(col)
        .map(|(b, _)| b)
        .unwrap_or(text.len())
}

fn char_class(c: char) -> CharClass {
    if c.is_whitespace() {
        CharClass::Space
    } else if c.is_alphanumeric() || c == '_' {
        CharClass::Word
    } else {
        CharClass::Other
    }
}

/// The half-open `[start, end)` column range of the run of same-class
/// characters (word, whitespace or punctuation) in `text` at `col`,
/// clamped onto the line. An empty line selects nothing (`(0, 0)`); a
/// `col` past the last character selects the run ending the line.
fn word_bounds(text: &str, col: usize) -> (usize, usize) {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return (0, 0);
    }
    let col = col.min(chars.len() - 1);
    let class = char_class(chars[col]);
    let mut start = col;
    while start > 0 && char_class(chars[start - 1]) == class {
        start -= 1;
    }
    let mut end = col;
    while end + 1 < chars.len() && char_class(chars[end + 1]) == class {
        end += 1;
    }
    (start, end + 1)
}

/// Vim's Visual kind, which selects inclusively; `None` for every other
/// mode and keymap, whose selections are half-open.
fn visual_kind(view: &SessionView) -> Option<SelectionKind> {
    if view.keymap_name() != "vim" {
        return None;
    }
    match view.mode_label() {
        "Visual" => Some(SelectionKind::Char),
        "VisualLine" => Some(SelectionKind::Line),
        "VisualBlock" => Some(SelectionKind::Block),
        _ => None,
    }
}

/// `sel`'s endpoints sorted so the first `Pos` returned is never after the
/// second — vim's own Visual-selection convention, where `head` can land
/// on either side of `anchor` (unlike [`Selection::range`]'s fixed
/// anchor-then-head order).
fn ordered(sel: Selection) -> (Pos, Pos) {
    if sel.anchor <= sel.head {
        (sel.anchor, sel.head)
    } else {
        (sel.head, sel.anchor)
    }
}

/// The primitive's inclusive selection for `sel`, or `None` for a bare
/// cursor outside vim's Visual modes.
fn selection_of(
    sel: &Selection,
    visual: Option<SelectionKind>,
    line_len: impl Fn(usize) -> usize,
) -> Option<EditorSelection> {
    let (start, end) = ordered(*sel);
    if let Some(kind) = visual {
        let (start_col, end_col) = match kind {
            SelectionKind::Block => (start.col.min(end.col), start.col.max(end.col)),
            _ => (start.col, end.col),
        };
        return Some(EditorSelection {
            kind,
            start_line: start.line,
            start_col,
            end_line: end.line,
            end_col,
        });
    }
    if start == end {
        return None;
    }
    let (end_line, end_col) = if end.col > 0 {
        (end.line, end.col - 1)
    } else {
        // A half-open range ending at a line start covers the previous
        // line through its newline.
        let line = end.line - 1;
        (line, line_len(line))
    };
    Some(EditorSelection {
        kind: SelectionKind::Char,
        start_line: start.line,
        start_col: start.col,
        end_line,
        end_col,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::Clipboard as _;

    fn key(c: char) -> EditorInput {
        EditorInput::key(Key::Char(c), Modifiers::default())
    }

    /// Reads a widget's own [`crate::View::wrap`] directly from the
    /// session — the same lookup [`EditorWidget::apply_view_option_command`]
    /// itself makes, for a test asserting on the view's own soft-wrap
    /// flag without going through a `:set wrap?` round-trip.
    fn view_wrap(ed: &EditorWidget) -> bool {
        ed.session().view(ed.view_id()).is_some_and(|v| v.wrap())
    }

    /// An in-memory stand-in for the real OS clipboard
    /// [`install_os_clipboard`] installs in production (see
    /// [`default_os_clipboard`]) — lets a test drive `Host::clipboard_get`/
    /// `clipboard_set` and the vim `"+p`/`"*p` register read without
    /// touching the real desktop clipboard several parallel test threads
    /// would otherwise share, or racing [`default_os_clipboard`]'s own
    /// lazy install (which this crate's own unit-test build never runs —
    /// see that function's own doc).
    #[derive(Default)]
    struct FakeClipboard {
        contents: RefCell<Option<String>>,
    }

    impl crate::backend::Clipboard for FakeClipboard {
        fn read_text(&self) -> Option<String> {
            self.contents.borrow().clone()
        }

        fn write_text(&self, text: &str) {
            *self.contents.borrow_mut() = Some(text.to_string());
        }
    }

    /// Installs a [`FakeClipboard`] as this thread's OS clipboard leg for
    /// the duration of the guard, resetting the slot back to empty when
    /// it drops — including on a panicking assertion — so one test's fake
    /// never leaks into another's that happens to share the same OS
    /// thread across `cargo test`'s own thread-pool reuse.
    struct InstalledFakeClipboard;

    impl InstalledFakeClipboard {
        fn new(fake: &Rc<FakeClipboard>) -> Self {
            install_os_clipboard(Rc::clone(fake) as Rc<dyn crate::backend::Clipboard>);
            Self
        }
    }

    impl Drop for InstalledFakeClipboard {
        fn drop(&mut self) {
            OS_CLIPBOARD.with(|cell| *cell.borrow_mut() = None);
        }
    }

    #[test]
    fn vim_plus_yy_writes_the_fake_os_clipboard() {
        let fake = Rc::new(FakeClipboard::default());
        let _clipboard = InstalledFakeClipboard::new(&fake);

        let mut ed = EditorWidget::vim("e", "hello\nworld");
        // `"+yy`: select register `+`, then yank the current line.
        for c in "\"+yy".chars() {
            ed.update(key(c));
        }
        assert_eq!(
            fake.read_text(),
            Some("hello\n".to_string()),
            "vim's \"+yy must write the whole line, through the OS clipboard leg"
        );
    }

    #[test]
    fn vim_plus_p_reads_text_placed_there_externally() {
        let fake = Rc::new(FakeClipboard::default());
        // Simulate another application populating the clipboard, with no
        // write from this widget at all.
        fake.write_text("from another app");
        let _clipboard = InstalledFakeClipboard::new(&fake);

        let mut ed = EditorWidget::vim("e", "hello");
        // `"+p`: select register `+`, then paste after the cursor.
        for c in "\"+p".chars() {
            ed.update(key(c));
        }
        assert_eq!(
            ed.text(),
            "hfrom another appello",
            "vim's \"+p pastes whatever another application just put on the OS \
             clipboard, not only what this engine itself last wrote there"
        );
    }

    #[test]
    fn vscode_ctrl_c_ctrl_v_round_trip_through_the_fake_os_clipboard() {
        let fake = Rc::new(FakeClipboard::default());
        let _clipboard = InstalledFakeClipboard::new(&fake);

        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        let mut ed = EditorWidget::vscode("e", "hello world");
        if let Some(mut view) = ed.session_view_mut() {
            view.set_selections(Selections::single(Selection::new(
                Pos::new(0, 0),
                Pos::new(0, 5),
            )));
        }
        ed.update(EditorInput::key(Key::Char('c'), ctrl));
        assert_eq!(
            fake.read_text(),
            Some("hello".to_string()),
            "VS Code's Ctrl+C must write the OS clipboard leg, not only the \
             widget's own in-process mirror"
        );

        ed.place_cursor(0, 11, false);
        ed.update(EditorInput::key(Key::Char('v'), ctrl));
        assert_eq!(
            ed.text(),
            "hello worldhello",
            "VS Code's Ctrl+V must read back through the same OS clipboard leg"
        );
    }

    #[test]
    fn clipboard_paste_of_the_editors_own_whole_line_copy_lands_as_a_line() {
        let fake = Rc::new(FakeClipboard::default());
        let _clipboard = InstalledFakeClipboard::new(&fake);
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        let mut ed = EditorWidget::vscode("e", "one\ntwo");
        ed.place_cursor(1, 1, false);
        ed.update(EditorInput::key(Key::Char('c'), ctrl));
        assert_eq!(fake.read_text().as_deref(), Some("two\n"));

        ed.update(EditorInput::paste("two\n".to_string()));
        assert_eq!(ed.text(), "one\ntwo\ntwo");

        // The same text from another application, with no copy of its
        // own behind it, stays char-wise.
        let mut other = EditorWidget::vscode("e", "one\ntwo");
        other.place_cursor(1, 1, false);
        other.update(EditorInput::paste("x\n".to_string()));
        assert_eq!(other.text(), "one\ntx\nwo");
    }

    #[test]
    fn own_whole_line_paste_over_a_selection_replaces_it_in_place() {
        let fake = Rc::new(FakeClipboard::default());
        let _clipboard = InstalledFakeClipboard::new(&fake);
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        let mut ed = EditorWidget::vscode("e", "foo\nhello world");
        ed.place_cursor(0, 1, false);
        ed.update(EditorInput::key(Key::Char('c'), ctrl));
        assert_eq!(fake.read_text().as_deref(), Some("foo\n"));

        if let Some(mut view) = ed.session_view_mut() {
            view.set_selections(Selections::single(Selection::new(
                Pos::new(1, 6),
                Pos::new(1, 11),
            )));
        }
        ed.update(EditorInput::paste("foo\n".to_string()));
        assert_eq!(
            ed.text(),
            "foo\nhello foo\n",
            "a whole-line paste over a real selection replaces that selection \
             where it is, not at the start of its line"
        );
    }

    #[test]
    fn copy_cut_and_paste_menu_actions_round_trip_through_the_fake_os_clipboard() {
        let fake = Rc::new(FakeClipboard::default());
        let _clipboard = InstalledFakeClipboard::new(&fake);

        let mut ed = EditorWidget::vscode("e", "hello world");
        if let Some(mut view) = ed.session_view_mut() {
            view.set_selections(Selections::single(Selection::new(
                Pos::new(0, 0),
                Pos::new(0, 5),
            )));
        }
        assert!(ed.copy());
        assert_eq!(
            fake.read_text(),
            Some("hello".to_string()),
            "the keymap-neutral copy() must write the OS clipboard leg too, \
             not only the widget's own in-process mirror"
        );

        // Another application changes the clipboard; paste() must see its
        // text, not just whatever copy() last wrote to the in-process
        // mirror.
        fake.write_text("from another app");
        ed.place_cursor(0, 11, false);
        assert!(ed.paste());
        assert_eq!(
            ed.text(),
            "hello worldfrom another app",
            "the keymap-neutral paste() must read back through the OS \
             clipboard leg, seeing another application's own write"
        );

        if let Some(mut view) = ed.session_view_mut() {
            view.set_selections(Selections::single(Selection::new(
                Pos::new(0, 0),
                Pos::new(0, 5),
            )));
        }
        assert!(ed.cut());
        assert_eq!(
            fake.read_text(),
            Some("hello".to_string()),
            "the keymap-neutral cut() must write the OS clipboard leg too"
        );
    }

    #[test]
    fn from_shared_session_lets_two_widgets_alias_one_document() {
        let mut a = EditorWidget::vim("a", "hello");
        let shared = a.shared_session();
        let doc_id = a.session_view().unwrap().document();
        let view_b = shared
            .borrow_mut()
            .new_view(doc_id, Box::new(VimKeymap::new(Default::default())));
        let mut b = EditorWidget::from_shared_session("b", shared, view_b);

        // An edit through `a` is visible through `b` immediately: both
        // widgets hold the same `Rc<RefCell<Editor>>`, so there is only
        // ever one document to read.
        a.update(key('x'));
        assert_eq!(a.text(), "ello");
        assert_eq!(
            b.text(),
            "ello",
            "b must see a's edit through the shared session"
        );

        // An edit through the other widget hits the same document too.
        b.update(key('x'));
        assert_eq!(a.text(), "llo");
        assert_eq!(b.text(), "llo");

        // Each widget still has its own view (and so its own cursor):
        // vim's `x` never advances the cursor, so both land back at the
        // document start — but they got there through two independent
        // Normal-mode sessions on the one shared document, not one
        // session driven twice.
        assert_eq!(a.selections().unwrap().primary().head, Pos::new(0, 0));
        assert_eq!(b.selections().unwrap().primary().head, Pos::new(0, 0));
    }

    #[test]
    fn vim_keys_edit_the_document_and_undo() {
        let mut ed = EditorWidget::vim("e", "hello");
        for c in "ixy".chars() {
            ed.update(key(c));
        }
        assert_eq!(ed.text(), "xyhello");
        assert_eq!(ed.mode_label(), "Insert");
        ed.update(EditorInput::key(
            Key::Named(NamedKey::Escape),
            Modifiers::default(),
        ));
        assert_eq!(ed.mode_label(), "Normal");
        ed.update(key('u'));
        assert_eq!(ed.text(), "hello");
    }

    fn enter() -> EditorInput {
        EditorInput::key(Key::Named(NamedKey::Enter), Modifiers::default())
    }

    #[test]
    fn vim_macro_runs_its_ex_command_before_its_next_key() {
        // Recorded through the `:` prompt: `:s/a/X/<CR>` turns `ba` into
        // `bX`, then `0fX` finds the new `X` and `x` deletes it. Replayed
        // with `@q`, the `fX` only finds its target if the `:s` has
        // already run — otherwise it fails and aborts the macro.
        let mut ed = EditorWidget::vim("e", "ba\nba\nba");
        ed.update(key('q'));
        ed.update(key('q'));
        ed.update(key(':'));
        for c in "s/a/X/".chars() {
            ed.update(key(c));
        }
        ed.update(enter());
        for c in "0fXxjq".chars() {
            ed.update(key(c));
        }
        assert_eq!(ed.text(), "b\nba\nba");
        ed.update(key('@'));
        ed.update(key('q'));
        assert_eq!(ed.text(), "b\nb\nba");
        ed.update(key('@'));
        ed.update(key('@'));
        assert_eq!(ed.text(), "b\nb\nb");
    }

    #[test]
    fn vim_macro_replay_undoes_as_one_unsynced_block() {
        // Neovim (checked with headless `feedkeys(..., 'tx')`): recording
        // `qqxxuq` types `x`, `x`, `u` as three separate synced commands,
        // leaving `register q` = "xxu" and the buffer at "bcdef" (the `u`
        // undid the second `x`). `@q` replays "xxu" unsynced: the two
        // `x`s delete two more characters, and the macro's own `u` syncs
        // that unsynced pair into one step and undoes it — landing back
        // on "bcdef", the state the replay started from, not a net
        // one-character delete from the pre-macro buffer.
        let mut ed = EditorWidget::vim("e", "abcdef");
        for c in "qqxxuq".chars() {
            ed.update(key(c));
        }
        assert_eq!(ed.text(), "bcdef");
        ed.update(key('@'));
        ed.update(key('q'));
        assert_eq!(ed.text(), "bcdef");
    }

    #[test]
    fn vim_undo_after_a_macro_undoes_the_whole_macro_not_just_its_last_key() {
        // A macro recorded with no `u` of its own (`register q` = "xx") is
        // one unsynced block end to end, so a `u` typed *after* `@q` undoes
        // the whole macro, not just its last replayed key. Neovim (checked
        // with headless `feedkeys(..., 'tx')`): `qqxxq@qu` on "abcdef"
        // gives "cdef".
        let mut ed = EditorWidget::vim("e", "abcdef");
        for c in "qqxxq@qu".chars() {
            ed.update(key(c));
        }
        assert_eq!(ed.text(), "cdef");
    }

    #[test]
    fn vim_find_target_is_not_stolen_as_undo() {
        // `x` deletes the leading `z`, leaving one undoable change and the
        // cursor on `p` (not `u`) — undoing here would be observable.
        let mut ed = EditorWidget::vim("e", "zpub");
        ed.update(key('x'));
        assert_eq!(ed.text(), "pub");
        // `f` starts a pending find; its target `u` must reach the vim
        // engine as the character to jump to, not be intercepted as the
        // widget's own undo binding.
        ed.update(key('f'));
        ed.update(key('u'));
        assert_eq!(ed.text(), "pub", "fu must not undo the x");
        let primary = *ed.selections().expect("view").primary();
        assert_eq!(primary.head, Pos::new(0, 1), "f should have moved to the u");
    }

    #[test]
    fn vim_count_prefix_reaches_the_engines_own_counted_undo() {
        // A count prefix (`3`) reaches `VimEngine` as part of the next
        // command rather than being discarded by some other interceptor
        // — `u` is the engine's own binding, so `3u` really does ask for
        // three undos, clamped at the oldest change already reached.
        let mut ed = EditorWidget::vim("e", "hello");
        ed.update(key('x'));
        assert_eq!(ed.text(), "ello");
        ed.update(key('3'));
        ed.update(key('u'));
        assert_eq!(ed.text(), "hello", "3u undoes the x, clamped at the start");
    }

    #[test]
    fn vim_h_reads_the_views_real_scroll_position_after_a_wheel_scroll() {
        // A mouse wheel moves `View::scroll_top` outside any key the vim
        // engine sees (`EditorWidget::scroll_by`). `H` must read that real
        // position back, not whatever the engine last set for itself
        // (which starts at `0`).
        let text = (0..50)
            .map(|n| format!("line {n}"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut ed = EditorWidget::vim("e", &text);
        ed.set_viewport_size(10, 80);
        ed.scroll_by(20);
        if let Some(mut view) = ed.session_view_mut() {
            view.set_selections(Selections::cursor(Pos::new(25, 0)));
        }
        assert_eq!(ed.session_view().unwrap().scroll_top(), 20);

        ed.update(key('H'));
        assert_eq!(
            ed.selections().expect("view").primary().head.line,
            20,
            "H should land on the window's real top row"
        );

        // `zz` moves the engine's own viewport; the view's `scroll_top`
        // must pick it up afterwards instead of staying frozen where the
        // wheel last left it — centering line 20 in a 10-row window
        // lands at 16.
        ed.update(key('z'));
        ed.update(key('z'));
        assert_eq!(ed.session_view().unwrap().scroll_top(), 16);
    }

    #[test]
    fn descriptor_carries_text_cursor_and_gutter() {
        let ed = EditorWidget::vscode("e", "one\ntwo");
        let d = ed.descriptor(Rect::default());
        assert_eq!(d.lines.len(), 2);
        assert_eq!(d.lines[1].raw_text, "two");
        assert_eq!(d.lines[1].gutter_text, "2");
        assert_eq!(d.gutter_char_width, 2);
        let cursor = d.cursor.expect("cursor");
        assert_eq!((cursor.pos.view_line, cursor.pos.col), (0, 0));
        assert_eq!(cursor.shape, CursorShape::Bar);
        assert!(d.selection.is_none());
    }

    #[test]
    fn set_line_numbers_toggles_the_gutter_in_place() {
        let mut ed = EditorWidget::vscode("e", "one\ntwo");
        assert!(ed.line_numbers());
        let shown = ed.descriptor(Rect::default());
        assert_eq!(shown.lines[1].gutter_text, "2");
        assert_eq!(shown.gutter_char_width, 2);

        ed.set_line_numbers(false);
        assert!(!ed.line_numbers());
        let hidden = ed.descriptor(Rect::default());
        assert!(hidden.lines.iter().all(|l| l.gutter_text.is_empty()));
        assert_eq!(hidden.gutter_char_width, 0);

        ed.set_line_numbers(true);
        let again = ed.descriptor(Rect::default());
        assert_eq!(again.lines[0].gutter_text, "1");
        assert_eq!(again.gutter_char_width, 2);
    }

    #[test]
    fn gutter_text_carries_a_closed_and_an_open_fold_marker() {
        let mut ed = EditorWidget::vscode("e", "fn main() {\n    let x = 1;\n}\nafter");
        let d = ed.descriptor(Rect::default());
        // Line 0 heads an indent-derived range (nothing closed yet): open.
        assert_eq!(d.lines[0].gutter_text, "1-");
        // Line 1 is inside that range, not a header of its own: plain.
        assert_eq!(d.lines[1].gutter_text, "2");
        // Line 3 ("after") isn't foldable at all: plain too.
        assert_eq!(d.lines[3].gutter_text, "4");

        ed.toggle_fold_at(0);
        let folded = ed.descriptor(Rect::default());
        assert_eq!(folded.lines[0].gutter_text, "1+");
    }

    #[test]
    fn gutter_click_on_the_fold_marker_column_toggles_the_fold() {
        let mut ed = EditorWidget::vscode("e", "fn main() {\n    let x = 1;\n}\nafter");
        let id = ed.id();
        let fold_col = ed.descriptor(Rect::default()).gutter_char_width - 1;
        let click = UiEvent::Editor(
            id,
            EditorEvent::Pointer {
                hit: EditorHit::Gutter {
                    line_idx: 0,
                    gutter_col: fold_col,
                },
                col: 0,
                kind: PointerKind::Down(crate::MouseButton::Left),
                mods: Modifiers::default(),
            },
        );
        let input = ed.translate_input(&click).expect("mapped");
        ed.update(input);
        assert!(
            ed.session_view().expect("view").fold_at(0).is_some(),
            "a click on the fold column closes the indent-derived range"
        );

        let input = ed.translate_input(&click).expect("mapped");
        ed.update(input);
        assert!(
            ed.session_view().expect("view").fold_at(0).is_none(),
            "a second click on the same column reopens it"
        );
    }

    #[test]
    fn double_click_on_the_fold_marker_column_toggles_the_fold_instead_of_selecting_a_word() {
        let mut ed = EditorWidget::vscode("e", "fn main() {\n    let x = 1;\n}\nafter");
        let id = ed.id();
        let fold_col = ed.descriptor(Rect::default()).gutter_char_width - 1;
        let double_click = UiEvent::Editor(
            id,
            EditorEvent::Pointer {
                hit: EditorHit::Gutter {
                    line_idx: 0,
                    gutter_col: fold_col,
                },
                col: 0,
                kind: PointerKind::DoubleClick(crate::MouseButton::Left),
                mods: Modifiers::default(),
            },
        );
        let input = ed.translate_input(&double_click).expect("mapped");
        ed.update(input);
        assert!(
            ed.session_view().expect("view").fold_at(0).is_some(),
            "a double-click arriving straight on the fold column still toggles the fold"
        );
        assert_eq!(
            ed.selections().expect("view").primary().head,
            Pos::new(0, 0),
            "and does not select a word the way a double-click elsewhere would"
        );
    }

    #[test]
    fn gutter_click_on_the_fold_column_for_a_reopened_folds_body_line_does_not_refold_it() {
        // `View::enclosing_fold_def` and `View::enclosing_closed_fold`
        // both match a fold's body lines, not just its header — and the
        // definition survives `open_fold` (see
        // `gutter_text_carries_a_closed_and_an_open_fold_marker`'s own
        // reopen). A click on the gutter's spare fold column next to a
        // body line must not resolve through that search: the marker at
        // that line is `None`, and `EditorWidget::update` has to fall
        // back to placing the cursor instead of closing the fold that
        // wraps around whatever line was clicked.
        let mut ed = EditorWidget::vscode("e", "fn main() {\n    let x = 1;\n}\nafter");
        let id = ed.id();
        let fold_col = ed.descriptor(Rect::default()).gutter_char_width - 1;
        ed.toggle_fold_at(0); // close the indent-derived range over lines 0..2
        ed.toggle_fold_at(0); // reopen it — the definition is kept

        let click = UiEvent::Editor(
            id,
            EditorEvent::Pointer {
                hit: EditorHit::Gutter {
                    line_idx: 1, // a body line, not the fold's header
                    gutter_col: fold_col,
                },
                col: 0,
                kind: PointerKind::Down(crate::MouseButton::Left),
                mods: Modifiers::default(),
            },
        );
        let input = ed.translate_input(&click).expect("mapped");
        ed.update(input);

        assert!(
            ed.session_view().expect("view").fold_at(0).is_none(),
            "clicking the blank fold column on a body line must not close the fold around it"
        );
        assert_eq!(
            ed.selections().expect("view").primary().head,
            Pos::new(1, 0),
            "it places the cursor there instead, like any other gutter click"
        );
    }

    #[test]
    fn gutter_click_off_the_fold_marker_column_still_places_the_cursor() {
        let mut ed = EditorWidget::vscode("e", "fn main() {\n    let x = 1;\n}\nafter");
        let id = ed.id();
        let click = UiEvent::Editor(
            id,
            EditorEvent::Pointer {
                hit: EditorHit::Gutter {
                    line_idx: 1,
                    gutter_col: 0,
                },
                col: 0,
                kind: PointerKind::Down(crate::MouseButton::Left),
                mods: Modifiers::default(),
            },
        );
        let input = ed.translate_input(&click).expect("mapped");
        ed.update(input);
        assert_eq!(
            ed.selections().expect("view").primary().head,
            Pos::new(1, 0),
            "a click elsewhere in the gutter still just places the cursor"
        );
        assert!(
            ed.session_view().expect("view").fold_at(0).is_none(),
            "and does not also toggle a fold"
        );
    }

    #[test]
    fn descriptor_wraps_a_long_line_into_segments_when_wrap_is_on() {
        let mut ed =
            EditorWidget::vscode("e", "aaaaaaaaaabbbbbbbbbb\nshort").with_line_numbers(false);
        let view_id = ed.view_id();
        {
            let mut session = ed.session_mut();
            let view = session.view_mut(view_id).expect("view");
            view.set_wrap(true);
            view.set_viewport_size(50, 10);
        }
        let d = ed.descriptor(Rect::default());
        // Line 0 wraps into two 10-char segments, then line 1 is its own row.
        assert_eq!(d.lines.len(), 3);
        assert_eq!(d.total_lines, 3);

        assert_eq!(d.lines[0].raw_text, "aaaaaaaaaa");
        assert_eq!(d.lines[0].line_idx, 0);
        assert!(!d.lines[0].is_wrap_continuation);
        assert_eq!(d.lines[0].segment_col_offset, 0);

        assert_eq!(d.lines[1].raw_text, "bbbbbbbbbb");
        assert_eq!(d.lines[1].line_idx, 0);
        assert!(d.lines[1].is_wrap_continuation);
        assert_eq!(d.lines[1].segment_col_offset, 10);
        // The continuation row carries no line number of its own.
        assert_eq!(d.lines[1].gutter_text, "");

        assert_eq!(d.lines[2].raw_text, "short");
        assert_eq!(d.lines[2].line_idx, 1);
        assert!(!d.lines[2].is_wrap_continuation);
    }

    #[test]
    fn descriptor_cursor_lands_on_the_segment_under_it_when_wrapped() {
        let mut ed = EditorWidget::vscode("e", "aaaaaaaaaabbbbbbbbbb").with_line_numbers(false);
        let view_id = ed.view_id();
        {
            let mut session = ed.session_mut();
            let view = session.view_mut(view_id).expect("view");
            view.set_wrap(true);
            view.set_viewport_size(50, 10);
            view.set_selections(Selections::cursor(Pos::new(0, 13)));
        }
        let d = ed.descriptor(Rect::default());
        let cursor = d.cursor.expect("cursor");
        // Buffer column 13 is 3 chars into the second visual segment.
        assert_eq!((cursor.pos.view_line, cursor.pos.col), (1, 3));
    }

    #[test]
    fn descriptor_wraps_at_the_given_rect_before_any_viewport_size_is_reported() {
        // No `set_viewport_size` call here: the view's own viewport is
        // still at `View::new`'s `80`-column default, the exact state a
        // freshly built widget's first frame (and the frame right after
        // a resize, before the next round trip reports the new size)
        // is in. A `rect` with a real, much narrower width must still
        // wrap at that width rather than the stale 80.
        let mut ed =
            EditorWidget::vscode("e", "aaaaaaaaaabbbbbbbbbb\nshort").with_line_numbers(false);
        let view_id = ed.view_id();
        {
            let mut session = ed.session_mut();
            let view = session.view_mut(view_id).expect("view");
            view.set_wrap(true);
        }
        let d = ed.descriptor(Rect::new(0.0, 0.0, 10.0, 50.0));
        assert_eq!(d.lines.len(), 3);
        assert_eq!(d.lines[0].raw_text, "aaaaaaaaaa");
        assert_eq!(d.lines[1].raw_text, "bbbbbbbbbb");
        assert!(d.lines[1].is_wrap_continuation);
        assert_eq!(d.lines[2].raw_text, "short");
        // Wrapping at `rect`'s width leaves the view's own reported
        // viewport size where it was.
        assert_eq!(
            ed.session().view(view_id).expect("view").viewport_size().1,
            80
        );

        // A zero-size rect (`EditorWidget::node`'s own call, before the
        // widget tree has assigned it a real size) falls back to the
        // view's last-reported width exactly as before — still the
        // 80-column default here, so the long line stays unwrapped.
        let d = ed.descriptor(Rect::default());
        assert_eq!(d.lines.len(), 2);
        assert_eq!(d.lines[0].raw_text, "aaaaaaaaaabbbbbbbbbb");
    }

    #[test]
    fn descriptor_at_converts_a_pixel_rect_to_cells_before_wrapping() {
        // A GTK/macOS/Win host passes `Editor::rect` in pixels (its own
        // serde fixture is `Rect::new(0.0, 0.0, 800.0, 600.0)`), not
        // character columns/rows. `descriptor_at` must divide that rect
        // by the backend's own cell metrics before wrapping — calling
        // `descriptor` directly with the same pixel rect would wrap at
        // hundreds of columns instead of 10.
        let mut ed =
            EditorWidget::vscode("e", "aaaaaaaaaabbbbbbbbbb\nshort").with_line_numbers(false);
        let view_id = ed.view_id();
        {
            let mut session = ed.session_mut();
            let view = session.view_mut(view_id).expect("view");
            view.set_wrap(true);
        }
        // 100px wide / 10px per cell = 10 columns; 500px tall / 10px per
        // row = 50 rows — the same cell counts the cell-unit test above
        // uses, confirming the two methods agree once converted.
        let d = ed.descriptor_at(Rect::new(0.0, 0.0, 100.0, 500.0), 10.0, 10.0);
        assert_eq!(d.lines.len(), 3);
        assert_eq!(d.lines[0].raw_text, "aaaaaaaaaa");
        assert_eq!(d.lines[1].raw_text, "bbbbbbbbbb");
        assert!(d.lines[1].is_wrap_continuation);
        assert_eq!(d.lines[2].raw_text, "short");

        // The pixel rect itself, not the cell count it converts to,
        // lands on `Editor::rect` — GTK/Win paint from that pixel-space
        // field directly.
        assert_eq!(d.rect, Rect::new(0.0, 0.0, 100.0, 500.0));

        // The wide-but-unconverted call a GUI host must not make: the
        // same pixel rect passed straight to `descriptor` wraps at its
        // raw pixel width (100) instead of 10 columns, so the 20-char
        // first line never wraps.
        let wrong = ed.descriptor(Rect::new(0.0, 0.0, 100.0, 500.0));
        assert_eq!(wrong.lines.len(), 2);
        assert_eq!(wrong.lines[0].raw_text, "aaaaaaaaaabbbbbbbbbb");
        assert!(!wrong.lines[0].is_wrap_continuation);
    }

    #[test]
    fn descriptor_does_not_wrap_when_wrap_is_off() {
        let ed = EditorWidget::vscode("e", "aaaaaaaaaabbbbbbbbbb").with_line_numbers(false);
        let d = ed.descriptor(Rect::default());
        assert_eq!(d.lines.len(), 1);
        assert_eq!(d.lines[0].raw_text, "aaaaaaaaaabbbbbbbbbb");
        assert!(!d.lines[0].is_wrap_continuation);
    }

    #[test]
    fn max_col_tracks_the_longest_line_across_edits() {
        // `Document::max_line_chars` caches this value and only
        // invalidates it on an edit — this exercises both the initial
        // scan and a cache-invalidating edit that changes which line is
        // longest, so a stale cached value would be caught either way.
        let mut ed = EditorWidget::vscode("e", "short\nlongerline").with_line_numbers(false);
        assert_eq!(ed.descriptor(Rect::default()).max_col, 10);
        ed.set_text("evenlongerline\nshort");
        assert_eq!(ed.descriptor(Rect::default()).max_col, 14);
    }

    /// The acceptance case the guard in `quadraui-editor/tests/
    /// wrap_scaling_guard.rs` can't see on its own: that crate never
    /// depends on `EditorWidget`, so a regression anywhere between
    /// `update`/`descriptor` and `Document` -- `descriptor_with_cell_metrics`
    /// re-deriving `max_col` from `Document::max_line_chars`, in
    /// particular -- would slip past it. Drives a real keystroke
    /// (`update`) followed by a real frame (`descriptor`) through the
    /// widget itself, at 1,000 and 100,000 lines, and fails if the larger
    /// document costs asymptotically more -- the same bound
    /// `wrap_scaling_guard.rs` uses, for the same reason (a debug build on
    /// a loaded CI runner, not a tight release number).
    #[test]
    fn insert_then_frame_cost_through_the_widget_does_not_grow_with_document_size() {
        assert_insert_then_frame_cost_does_not_grow(
            false,
            |lines| Pos::new(lines / 2, 2),
            |lines| {
                let mut text = String::with_capacity(lines * 24);
                for i in 0..lines {
                    text.push_str(&format!("line number {i} of some sample text\n"));
                }
                text
            },
        );
    }

    /// The same bound on indented text: one `{` header over a body that
    /// spans the whole document, typing with the cursor in the middle of
    /// it. Every key hands the keymap a fold snapshot whose detected
    /// block (what `za`/`Ctrl+Shift+[` would fold) is as large as the
    /// document here, so resolving it per key rather than only when a
    /// fold command asks for it shows up as growth with the line count.
    #[test]
    fn insert_then_frame_cost_inside_one_large_indented_block_does_not_grow_with_document_size() {
        assert_insert_then_frame_cost_does_not_grow(
            false,
            |lines| Pos::new(lines / 2, 2),
            one_large_indented_block,
        );
    }

    /// The same one-block document, but with line numbers (and so the
    /// gutter's fold markers) on: every frame now also asks
    /// [`quadraui_editor::view::View::fold_markers`] whether each visible
    /// row heads an indent-derived block, the cost the gutter marker adds on top of
    /// [`insert_then_frame_cost_inside_one_large_indented_block_does_not_grow_with_document_size`]'s
    /// own bound. Every middle line's own indent matches its neighbours'
    /// (none is a fold header), so each of those probes resolves in O(1)
    /// without the per-keystroke cost growing with the document's line
    /// count — `quadraui-editor`'s own indent detection keeps that bound;
    /// this guards `EditorWidget`'s gutter from asking it more than once
    /// per visible row.
    #[test]
    fn insert_then_frame_cost_with_fold_markers_does_not_grow_with_document_size() {
        assert_insert_then_frame_cost_does_not_grow(
            true,
            |lines| Pos::new(lines / 2, 2),
            one_large_indented_block,
        );
    }

    /// The same one-block document and gutter-on setup as
    /// [`insert_then_frame_cost_with_fold_markers_does_not_grow_with_document_size`],
    /// but with the cursor (and so the view's scroll position) at the top
    /// of the file instead of the middle, keeping the block's own header
    /// row on screen every frame. With the header scrolled out of view,
    /// `View::fold_markers` is never asked about it; on the header, a
    /// check that resolved the block's whole range would walk the rest of
    /// the block to find where it ends, so a header on screen in a
    /// multi-hundred-thousand-line block is exactly the case that must
    /// not grow with the document's size.
    #[test]
    fn insert_then_frame_cost_with_a_visible_fold_header_does_not_grow_with_document_size() {
        // Column 1, not 0: column 0 of line 1 sits just inside the `{`
        // header's own body, not on a bracket character itself, so
        // `EditorWidget::descriptor`'s own bracket-match highlighting
        // (`quadraui_editor::decorations::bracket_match::find_match`) has
        // nothing to scan for — this test's own O(1) bound is about the
        // gutter's fold marker, not that unrelated pass. Line 0 (the
        // block's header) is still on screen: the cursor sitting on line 1
        // never moves `scroll_top` off `0`.
        assert_insert_then_frame_cost_does_not_grow(
            true,
            |_lines| Pos::new(1, 0),
            one_large_indented_block,
        );
    }

    /// One `{` header over a body that spans the whole document: the text
    /// [`insert_then_frame_cost_inside_one_large_indented_block_does_not_grow_with_document_size`],
    /// [`insert_then_frame_cost_with_fold_markers_does_not_grow_with_document_size`]
    /// and [`insert_then_frame_cost_with_a_visible_fold_header_does_not_grow_with_document_size`]
    /// all drive their own timed insert+frame loop over, differing only in
    /// whether the gutter (and so the fold marker) is on and where the
    /// cursor starts.
    fn one_large_indented_block(lines: usize) -> String {
        let mut text = String::with_capacity(lines * 16);
        text.push_str("{\n");
        for i in 0..lines.saturating_sub(2) {
            text.push_str(&format!("  \"k{i}\": 1,\n"));
        }
        text.push_str("}\n");
        text
    }

    /// Times one typed key plus one frame through the widget, on the
    /// document `text_for(lines)` builds at 1,000 and 100,000 lines with
    /// the cursor at `cursor_for(lines)`, and fails if the larger document
    /// costs asymptotically more. `line_numbers` turns the gutter (and so
    /// its fold markers) on, so a caller that cares specifically about
    /// their own cost can isolate it from the frame's other work.
    fn assert_insert_then_frame_cost_does_not_grow(
        line_numbers: bool,
        cursor_for: fn(usize) -> Pos,
        text_for: fn(usize) -> String,
    ) {
        const SMALL: usize = 1_000;
        const LARGE: usize = 100_000;
        const ITERS: usize = 50;
        const ABSOLUTE_MS_BOUND: f64 = 20.0;
        const RATIO_BOUND: f64 = 10.0;
        const MIN_FLOOR_MS: f64 = 0.25;

        let make_widget = |lines: usize| -> EditorWidget {
            let text = text_for(lines);
            let mut ed = EditorWidget::vscode("e", &text).with_line_numbers(line_numbers);
            ed.jump_to(cursor_for(lines));
            let _ = ed.descriptor(Rect::default()); // warm every cache before timing
            ed
        };

        fn ms_per_insert_and_frame(ed: &mut EditorWidget, iters: usize) -> f64 {
            let start = std::time::Instant::now();
            for _ in 0..iters {
                ed.update(key('x'));
                std::hint::black_box(ed.descriptor(Rect::default()));
            }
            start.elapsed().as_secs_f64() * 1000.0 / iters as f64
        }

        let mut small = make_widget(SMALL);
        let mut large = make_widget(LARGE);
        let small_ms = ms_per_insert_and_frame(&mut small, ITERS);
        let large_ms = ms_per_insert_and_frame(&mut large, ITERS);

        assert!(
            small_ms < ABSOLUTE_MS_BOUND,
            "insert+frame at {SMALL} lines cost {small_ms:.4}ms, over the {ABSOLUTE_MS_BOUND}ms ceiling"
        );
        assert!(
            large_ms < ABSOLUTE_MS_BOUND,
            "insert+frame at {LARGE} lines cost {large_ms:.4}ms, over the {ABSOLUTE_MS_BOUND}ms \
             ceiling -- its cost has started growing with the document's line count again"
        );
        let bound = (small_ms * RATIO_BOUND).max(MIN_FLOOR_MS);
        assert!(
            large_ms <= bound,
            "insert+frame cost {large_ms:.4}ms at {LARGE} lines but only {small_ms:.4}ms at \
             {SMALL} -- that's {:.1}x, over the {RATIO_BOUND}x bound: its cost is growing with \
             the document's line count again",
            large_ms / small_ms.max(f64::MIN_POSITIVE)
        );
    }

    #[test]
    fn scroll_to_cursor_follows_a_wrapped_cursor_past_the_viewport_in_visual_rows() {
        // Ten lines that each wrap into two rows: the cursor on buffer
        // line 8 sits at visual row 16, well past a 10-row viewport
        // measured in buffer lines. `scroll_to_cursor` has to resolve
        // the cursor through the same row plan `descriptor` uses, or it
        // compares a visual row against a buffer-line scroll_top and
        // never scrolls.
        let text = (0..10)
            .map(|_| "a".repeat(20))
            .collect::<Vec<_>>()
            .join("\n");
        let mut ed = EditorWidget::vscode("e", &text).with_line_numbers(false);
        let view_id = ed.view_id();
        {
            let mut session = ed.session_mut();
            let view = session.view_mut(view_id).expect("view");
            view.set_wrap(true);
            view.set_viewport_size(10, 10);
            view.set_selections(Selections::cursor(Pos::new(8, 0)));
        }
        ed.scroll_to_cursor();
        let top = ed.session_view().unwrap().scroll_top();
        assert_eq!(
            top, 7,
            "scroll_top should land the cursor's visual row (16) in the last row of a 10-row window"
        );

        let d = ed.descriptor(Rect::default());
        assert!(
            d.cursor.is_some(),
            "the cursor must be on-screen after scroll_to_cursor, not clipped out of the window"
        );
    }

    #[test]
    fn half_open_selection_maps_to_inclusive_columns() {
        let sel = Selection::new(Pos::new(0, 1), Pos::new(0, 4));
        let s = selection_of(&sel, None, |_| 10).expect("selection");
        assert_eq!((s.start_col, s.end_col), (1, 3));
        let to_next_line = Selection::new(Pos::new(0, 2), Pos::new(1, 0));
        let s = selection_of(&to_next_line, None, |_| 5).expect("selection");
        assert_eq!((s.end_line, s.end_col), (0, 5));
    }

    #[test]
    fn extra_selections_become_extra_cursors() {
        let mut ed = EditorWidget::vscode("e", "ab\ncd");
        let mut sels = Selections::cursor(Pos::new(0, 0));
        sels.push(Selection::new(Pos::new(1, 0), Pos::new(1, 2)));
        let view = ed.view_id();
        ed.session_mut()
            .view_mut(view)
            .expect("view")
            .set_selections(sels);
        let d = ed.descriptor(Rect::default());
        assert_eq!(d.extra_cursors.len(), 1);
        assert_eq!(d.extra_cursors[0].view_line, 1);
        assert_eq!(d.extra_selections.len(), 1);
    }

    #[test]
    fn place_extends_from_the_anchor() {
        let mut ed = EditorWidget::vscode("e", "hello world");
        ed.update(EditorInput::place(0, 2, false));
        ed.update(EditorInput::place(0, 99, true));
        let primary = *ed.selections().expect("view").primary();
        assert_eq!(primary.anchor, Pos::new(0, 2));
        assert_eq!(primary.head, Pos::new(0, 11));
    }

    #[test]
    fn word_bounds_covers_word_whitespace_and_punctuation_runs() {
        assert_eq!(word_bounds("foo, bar", 1), (0, 3));
        assert_eq!(word_bounds("foo, bar", 3), (3, 4));
        assert_eq!(word_bounds("foo, bar", 4), (4, 5));
        assert_eq!(word_bounds("foo, bar", 6), (5, 8));
        assert_eq!(word_bounds("", 0), (0, 0));
    }

    #[test]
    fn double_click_selects_the_word() {
        let mut ed = EditorWidget::vscode("e", "hello world");
        ed.update(EditorInput::select_word(0, 7, false));
        let primary = *ed.selections().expect("view").primary();
        assert_eq!(primary.anchor, Pos::new(0, 6));
        assert_eq!(primary.head, Pos::new(0, 11));
    }

    #[test]
    fn shift_double_click_extends_to_the_word_far_edge() {
        let mut ed = EditorWidget::vscode("e", "hello world");
        ed.update(EditorInput::place(0, 2, false));
        ed.update(EditorInput::select_word(0, 7, true));
        let primary = *ed.selections().expect("view").primary();
        assert_eq!(primary.anchor, Pos::new(0, 2));
        assert_eq!(primary.head, Pos::new(0, 11));
    }

    #[test]
    fn scroll_constructor_moves_the_views_scroll_top() {
        let text = (0..50)
            .map(|n| format!("line {n}"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut ed = EditorWidget::vscode("e", &text);
        ed.set_viewport_size(10, 80);
        ed.update(EditorInput::scroll(20));
        assert_eq!(ed.session_view().expect("view").scroll_top(), 20);
        ed.update(EditorInput::scroll(-5));
        assert_eq!(ed.session_view().expect("view").scroll_top(), 15);
    }

    /// Exercises the public pointer/wheel constructors the way a host
    /// with no [`super::View`]/`FrameTree` would: build each
    /// [`EditorInput`] directly from its own pointer/wheel handling
    /// (never through [`EditorWidget::node`]'s `UiEvent` routing), set
    /// the viewport once up front with
    /// [`EditorWidget::set_viewport_size`], and apply them with
    /// [`EditorWidget::update`].
    #[test]
    fn non_view_host_drives_pointer_and_wheel_input_directly() {
        let mut ed = EditorWidget::vscode("e", "hello world\nsecond line");
        ed.set_viewport_size(10, 40);

        ed.update(EditorInput::place(0, 2, false));
        let primary = *ed.selections().expect("view").primary();
        assert_eq!(primary.anchor, Pos::new(0, 2));
        assert_eq!(primary.head, Pos::new(0, 2));

        ed.update(EditorInput::select_word(1, 7, false));
        let primary = *ed.selections().expect("view").primary();
        assert_eq!(primary.anchor, Pos::new(1, 7));
        assert_eq!(primary.head, Pos::new(1, 11));

        // A non-View host's wheel input is accepted the same way; the
        // session is left to clamp it to the document's own bounds.
        ed.update(EditorInput::scroll(1));
        ed.update(EditorInput::scroll(-1));
    }

    #[test]
    fn double_click_pointer_event_maps_to_select_word() {
        let id = WidgetId::new("e");
        let event = UiEvent::Editor(
            id,
            EditorEvent::Pointer {
                hit: EditorHit::BufferPos { line: 0, col: 7 },
                col: 7,
                kind: PointerKind::DoubleClick(crate::MouseButton::Left),
                mods: Modifiers::default(),
            },
        );
        let kind = input_for(id, true, &event, 0).expect("mapped");
        assert_eq!(
            kind,
            InputKind::SelectWord {
                line: 0,
                col: 7,
                extend: false,
            }
        );
    }

    fn type_str(ed: &mut EditorWidget, s: &str) {
        for c in s.chars() {
            ed.update(key(c));
        }
    }

    fn press(ed: &mut EditorWidget, named: NamedKey) -> Vec<Effect> {
        ed.update(EditorInput::key(Key::Named(named), Modifiers::default()))
    }

    #[test]
    fn colon_opens_the_command_line_and_s_runs_a_substitution() {
        let mut ed = EditorWidget::vim("e", "foo bar");
        ed.update(key(':'));
        assert_eq!(ed.prompt_kind(), Some(PromptKind::Command));
        assert_eq!(ed.mode_label(), "Command");
        type_str(&mut ed, "s/foo/baz/");
        assert_eq!(ed.prompt_input(), Some("s/foo/baz/".to_string()));
        press(&mut ed, NamedKey::Enter);
        assert_eq!(ed.text(), "baz bar");
        assert_eq!(ed.prompt_kind(), None, "the prompt closes on submit");
        assert!(matches!(ed.mode_label().as_str(), "" | "Normal"));
    }

    #[test]
    fn colon_command_line_undoes_as_one_step_with_the_rest_of_the_session() {
        let mut ed = EditorWidget::vim("e", "foo");
        ed.update(key(':'));
        type_str(&mut ed, "s/foo/bar/");
        press(&mut ed, NamedKey::Enter);
        assert_eq!(ed.text(), "bar");
        ed.update(key('u'));
        assert_eq!(ed.text(), "foo");
    }

    /// `G` then `:2,$d<CR>` deletes down past the line `G` left the
    /// cursor on; `:d` reports no jump of its own (see
    /// `quadraui_editor::ex::builtins::delete`), so nothing but
    /// `run_command_line`'s own edit path keeps the cursor in range. A
    /// stale cursor here made the widget "go dead": `x`/`ia<Esc>` would
    /// silently do nothing right afterwards.
    #[test]
    fn ex_delete_past_the_cursor_leaves_the_widget_live_for_the_next_key() {
        let mut ed = EditorWidget::vim("e", "l1\nl2\nl3\nl4\nl5");
        ed.update(key('G'));
        ed.update(key(':'));
        type_str(&mut ed, "2,$d");
        press(&mut ed, NamedKey::Enter);
        assert_eq!(
            ed.text(),
            "l1",
            "`:2,$d` must delete down to the one line left"
        );

        let primary = *ed.selections().expect("view").primary();
        assert_eq!(
            primary.head.line, 0,
            "the cursor must land inside the one-line document the delete left, \
             not stay on a line the document no longer has"
        );
        assert!(primary.head.col <= 2);

        ed.update(key('x'));
        assert_eq!(
            ed.text(),
            "1",
            "a key right after the ex delete must still edit the document, not be a no-op"
        );
    }

    #[test]
    fn colon_from_visual_line_mode_prefills_the_range_and_leaves_visual_on_submit() {
        let mut ed = EditorWidget::vim("e", "one\ntwo\nthree\n");
        ed.update(key('V'));
        ed.update(key('j'));
        assert_eq!(ed.mode_label(), "VisualLine");
        ed.update(key(':'));
        assert_eq!(ed.prompt_kind(), Some(PromptKind::Command));
        assert_eq!(
            ed.prompt_input(),
            Some("'<,'>".to_string()),
            "`:` from Visual mode must pre-fill the last-selection range"
        );
        type_str(&mut ed, "d");
        press(&mut ed, NamedKey::Enter);
        assert_eq!(
            ed.text(),
            "three\n",
            "`:'<,'>d` must delete exactly the two lines Visual had selected"
        );
        assert!(
            matches!(ed.mode_label().as_str(), "" | "Normal"),
            "running the command must leave Visual mode, same as a plain <Esc>"
        );
    }

    #[test]
    fn colon_from_visual_mode_cancelled_still_leaves_visual_mode() {
        let mut ed = EditorWidget::vim("e", "hello");
        ed.update(key('v'));
        ed.update(key('l'));
        assert_eq!(ed.mode_label(), "Visual");
        ed.update(key(':'));
        press(&mut ed, NamedKey::Escape);
        assert_eq!(ed.prompt_kind(), None);
        assert!(
            matches!(ed.mode_label().as_str(), "" | "Normal"),
            "cancelling the prompt must still leave Visual, the way real vim's own `:<Esc>` does"
        );
    }

    #[test]
    fn command_line_arrow_keys_move_its_cursor_for_editing_mid_line() {
        let mut ed = EditorWidget::vim("e", "text");
        ed.update(key(':'));
        type_str(&mut ed, "s/a/b/");
        assert_eq!(
            ed.prompt_cursor(),
            Some(6),
            "cursor starts at the line's end"
        );
        press(&mut ed, NamedKey::Left);
        press(&mut ed, NamedKey::Left);
        assert_eq!(ed.prompt_cursor(), Some(4));
        ed.update(key('X'));
        assert_eq!(
            ed.prompt_input(),
            Some("s/a/Xb/".to_string()),
            "typing inserts at the cursor, not always at the end"
        );
        press(&mut ed, NamedKey::Home);
        assert_eq!(ed.prompt_cursor(), Some(0));
        press(&mut ed, NamedKey::Right);
        assert_eq!(ed.prompt_cursor(), Some(1));
        press(&mut ed, NamedKey::End);
        assert_eq!(ed.prompt_cursor(), Some(7));
    }

    #[test]
    fn command_line_backspace_mid_line_does_not_cancel_a_non_empty_prompt() {
        let mut ed = EditorWidget::vim("e", "text");
        ed.update(key(':'));
        type_str(&mut ed, "ab");
        press(&mut ed, NamedKey::Home);
        press(&mut ed, NamedKey::Backspace);
        assert_eq!(
            ed.prompt_kind(),
            Some(PromptKind::Command),
            "backspace at column 0 of a non-empty line must not cancel the prompt"
        );
        assert_eq!(ed.prompt_input(), Some("ab".to_string()));
    }

    #[test]
    fn ctrl_u_and_ctrl_w_edit_the_command_line_in_bulk() {
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        let mut ed = EditorWidget::vim("e", "text");
        ed.update(key(':'));
        type_str(&mut ed, "set foo bar");
        ed.update(EditorInput::key(Key::Char('w'), ctrl));
        assert_eq!(
            ed.prompt_input(),
            Some("set foo ".to_string()),
            "Ctrl-W deletes the word before the cursor, not trailing whitespace"
        );
        ed.update(EditorInput::key(Key::Char('u'), ctrl));
        assert_eq!(
            ed.prompt_input(),
            Some(String::new()),
            "Ctrl-U clears the whole line when the cursor is at its end"
        );
    }

    #[test]
    fn ctrl_u_only_clears_before_the_cursor() {
        let mut ed = EditorWidget::vim("e", "text");
        ed.update(key(':'));
        type_str(&mut ed, "abcdef");
        press(&mut ed, NamedKey::Left);
        press(&mut ed, NamedKey::Left);
        ed.update(EditorInput::key(
            Key::Char('u'),
            Modifiers {
                ctrl: true,
                ..Modifiers::default()
            },
        ));
        assert_eq!(
            ed.prompt_input(),
            Some("ef".to_string()),
            "Ctrl-U must leave whatever is after the cursor untouched"
        );
    }

    #[test]
    fn command_line_history_browses_with_up_and_down() {
        let mut ed = EditorWidget::vim("e", "foo foo");
        ed.update(key(':'));
        type_str(&mut ed, "s/foo/bar/");
        press(&mut ed, NamedKey::Enter);

        ed.update(key(':'));
        type_str(&mut ed, "s/bar/baz/");
        press(&mut ed, NamedKey::Enter);

        ed.update(key(':'));
        type_str(&mut ed, "no");
        press(&mut ed, NamedKey::Up);
        assert_eq!(
            ed.prompt_input(),
            Some("s/bar/baz/".to_string()),
            "Up recalls the most recently submitted line first"
        );
        press(&mut ed, NamedKey::Up);
        assert_eq!(
            ed.prompt_input(),
            Some("s/foo/bar/".to_string()),
            "a second Up steps to the next-oldest entry"
        );
        press(&mut ed, NamedKey::Down);
        assert_eq!(ed.prompt_input(), Some("s/bar/baz/".to_string()));
        press(&mut ed, NamedKey::Down);
        assert_eq!(
            ed.prompt_input(),
            Some("no".to_string()),
            "Down past the newest entry restores the line as typed before the first Up"
        );
    }

    /// The other half of the same bug: a sibling view's own `set_text`
    /// call (a host "load new content" operation, not a keymap edit)
    /// must shift this widget's cursor the same way a keymap-driven edit
    /// would, immediately — not wait for this widget's own next key to
    /// find out.
    #[test]
    fn another_views_set_text_shifts_this_widgets_cursor_immediately() {
        let mut a = EditorWidget::vim("a", "hello world");
        let shared = a.shared_session();
        let doc_id = a.session_view().unwrap().document();
        let view_b = shared
            .borrow_mut()
            .new_view(doc_id, Box::new(VsCodeKeymap::new(Default::default())));
        let mut b = EditorWidget::from_shared_session("b", shared, view_b);

        a.update(EditorInput::key(
            Key::Named(NamedKey::End),
            Modifiers::default(),
        ));
        let before = a.selections().unwrap().primary().head;
        assert_eq!(before, Pos::new(0, 10));

        // `b`'s `set_text` shrinks the document to far less than `a`'s
        // cursor column; `a` never pressed a key in between.
        b.set_text("hi");
        assert_eq!(a.text(), "hi");

        let after = a.selections().unwrap().primary().head;
        assert!(
            after.line == 0 && after.col <= 2,
            "a's cursor must already be back inside the shrunk document: got {after:?}"
        );
    }

    #[test]
    fn earlier_and_later_cross_an_abandoned_branch_under_tree_undo() {
        let mut ed = EditorWidget::new_with_undo_kind(
            "e",
            "",
            Box::new(VimKeymap::new(Default::default())),
            UndoKind::Tree,
        );
        ed.update(key('i'));
        ed.update(key('a'));
        press(&mut ed, NamedKey::Escape);
        assert_eq!(ed.text(), "a");

        ed.update(key(':'));
        type_str(&mut ed, "earlier 1");
        press(&mut ed, NamedKey::Enter);
        assert_eq!(ed.text(), "");

        // A fresh edit from the shared root abandons the "a" branch.
        ed.update(key('i'));
        ed.update(key('b'));
        press(&mut ed, NamedKey::Escape);
        assert_eq!(ed.text(), "b");

        // `:earlier 1` still crosses into "a" — the branch a plain `u`
        // from "b" (whose tree parent is the shared root) cannot reach.
        ed.update(key(':'));
        type_str(&mut ed, "earlier 1");
        press(&mut ed, NamedKey::Enter);
        assert_eq!(ed.text(), "a");

        ed.update(key(':'));
        type_str(&mut ed, "later 1");
        press(&mut ed, NamedKey::Enter);
        assert_eq!(ed.text(), "b");
    }

    #[test]
    fn linear_undo_kind_is_still_the_new_constructors_default() {
        let vim = EditorWidget::vim("e", "hi");
        let vscode = EditorWidget::vscode("e", "hi");
        let plain = EditorWidget::new("e", "hi", Box::new(VimKeymap::new(Default::default())));
        for ed in [vim, vscode, plain] {
            let doc_id = ed.session_view().unwrap().document();
            assert_eq!(
                ed.session().document(doc_id).unwrap().undo_kind(),
                UndoKind::Linear
            );
        }
    }

    #[test]
    fn escape_cancels_the_command_line_without_running_it() {
        let mut ed = EditorWidget::vim("e", "foo");
        ed.update(key(':'));
        type_str(&mut ed, "s/foo/bar/");
        press(&mut ed, NamedKey::Escape);
        assert_eq!(ed.prompt_kind(), None);
        assert_eq!(ed.text(), "foo", "nothing should have run");
    }

    #[test]
    fn backspace_on_an_empty_prompt_cancels_it() {
        let mut ed = EditorWidget::vim("e", "foo");
        ed.update(key(':'));
        assert_eq!(ed.prompt_kind(), Some(PromptKind::Command));
        press(&mut ed, NamedKey::Backspace);
        assert_eq!(ed.prompt_kind(), None, "an empty line's backspace cancels");
    }

    #[test]
    fn slash_search_jumps_to_the_next_match_and_highlights_every_match() {
        let mut ed = EditorWidget::vim("e", "one two one");
        ed.update(key('/'));
        assert_eq!(ed.mode_label(), "Search");
        type_str(&mut ed, "one");
        // Incremental highlight: both occurrences of "one" are styled
        // while the prompt is still open, before Enter is pressed.
        let d = ed.descriptor(Rect::default());
        assert_eq!(d.lines[0].spans.len(), 2, "{:?}", d.lines[0].spans);
        press(&mut ed, NamedKey::Enter);
        assert!(matches!(ed.mode_label().as_str(), "" | "Normal"));
        let primary = *ed.selections().expect("view").primary();
        assert_eq!(primary.head, Pos::new(0, 8), "jumps past the first match");
    }

    #[test]
    fn a_slash_search_records_a_jump_backtick_backtick_returns_to() {
        let mut ed = EditorWidget::vim("e", "start here\nskip\nthe end");
        ed.update(key('l'));
        ed.update(key('/'));
        type_str(&mut ed, "the");
        press(&mut ed, NamedKey::Enter);
        assert_eq!(ed.selections().unwrap().primary().head, Pos::new(2, 0));
        ed.update(key('`'));
        ed.update(key('`'));
        assert_eq!(
            ed.selections().unwrap().primary().head,
            Pos::new(0, 1),
            "`` returns to where the search started"
        );
    }

    #[test]
    fn a_same_line_slash_search_still_sets_the_pcmark() {
        let mut ed = EditorWidget::vim("e", "a the b");
        ed.update(key('/'));
        type_str(&mut ed, "the");
        press(&mut ed, NamedKey::Enter);
        assert_eq!(ed.selections().unwrap().primary().head, Pos::new(0, 2));
        ed.update(key('`'));
        ed.update(key('`'));
        assert_eq!(ed.selections().unwrap().primary().head, Pos::new(0, 0));
    }

    #[test]
    fn n_records_a_jump_ctrl_o_walks_back_through() {
        let mut ed = EditorWidget::vim("e", "x\nfoo\ny\nfoo");
        ed.update(key('/'));
        type_str(&mut ed, "foo");
        press(&mut ed, NamedKey::Enter);
        assert_eq!(ed.selections().unwrap().primary().head, Pos::new(1, 0));
        ed.update(key('n'));
        assert_eq!(ed.selections().unwrap().primary().head, Pos::new(3, 0));
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        ed.update(EditorInput::key(Key::Char('o'), ctrl));
        assert_eq!(ed.selections().unwrap().primary().head, Pos::new(1, 0));
        ed.update(EditorInput::key(Key::Char('o'), ctrl));
        assert_eq!(ed.selections().unwrap().primary().head, Pos::new(0, 0));
    }

    #[test]
    fn an_ex_line_jump_records_a_jump_backtick_backtick_returns_to() {
        let mut ed = EditorWidget::vim("e", "one\ntwo\nthree\nfour");
        ed.update(key('j'));
        ed.update(key(':'));
        type_str(&mut ed, "4");
        press(&mut ed, NamedKey::Enter);
        assert_eq!(ed.selections().unwrap().primary().head.line, 3);
        ed.update(key('`'));
        ed.update(key('`'));
        assert_eq!(ed.selections().unwrap().primary().head, Pos::new(1, 0));
    }

    #[test]
    fn n_and_shift_n_repeat_the_last_search_in_either_direction() {
        let mut ed = EditorWidget::vim("e", "a b a b a");
        ed.update(key('/'));
        type_str(&mut ed, "a");
        press(&mut ed, NamedKey::Enter);
        assert_eq!(ed.selections().unwrap().primary().head, Pos::new(0, 4));
        ed.update(key('n'));
        assert_eq!(ed.selections().unwrap().primary().head, Pos::new(0, 8));
        ed.update(key('n'));
        assert_eq!(
            ed.selections().unwrap().primary().head,
            Pos::new(0, 0),
            "n wraps back to the start"
        );
        ed.update(key('N'));
        assert_eq!(
            ed.selections().unwrap().primary().head,
            Pos::new(0, 8),
            "N repeats in the opposite direction"
        );
    }

    #[test]
    fn search_stays_highlighted_after_the_prompt_closes_until_noh() {
        let mut ed = EditorWidget::vim("e", "aa");
        ed.update(key('/'));
        type_str(&mut ed, "a");
        press(&mut ed, NamedKey::Enter);
        assert_eq!(ed.descriptor(Rect::default()).lines[0].spans.len(), 2);
        ed.update(key(':'));
        type_str(&mut ed, "noh");
        press(&mut ed, NamedKey::Enter);
        assert!(ed.descriptor(Rect::default()).lines[0].spans.is_empty());
    }

    #[test]
    fn noh_suppression_lifts_once_the_same_pattern_is_searched_again() {
        let mut ed = EditorWidget::vim("e", "aa");
        ed.update(key('/'));
        type_str(&mut ed, "a");
        press(&mut ed, NamedKey::Enter);
        assert_eq!(ed.descriptor(Rect::default()).lines[0].spans.len(), 2);
        ed.update(key(':'));
        type_str(&mut ed, "noh");
        press(&mut ed, NamedKey::Enter);
        assert!(ed.descriptor(Rect::default()).lines[0].spans.is_empty());
        ed.update(key('/'));
        type_str(&mut ed, "a");
        press(&mut ed, NamedKey::Enter);
        assert_eq!(
            ed.descriptor(Rect::default()).lines[0].spans.len(),
            2,
            "searching for the same pattern :noh suppressed should show the highlight again"
        );
    }

    #[test]
    fn question_mark_searches_backward() {
        let mut ed = EditorWidget::vim("e", "a b a");
        ed.place_cursor(0, 4, false);
        ed.update(key('?'));
        type_str(&mut ed, "a");
        press(&mut ed, NamedKey::Enter);
        assert_eq!(ed.selections().unwrap().primary().head, Pos::new(0, 0));
    }

    #[test]
    fn slash_in_visual_mode_shows_the_prompt_while_typed_and_extends_the_selection_on_enter() {
        let mut ed = EditorWidget::vim("e", "one two three");
        ed.update(key('v'));
        ed.update(key('/'));
        assert_eq!(
            ed.prompt_kind(),
            Some(PromptKind::SearchForward),
            "`/` must still open the host prompt from Visual mode"
        );
        assert_eq!(ed.mode_label(), "Search");
        type_str(&mut ed, "two");
        assert_eq!(ed.prompt_input(), Some("two".to_string()));
        assert_eq!(ed.prompt_cursor(), Some(3));
        press(&mut ed, NamedKey::Enter);
        assert_eq!(ed.prompt_kind(), None, "the prompt closes on submit");
        assert_eq!(
            ed.mode_label(),
            "Visual",
            "submitting a Visual-mode search must stay in Visual"
        );
        let primary = *ed.selections().expect("view").primary();
        assert_eq!(
            primary,
            Selection::new(Pos::new(0, 0), Pos::new(0, 4)),
            "the selection must extend from where Visual was entered to the match"
        );
    }

    #[test]
    fn slash_in_visual_mode_escape_keeps_the_original_selection() {
        let mut ed = EditorWidget::vim("e", "one two three");
        ed.update(key('v'));
        ed.update(key('/'));
        type_str(&mut ed, "two");
        press(&mut ed, NamedKey::Escape);
        assert_eq!(ed.prompt_kind(), None);
        assert_eq!(
            ed.mode_label(),
            "Visual",
            "cancelling a Visual-mode search must stay in Visual"
        );
        let primary = *ed.selections().expect("view").primary();
        assert_eq!(
            primary,
            Selection::new(Pos::new(0, 0), Pos::new(0, 0)),
            "Escape must leave the selection exactly as Visual entered it"
        );
    }

    #[test]
    fn question_mark_in_visual_mode_extends_the_selection_backward() {
        let mut ed = EditorWidget::vim("e", "one two three");
        ed.place_cursor(0, 12, false);
        ed.update(key('v'));
        ed.update(key('?'));
        assert_eq!(ed.prompt_kind(), Some(PromptKind::SearchBackward));
        type_str(&mut ed, "two");
        press(&mut ed, NamedKey::Enter);
        assert_eq!(ed.mode_label(), "Visual");
        let primary = *ed.selections().expect("view").primary();
        assert_eq!(primary, Selection::new(Pos::new(0, 12), Pos::new(0, 4)));
    }

    #[test]
    fn slash_in_visual_mode_failed_search_reports_e486_and_keeps_the_selection() {
        let mut ed = EditorWidget::vim("e", "one two three");
        ed.update(key('v'));
        ed.update(key('l'));
        let before = *ed.selections().expect("view").primary();
        ed.update(key('/'));
        type_str(&mut ed, "nope");
        press(&mut ed, NamedKey::Enter);
        assert!(
            ed.message().is_some_and(|m| m.starts_with("E486")),
            "{:?}",
            ed.message()
        );
        assert_eq!(ed.mode_label(), "Visual");
        assert_eq!(*ed.selections().expect("view").primary(), before);
    }

    #[test]
    fn slash_in_visual_line_mode_stays_in_visual_line_after_submit() {
        let mut ed = EditorWidget::vim("e", "one\ntwo\nthree\n");
        ed.update(key('V'));
        ed.update(key('/'));
        type_str(&mut ed, "three");
        press(&mut ed, NamedKey::Enter);
        assert_eq!(ed.mode_label(), "VisualLine");
    }

    #[test]
    fn slash_in_visual_block_mode_stays_in_visual_block_after_submit() {
        let mut ed = EditorWidget::vim("e", "one\ntwo\nthree\n");
        ed.update(EditorInput::key(
            Key::Char('v'),
            Modifiers {
                ctrl: true,
                ..Modifiers::default()
            },
        ));
        ed.update(key('/'));
        type_str(&mut ed, "three");
        press(&mut ed, NamedKey::Enter);
        assert_eq!(ed.mode_label(), "VisualBlock");
    }

    #[test]
    fn slash_still_reaches_a_pending_find_target_in_visual_mode() {
        // `vf/` must find the literal `/` as `f`'s own target, not have
        // the widget steal it to open the search prompt.
        let mut ed = EditorWidget::vim("e", "ab/cd");
        ed.update(key('v'));
        ed.update(key('f'));
        ed.update(key('/'));
        assert_eq!(ed.prompt_kind(), None, "`/` must reach `f`, not the prompt");
        assert_eq!(ed.mode_label(), "Visual");
        assert_eq!(ed.selections().unwrap().primary().head, Pos::new(0, 2));
    }

    #[test]
    fn a_macro_recording_a_visual_mode_search_replays_the_same_result() {
        let mut ed = EditorWidget::vim("e", "one two one two");
        for c in "qq".chars() {
            ed.update(key(c));
        }
        ed.update(key('v'));
        ed.update(key('/'));
        type_str(&mut ed, "two");
        press(&mut ed, NamedKey::Enter);
        ed.update(key('d'));
        ed.update(key('q'));
        assert_eq!(
            ed.text(),
            "wo one two",
            "`v/two<CR>d` is inclusive of the match's own first character, \
             same as any other Visual-mode delete"
        );

        ed.update(key('@'));
        ed.update(key('q'));
        assert_eq!(
            ed.text(),
            "wo",
            "replaying the recorded Visual-mode search must give the same result"
        );
    }

    #[test]
    fn vim_replace_mode_shows_an_underline_cursor() {
        let mut ed = EditorWidget::vim("e", "hello");
        ed.update(EditorInput::key(
            Key::Char('R'),
            Modifiers {
                shift: true,
                ..Modifiers::default()
            },
        ));
        assert_eq!(ed.mode_label(), "Replace");
        let d = ed.descriptor(Rect::default());
        assert_eq!(d.cursor.unwrap().shape, CursorShape::Underline);
    }

    #[test]
    fn vscode_keymap_does_not_trigger_the_colon_prompt() {
        let mut ed = EditorWidget::vscode("e", "foo");
        ed.update(key(':'));
        assert_eq!(ed.prompt_kind(), None);
        assert!(ed.text().contains(':'), "the ':' should have been typed");
    }

    #[test]
    fn set_text_replaces_the_buffer_in_one_undo_step() {
        let mut ed = EditorWidget::vim("e", "hello");
        ed.set_text("goodbye\nworld");
        assert_eq!(ed.text(), "goodbye\nworld");
        let primary = *ed.selections().expect("view").primary();
        assert_eq!(primary.head, Pos::new(0, 0), "cursor resets to the start");
        ed.update(key('u'));
        assert_eq!(ed.text(), "hello", "set_text undoes as one step");
    }

    #[test]
    fn try_set_text_reports_success_and_replaces_the_buffer() {
        let mut ed = EditorWidget::vim("e", "hello");
        assert_eq!(ed.try_set_text("goodbye\nworld"), Ok(()));
        assert_eq!(ed.text(), "goodbye\nworld");
        let primary = *ed.selections().expect("view").primary();
        assert_eq!(primary.head, Pos::new(0, 0), "cursor resets to the start");
    }

    #[test]
    fn cursor_offset_counts_newlines_as_one_character() {
        let mut ed = EditorWidget::vscode("e", "ab\ncd");
        ed.place_cursor(1, 1, false);
        assert_eq!(
            ed.cursor_offset(),
            4,
            "a,b,\\n,c -> offset 4 is the second c"
        );
    }

    #[test]
    fn replace_range_is_one_undo_step_and_lands_the_cursor_after_the_text() {
        let mut ed = EditorWidget::vscode("e", "foo bar baz");
        // "bar" is offsets 4..7.
        assert!(ed.replace_range(4, 7, "quux"));
        assert_eq!(ed.text(), "foo quux baz");
        assert_eq!(
            ed.cursor_offset(),
            8,
            "the cursor lands just after the inserted text"
        );
        assert!(ed.undo());
        assert_eq!(ed.text(), "foo bar baz", "one undo restores the whole edit");
        assert!(!ed.undo(), "the delete and insert committed as one step");
    }

    #[test]
    fn replace_range_clamps_out_of_range_offsets_instead_of_erroring() {
        let mut ed = EditorWidget::vscode("e", "hi");
        assert!(ed.replace_range(1, 9999, "!"));
        assert_eq!(
            ed.text(),
            "h!",
            "end past the document clamps to its length"
        );

        let mut ed = EditorWidget::vscode("e", "hi");
        assert!(ed.replace_range(9999, 9999, "!"));
        assert_eq!(
            ed.text(),
            "hi!",
            "a start past the document clamps to its length too"
        );

        let mut ed = EditorWidget::vscode("e", "hi");
        assert!(
            ed.replace_range(2, 0, "!"),
            "start > end is swapped, not rejected"
        );
        assert_eq!(ed.text(), "!");
    }

    #[test]
    fn replace_range_is_a_no_op_on_a_read_only_document() {
        let mut ed = EditorWidget::vscode("e", "hi");
        ed.set_read_only(true);
        assert!(!ed.replace_range(0, 2, "bye"));
        assert_eq!(ed.text(), "hi");
    }

    #[test]
    fn word_at_cursor_finds_the_identifier_prefix_before_the_cursor() {
        let mut ed = EditorWidget::vscode("e", "let foo_bar = 1");
        ed.place_cursor(0, 11, false); // just after "foo_bar"
        assert_eq!(ed.word_at_cursor(), ("foo_bar".to_string(), 4));
    }

    #[test]
    fn word_at_cursor_is_empty_right_after_whitespace() {
        let mut ed = EditorWidget::vscode("e", "let foo");
        ed.place_cursor(0, 4, false); // right after "let ", before "foo"
        assert_eq!(ed.word_at_cursor(), (String::new(), 4));
    }

    #[test]
    fn take_host_commands_drains_unknown_commands_from_handle_key_but_not_message() {
        let mut ed = EditorWidget::vim("e", "foo");
        // A plain keymap-driven key with no unknown command produces none.
        ed.update(key('x'));
        assert_eq!(ed.take_host_commands(), Vec::new());
    }

    #[test]
    fn zz_and_zq_each_report_once_as_a_two_key_chord() {
        let mut ed = EditorWidget::vim("e", "foo");
        ed.update(key('Z'));
        assert_eq!(
            ed.take_unhandled_keys(),
            Vec::<Vec<_>>::new(),
            "the first `Z` is still mid-chord, not unhandled yet"
        );
        ed.update(key('Z'));
        assert_eq!(
            ed.take_unhandled_keys(),
            vec![vec![
                (Key::Char('Z'), Modifiers::default()),
                (Key::Char('Z'), Modifiers::default())
            ]]
        );

        ed.update(key('Z'));
        ed.update(key('Q'));
        assert_eq!(
            ed.take_unhandled_keys(),
            vec![vec![
                (Key::Char('Z'), Modifiers::default()),
                (Key::Char('Q'), Modifiers::default())
            ]]
        );
    }

    #[test]
    fn x_a_mapped_key_and_prompt_keys_report_no_unhandled_chord() {
        let mut ed = EditorWidget::vim("e", "foo bar");
        ed.update(key('x'));
        assert_eq!(ed.take_unhandled_keys(), Vec::<Vec<_>>::new());

        ed.set_mappings_text("n ,, x\n").unwrap();
        ed.update(key(','));
        ed.update(key(','));
        assert_eq!(
            ed.take_unhandled_keys(),
            Vec::<Vec<_>>::new(),
            "a key a mapping's own lhs is still buffering is not unhandled"
        );

        ed.update(key(':'));
        type_str(&mut ed, "noh");
        press(&mut ed, NamedKey::Enter);
        assert_eq!(
            ed.take_unhandled_keys(),
            Vec::<Vec<_>>::new(),
            "a key the host's own `:` prompt consumed never reaches the keymap"
        );
    }

    #[test]
    fn an_unhandled_key_replayed_by_a_macro_is_reported_too() {
        let mut ed = EditorWidget::vim("e", "foo\nbar");
        for c in "qq".chars() {
            ed.update(key(c));
        }
        ed.update(key('Z'));
        ed.update(key('Z'));
        ed.update(key('q'));
        // Recording `ZZ` itself reported it once already; drain that
        // before replaying so the assertion below is only the replay's
        // own report.
        ed.take_unhandled_keys();

        ed.update(key('@'));
        ed.update(key('q'));
        assert_eq!(
            ed.take_unhandled_keys(),
            vec![vec![
                (Key::Char('Z'), Modifiers::default()),
                (Key::Char('Z'), Modifiers::default())
            ]],
            "a macro replaying an unhandled chord must report it too"
        );
    }

    #[test]
    fn select_all_spans_the_whole_document_regardless_of_keymap() {
        for mut ed in [
            EditorWidget::vim("e", "ab\ncde"),
            EditorWidget::vscode("e", "ab\ncde"),
        ] {
            ed.select_all();
            let primary = *ed.selections().expect("view").primary();
            assert_eq!(primary.anchor, Pos::new(0, 0));
            assert_eq!(primary.head, Pos::new(1, 3));
        }
    }

    #[test]
    fn undo_redo_act_without_either_keymaps_own_binding() {
        let mut ed = EditorWidget::vscode("e", "hello");
        assert!(!ed.can_undo());
        ed.place_cursor(0, 5, false);
        ed.update(EditorInput::key(Key::Char('x'), Modifiers::default()));
        assert_eq!(ed.text(), "hellox");
        assert!(ed.can_undo());
        assert!(!ed.can_redo());

        assert!(ed.undo());
        assert_eq!(ed.text(), "hello");
        assert!(!ed.can_undo());
        assert!(ed.can_redo());

        assert!(ed.redo());
        assert_eq!(ed.text(), "hellox");
        assert!(!ed.can_redo(), "already at the newest change");
    }

    #[test]
    fn vscode_ctrl_z_undoes_a_typing_burst_per_word_and_restores_the_cursor() {
        let mut ed = EditorWidget::vscode("e", "");
        for c in "ab cd".chars() {
            ed.update(EditorInput::key(Key::Char(c), Modifiers::default()));
        }
        assert!(ed.can_undo(), "the open burst counts as an undo step");
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        ed.update(EditorInput::key(Key::Char('z'), ctrl));
        assert_eq!(ed.text(), "ab");
        assert_eq!(
            ed.selections().expect("view").primary().head,
            Pos::new(0, 2)
        );
        ed.update(EditorInput::key(Key::Char('z'), ctrl));
        assert_eq!(ed.text(), "");
        assert!(!ed.can_undo());
        ed.update(EditorInput::key(Key::Char('y'), ctrl));
        assert_eq!(ed.text(), "ab");
        assert_eq!(
            ed.selections().expect("view").primary().head,
            Pos::new(0, 2)
        );
    }

    #[test]
    fn vscode_cmd_z_undoes_and_cmd_shift_z_or_cmd_y_redoes() {
        // macOS sends `Cmd`, not `Ctrl`, for these chords
        // (`crate::macos::backend`'s `Modifiers { cmd: true }`); VS Code
        // mode's undo/redo accept it the same as `Ctrl`.
        let mut ed = EditorWidget::vscode("e", "");
        for c in "ab cd".chars() {
            ed.update(EditorInput::key(Key::Char(c), Modifiers::default()));
        }
        assert!(ed.can_undo(), "the open burst counts as an undo step");
        let cmd = Modifiers {
            cmd: true,
            ..Modifiers::default()
        };
        ed.update(EditorInput::key(Key::Char('z'), cmd));
        assert_eq!(ed.text(), "ab");
        assert_eq!(
            ed.selections().expect("view").primary().head,
            Pos::new(0, 2)
        );
        ed.update(EditorInput::key(Key::Char('z'), cmd));
        assert_eq!(ed.text(), "");
        assert!(!ed.can_undo());

        let cmd_shift = Modifiers {
            cmd: true,
            shift: true,
            ..Modifiers::default()
        };
        ed.update(EditorInput::key(Key::Char('Z'), cmd_shift));
        assert_eq!(ed.text(), "ab");
        assert_eq!(
            ed.selections().expect("view").primary().head,
            Pos::new(0, 2)
        );
        ed.update(EditorInput::key(Key::Char('y'), cmd));
        assert_eq!(ed.text(), "ab cd");
    }

    #[test]
    fn undo_with_nothing_to_undo_is_a_reported_no_op() {
        let mut ed = EditorWidget::vim("e", "hello");
        assert!(!ed.can_undo());
        assert!(!ed.undo(), "nothing to undo yet");
        assert_eq!(ed.text(), "hello");
    }

    #[test]
    fn undo_closes_an_open_vim_insert_session_instead_of_no_opping() {
        let mut ed = EditorWidget::vim("e", "hello");
        ed.update(EditorInput::key(Key::Char('i'), Modifiers::default()));
        ed.update(EditorInput::key(Key::Char('x'), Modifiers::default()));
        ed.update(EditorInput::key(
            Key::Named(NamedKey::Escape),
            Modifiers::default(),
        ));
        assert_eq!(ed.text(), "xhello");
        assert_eq!(ed.mode_label(), "Normal");

        // Re-opening the session leaves the first edit's undo step already
        // committed, so `can_undo` answering `true` here is accurate: the
        // open session itself never removes history, only `undo` without
        // this fix would still refuse to act on it.
        ed.update(EditorInput::key(Key::Char('i'), Modifiers::default()));
        assert_eq!(ed.mode_label(), "Insert", "a second session is open");
        assert!(ed.can_undo());

        assert!(ed.undo(), "undo closes the open group itself first");
        assert_eq!(ed.text(), "hello");
        assert_eq!(
            ed.mode_label(),
            "Normal",
            "the session ends through the keymap's own <Esc>"
        );
        assert_eq!(ed.keymap_indicator(), "[vim] -- Normal --");

        assert!(ed.redo());
        assert_eq!(ed.text(), "xhello");
    }

    #[test]
    fn redo_closes_an_open_vim_insert_session_instead_of_no_opping() {
        let mut ed = EditorWidget::vim("e", "hello");
        ed.update(EditorInput::key(Key::Char('i'), Modifiers::default()));
        ed.update(EditorInput::key(Key::Char('z'), Modifiers::default()));
        ed.update(EditorInput::key(
            Key::Named(NamedKey::Escape),
            Modifiers::default(),
        ));
        assert_eq!(ed.text(), "zhello");
        assert!(ed.undo());
        assert_eq!(ed.text(), "hello");

        // Same as the undo case, but for the redo side: the still-pending
        // redo step predates this freshly opened session, so `can_redo`
        // stays accurate through it.
        ed.update(EditorInput::key(Key::Char('i'), Modifiers::default()));
        assert_eq!(ed.mode_label(), "Insert");
        assert!(ed.can_redo());

        assert!(ed.redo(), "redo closes the newly open group itself first");
        assert_eq!(ed.text(), "zhello");
    }

    #[test]
    fn undo_closing_an_edited_vim_insert_session_keeps_its_dot_repeat() {
        let mut ed = EditorWidget::vim("e", "hello");
        ed.update(EditorInput::key(Key::Char('i'), Modifiers::default()));
        ed.update(EditorInput::key(Key::Char('x'), Modifiers::default()));
        assert_eq!(ed.text(), "xhello");

        // The menu Undo commits the open session's `x` and undoes it.
        assert!(ed.undo());
        assert_eq!(ed.text(), "hello");
        assert_eq!(ed.mode_label(), "Normal");

        // The same engine ended the session, so `.` repeats its insert.
        ed.update(key('.'));
        assert_eq!(ed.text(), "xhello");
    }

    #[test]
    fn undo_in_vim_normal_mode_keeps_the_engines_registers_and_dot_repeat() {
        let mut ed = EditorWidget::vim("e", "hello");
        ed.update(key('x'));
        assert_eq!(ed.text(), "ello");

        assert!(ed.undo());
        assert_eq!(ed.text(), "hello");

        ed.update(key('.'));
        assert_eq!(ed.text(), "ello", "`.` still repeats the last change");
        assert!(ed.undo());
        assert_eq!(ed.text(), "hello");

        ed.update(key('p'));
        assert_eq!(ed.text(), "hhello", "`x`'s register survives the undo");
    }

    #[test]
    fn register_reads_back_a_vim_yanks_unnamed_register() {
        let mut ed = EditorWidget::vim("e", "hello world");
        assert_eq!(ed.register('"'), None);

        ed.update(key('y'));
        ed.update(key('y'));
        assert_eq!(ed.register('"'), Some(("hello world\n".to_string(), true)));
    }

    #[test]
    fn register_is_none_under_the_vscode_keymap() {
        let ed = EditorWidget::vscode("e", "hello world");
        assert_eq!(ed.register('"'), None);
    }

    #[test]
    fn undo_in_vim_normal_mode_keeps_the_hosts_keymap_context() {
        let mut ctx = quadraui_editor::keymap::VimHostContext::default();
        ctx.shiftwidth = 2;
        ctx.expandtab = true;
        let mut ed = EditorWidget::new("e", "a", Box::new(VimKeymap::new(ctx)));
        ed.update(key('>'));
        ed.update(key('>'));
        assert_eq!(ed.text(), "  a");

        assert!(ed.undo());
        assert_eq!(ed.text(), "a");
        assert!(ed.redo());
        assert!(ed.undo());

        ed.update(key('>'));
        ed.update(key('>'));
        assert_eq!(ed.text(), "  a", "shiftwidth 2 survives undo/redo");
    }

    #[test]
    fn vscode_ctrl_z_keeps_the_hosts_keymap_context() {
        let mut ctx = quadraui_editor::keymap::VsCodeHostContext::default();
        ctx.indent_size = 2;
        ctx.insert_spaces = true;
        let mut ed = EditorWidget::new("e", "a", Box::new(VsCodeKeymap::new(ctx)));
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        ed.update(EditorInput::key(Key::Char(']'), ctrl));
        assert_eq!(ed.text(), "  a");

        ed.update(EditorInput::key(Key::Char('z'), ctrl));
        assert_eq!(ed.text(), "a");
        assert!(ed.redo());
        assert!(ed.undo());
        assert_eq!(ed.keymap_name(), "vscode");

        ed.update(EditorInput::key(Key::Char(']'), ctrl));
        assert_eq!(ed.text(), "  a", "indent_size 2 survives Ctrl-Z");
    }

    #[test]
    fn copy_cut_paste_round_trip_the_primary_selection_through_the_menu_actions() {
        let mut ed = EditorWidget::vscode("e", "hello world");
        // A bare cursor has nothing to copy or cut.
        assert!(!ed.copy());
        assert!(!ed.cut());

        if let Some(mut view) = ed.session_view_mut() {
            view.set_selections(Selections::single(Selection::new(
                Pos::new(0, 0),
                Pos::new(0, 5),
            )));
        }
        assert!(ed.copy());
        assert_eq!(ed.text(), "hello world", "copy never mutates the buffer");

        if let Some(mut view) = ed.session_view_mut() {
            view.set_selections(Selections::single(Selection::new(
                Pos::new(0, 6),
                Pos::new(0, 11),
            )));
        }
        assert!(ed.cut());
        assert_eq!(
            ed.text(),
            "hello ",
            "cut removes the selection, overwriting the earlier copy's clipboard entry"
        );

        assert!(ed.paste());
        assert_eq!(
            ed.text(),
            "hello world",
            "paste inserts the clipboard text cut left behind"
        );
        let primary = *ed.selections().expect("view").primary();
        assert_eq!(
            primary.head,
            Pos::new(0, "hello world".len()),
            "the cursor lands right after the pasted text"
        );
    }

    #[test]
    fn menu_actions_and_keymap_clipboard_keys_share_one_clipboard() {
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        let mut ed = EditorWidget::vscode("e", "hello world");
        if let Some(mut view) = ed.session_view_mut() {
            view.set_selections(Selections::single(Selection::new(
                Pos::new(0, 0),
                Pos::new(0, 5),
            )));
        }
        ed.update(EditorInput::key(Key::Char('c'), ctrl));
        assert_eq!(
            ed.clipboard(),
            Some(("hello".to_string(), false)),
            "a key-driven Ctrl+C lands in the widget's clipboard"
        );

        if let Some(mut view) = ed.session_view_mut() {
            view.set_selections(Selections::single(Selection::new(
                Pos::new(0, 6),
                Pos::new(0, 11),
            )));
        }
        assert!(ed.copy());
        ed.place_cursor(0, 0, false);
        ed.update(EditorInput::key(Key::Char('v'), ctrl));
        assert_eq!(
            ed.text(),
            "worldhello world",
            "a key-driven Ctrl+V pastes what the menu's copy stored"
        );
    }

    #[test]
    fn take_copied_text_reports_a_keymap_driven_copy_and_the_menu_actions() {
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        let mut ed = EditorWidget::vscode("e", "hello world");
        assert_eq!(ed.take_copied_text(), None, "nothing has been copied yet");

        if let Some(mut view) = ed.session_view_mut() {
            view.set_selections(Selections::single(Selection::new(
                Pos::new(0, 0),
                Pos::new(0, 5),
            )));
        }
        ed.update(EditorInput::key(Key::Char('c'), ctrl));
        assert_eq!(
            ed.take_copied_text(),
            Some("hello".to_string()),
            "a host can see a keymap-driven Ctrl+C the same way it would see \
             the runtime's own Ctrl-C interception's TextCopied"
        );
        assert_eq!(
            ed.take_copied_text(),
            None,
            "draining takes it — a second call with nothing new sees None"
        );

        if let Some(mut view) = ed.session_view_mut() {
            view.set_selections(Selections::single(Selection::new(
                Pos::new(0, 6),
                Pos::new(0, 11),
            )));
        }
        assert!(ed.copy());
        assert_eq!(
            ed.take_copied_text(),
            Some("world".to_string()),
            "a menu/toolbar copy() reports the same way"
        );

        if let Some(mut view) = ed.session_view_mut() {
            view.set_selections(Selections::single(Selection::new(
                Pos::new(0, 0),
                Pos::new(0, 5),
            )));
        }
        assert!(ed.cut());
        assert_eq!(
            ed.take_copied_text(),
            Some("hello".to_string()),
            "cut() reports the text it left on the clipboard too"
        );
    }

    /// A minimal [`crate::runner::AppLogic`] wrapping one [`EditorWidget`]
    /// — the "host built directly on `AppLogic`" case
    /// [`EditorWidget::take_copied_event`]'s own doc describes, rather
    /// than [`super::super::View`]. `drive_copy` runs `f` against the
    /// held editor, then dispatches whatever [`EditorWidget::take_copied_event`]
    /// drained back through `self.handle` exactly as `crate::runtime`'s
    /// own Ctrl-C interception dispatches a plain text field's copy
    /// (`UiEvent::TextCopied`'s own doc, `runtime.rs`'s Ctrl-C leg) —
    /// so `copied` ends up holding every `UiEvent::TextCopied` payload
    /// this host's own `handle` ever received, proving the event really
    /// is produced and really does reach `AppLogic::handle`, not just a
    /// `String` a host has to wrap by hand.
    #[cfg(feature = "tui")]
    struct CopyConfirmingHost {
        editor: EditorWidget,
        copied: Vec<String>,
    }

    #[cfg(feature = "tui")]
    impl CopyConfirmingHost {
        fn drive_copy(
            &mut self,
            backend: &mut dyn crate::backend::Backend,
            f: impl FnOnce(&mut EditorWidget),
        ) {
            use crate::runner::AppLogic as _;
            f(&mut self.editor);
            if let Some(event) = self.editor.take_copied_event() {
                self.handle(event, backend);
            }
        }
    }

    #[cfg(feature = "tui")]
    impl crate::runner::AppLogic for CopyConfirmingHost {
        type AreaId = ();

        fn render(&self, _backend: &mut dyn crate::backend::Backend, _area: ()) {}

        fn handle(
            &mut self,
            event: UiEvent,
            _backend: &mut dyn crate::backend::Backend,
        ) -> crate::runner::Reaction {
            match event {
                UiEvent::TextCopied(text) => {
                    self.copied.push(text);
                    crate::runner::Reaction::Redraw
                }
                _ => crate::runner::Reaction::Continue,
            }
        }
    }

    #[cfg(feature = "tui")]
    #[test]
    fn take_copied_event_dispatches_text_copied_through_an_app_logic_host() {
        let mut host = CopyConfirmingHost {
            editor: EditorWidget::vscode("e", "hello world"),
            copied: Vec::new(),
        };
        let mut backend = crate::tui::TuiBackend::new();

        host.drive_copy(&mut backend, |ed| {
            if let Some(mut view) = ed.session_view_mut() {
                view.set_selections(Selections::single(Selection::new(
                    Pos::new(0, 0),
                    Pos::new(0, 5),
                )));
            }
            assert!(ed.copy());
        });
        assert_eq!(
            host.copied,
            vec!["hello".to_string()],
            "copy() must reach the host's own AppLogic::handle as a real \
             UiEvent::TextCopied, exactly as the runtime's own Ctrl-C \
             interception reaches a plain text field's host"
        );

        host.drive_copy(&mut backend, |ed| {
            if let Some(mut view) = ed.session_view_mut() {
                view.set_selections(Selections::single(Selection::new(
                    Pos::new(0, 6),
                    Pos::new(0, 11),
                )));
            }
            assert!(ed.cut());
        });
        assert_eq!(
            host.copied,
            vec!["hello".to_string(), "world".to_string()],
            "cut() dispatches TextCopied the same way"
        );
    }

    #[test]
    fn clipboard_paste_input_inserts_as_one_undo_step_in_vscode_mode() {
        let mut ed = EditorWidget::vscode("e", "hello world");
        ed.update(EditorInput::paste("XX".to_string()));
        assert_eq!(ed.text(), "XXhello world");
        assert!(ed.undo(), "the paste undoes as one step");
        assert_eq!(ed.text(), "hello world");
    }

    #[test]
    fn clipboard_paste_input_inserts_in_vim_normal_mode() {
        let mut ed = EditorWidget::vim("e", "hello world");
        ed.update(EditorInput::paste("XX".to_string()));
        assert_eq!(ed.text(), "XXhello world");
        assert!(ed.undo(), "the paste undoes as one step");
        assert_eq!(ed.text(), "hello world");
    }

    #[test]
    fn clipboard_paste_input_inserts_in_vim_insert_mode_without_closing_the_session() {
        let mut ed = EditorWidget::vim("e", "hello world");
        ed.update(key('i'));
        assert_eq!(ed.mode_label(), "Insert");
        ed.update(EditorInput::paste("XX".to_string()));
        assert_eq!(ed.text(), "XXhello world");
        assert_eq!(
            ed.mode_label(),
            "Insert",
            "an external paste mid-Insert-session doesn't close vim's own undo group"
        );
    }

    #[test]
    fn clipboard_paste_input_replaces_an_active_selection() {
        let mut ed = EditorWidget::vscode("e", "one two");
        if let Some(mut view) = ed.session_view_mut() {
            view.set_selections(Selections::single(Selection::new(
                Pos::new(0, 0),
                Pos::new(0, 3),
            )));
        }
        ed.update(EditorInput::paste("ZZ".to_string()));
        assert_eq!(
            ed.text(),
            "ZZ two",
            "the paste replaces the selection first"
        );
    }

    #[test]
    fn clipboard_paste_input_while_the_colon_prompt_is_open_types_into_the_prompt() {
        let mut ed = EditorWidget::vim("e", "hello world");
        ed.open_command_line();
        ed.update(EditorInput::paste("s/hello/bye".to_string()));
        assert_eq!(
            ed.prompt_input().as_deref(),
            Some("s/hello/bye"),
            "a paste while the prompt is open must type into it, not the buffer"
        );
        assert_eq!(
            ed.text(),
            "hello world",
            "the document itself must be untouched"
        );
        // Enter still submits the pasted command line normally.
        ed.update(EditorInput::key(
            Key::Named(NamedKey::Enter),
            Modifiers::default(),
        ));
        assert_eq!(ed.text(), "bye world");
    }

    #[test]
    fn clipboard_paste_input_while_a_prompt_is_open_drops_embedded_newlines() {
        let mut ed = EditorWidget::vim("e", "hello");
        ed.open_search(true);
        ed.update(EditorInput::paste("a\nb\r\nc".to_string()));
        assert_eq!(ed.prompt_input().as_deref(), Some("abc"));
    }

    #[test]
    fn input_for_maps_clipboard_paste_to_paste_input_while_focused_only() {
        let id = WidgetId::new("e");
        let event = UiEvent::ClipboardPaste("hi".to_string());
        assert_eq!(
            input_for(id, true, &event, 0),
            Some(InputKind::Paste("hi".to_string()))
        );
        assert_eq!(
            input_for(id, false, &event, 0),
            None,
            "paste is focus-routed, like every other keyboard input"
        );
    }

    #[test]
    fn paste_replaces_an_active_selection_as_one_undo_step() {
        let mut ed = EditorWidget::vim("e", "one two");
        if let Some(mut view) = ed.session_view_mut() {
            view.set_selections(Selections::single(Selection::new(
                Pos::new(0, 0),
                Pos::new(0, 3),
            )));
        }
        assert!(ed.cut());
        assert_eq!(ed.text(), " two");

        if let Some(mut view) = ed.session_view_mut() {
            view.set_selections(Selections::single(Selection::new(
                Pos::new(0, 1),
                Pos::new(0, 4),
            )));
        }
        assert!(ed.paste());
        assert_eq!(
            ed.text(),
            " one",
            "paste deletes the selection before inserting"
        );
        assert!(ed.undo(), "the delete and insert undo together");
        assert_eq!(ed.text(), " two");
    }

    #[test]
    fn find_selects_the_next_match_and_find_next_repeats_it() {
        let mut ed = EditorWidget::vim("e", "one two one two");
        assert!(ed.find("two", true));
        assert_eq!(ed.selected_text().map(|(t, _)| t), Some("two".to_string()));
        assert_eq!(
            ed.selections().map(|s| s.primary().range().start),
            Some(Pos::new(0, 4))
        );

        // From the match it just selected, `find_next` lands on the
        // second "two" rather than re-matching the same one.
        assert!(ed.find_next());
        assert_eq!(
            ed.selections().map(|s| s.primary().range().start),
            Some(Pos::new(0, 12))
        );

        // Wrapping forward from there lands back on the first match.
        assert!(ed.find_next());
        assert_eq!(
            ed.selections().map(|s| s.primary().range().start),
            Some(Pos::new(0, 4))
        );
    }

    #[test]
    fn find_prev_repeats_the_last_find_backward_without_changing_its_direction() {
        let mut ed = EditorWidget::vim("e", "one two one two");
        assert!(ed.find("two", true));
        assert_eq!(
            ed.selections().map(|s| s.primary().range().start),
            Some(Pos::new(0, 4))
        );

        assert!(ed.find_prev());
        assert_eq!(
            ed.selections().map(|s| s.primary().range().start),
            Some(Pos::new(0, 12))
        );

        // `find_next` still repeats forward — `find_prev` only reversed
        // this one lookup, not the remembered direction.
        assert!(ed.find_next());
        assert_eq!(
            ed.selections().map(|s| s.primary().range().start),
            Some(Pos::new(0, 4))
        );
    }

    #[test]
    fn find_reports_false_and_leaves_the_selection_for_no_match() {
        let mut ed = EditorWidget::vim("e", "one two");
        let before = ed.selections().map(|s| *s.primary());
        assert!(!ed.find("xyz", true));
        assert_eq!(ed.selections().map(|s| *s.primary()), before);
    }

    #[test]
    fn find_works_independent_of_the_active_keymap() {
        // `VsCodeKeymap` has no native `/`/`?` search grammar
        // (`Keymap::host_may_open_prompt`'s default), so this only
        // passes if `find` drives the document directly rather than
        // through the keymap's own prompt submission.
        let mut ed = EditorWidget::vscode("e", "one two one two");
        assert!(ed.find("two", true));
        assert_eq!(ed.selected_text().map(|(t, _)| t), Some("two".to_string()));
    }

    #[test]
    fn replace_swaps_the_primary_selection_as_one_undo_step() {
        let mut ed = EditorWidget::vim("e", "one two");
        assert!(ed.find("two", true));
        assert!(ed.replace("three"));
        assert_eq!(ed.text(), "one three");
        assert!(ed.undo());
        assert_eq!(ed.text(), "one two");
    }

    #[test]
    fn replace_is_a_no_op_with_a_bare_cursor() {
        let mut ed = EditorWidget::vim("e", "one two");
        assert!(!ed.replace("x"), "a bare cursor has nothing to replace");
        assert_eq!(ed.text(), "one two");
    }

    #[test]
    fn replace_all_rewrites_every_match_as_one_undo_step() {
        let mut ed = EditorWidget::vim("e", "a cat sat on a mat");
        let count = ed.replace_all("at", "og");
        assert_eq!(count, 3);
        assert_eq!(ed.text(), "a cog sog on a mog");
        assert!(ed.undo(), "every replacement undoes in one step");
        assert_eq!(ed.text(), "a cat sat on a mat");
    }

    #[test]
    fn replace_all_reports_zero_for_no_match() {
        let mut ed = EditorWidget::vim("e", "one two");
        assert_eq!(ed.replace_all("xyz", "q"), 0);
        assert_eq!(ed.text(), "one two");
    }

    #[test]
    fn insert_at_cursor_inserts_as_one_undo_step_independent_of_the_keymap() {
        let mut ed = EditorWidget::vim("e", "one two");
        assert!(ed.insert_at_cursor("zero "));
        assert_eq!(ed.text(), "zero one two");
        assert!(ed.undo());
        assert_eq!(ed.text(), "one two");
    }

    #[test]
    fn reveal_scrolls_to_a_position_without_moving_the_selection() {
        let mut ed = EditorWidget::vim("e", &"line\n".repeat(50));
        ed.set_viewport_size(5, 20);
        let before = ed.selections().map(|s| *s.primary());
        ed.reveal(40, 0);
        assert_eq!(
            ed.selections().map(|s| *s.primary()),
            before,
            "reveal must not move the cursor/selection"
        );
        let top = ed.session_view().map(|v| v.scroll_top()).unwrap_or(0);
        assert!(top > 0, "reveal should have scrolled line 40 into view");
    }

    #[test]
    fn run_command_dispatches_every_neutral_action_and_falls_back_to_the_keymap() {
        let mut ed = EditorWidget::vim("e", "one two one");
        assert!(ed.find("two", true));
        assert!(ed.run_command("find.next", &[]));
        assert_eq!(
            ed.selections().map(|s| s.primary().range().start),
            Some(Pos::new(0, 4))
        );

        assert!(ed.run_command("select_all", &[]));
        assert_eq!(
            ed.selected_text().map(|(t, _)| t),
            Some("one two one".into())
        );
        assert!(
            !ed.run_command("undo", &[]),
            "select_all made no edit to undo"
        );

        assert_eq!(ed.keymap_name(), "vim");
        assert!(
            ed.run_command("keymap.toggle", &[]),
            "an unrecognised neutral id falls back to apply_keymap_command"
        );
        assert_eq!(ed.keymap_name(), "vscode");

        assert!(!ed.run_command("not.a.real.command", &[]));
    }

    #[test]
    fn handle_ui_event_routes_a_key_the_same_as_update() {
        let mut ed = EditorWidget::vim("e", "hello");
        ed.update(key('i'));
        let rect = Rect::new(0.0, 0.0, 40.0, 10.0);
        ed.handle_ui_event(&UiEvent::CharTyped('x'), rect, true);
        assert_eq!(ed.text(), "xhello");
    }

    /// A raw `UiEvent::MouseDown` inside `rect` resolves through the
    /// `Editor` primitive's own `Interactive::handle` — the same
    /// translation a `View`/`FrameTree` host's runtime performs before
    /// `EditorWidget::update` ever sees an `EditorInput` — and places the
    /// cursor where it landed, with no `UiEvent::Editor` of the host's
    /// own construction required.
    #[test]
    fn handle_ui_event_translates_a_raw_mouse_down_into_a_placed_cursor() {
        let mut ed = EditorWidget::vscode("e", "hello world\nsecond line").with_line_numbers(false);
        ed.set_viewport_size(10, 40);
        let rect = Rect::new(0.0, 0.0, 40.0, 10.0);

        // No line-number gutter here, so column 7 on row 1 (buffer line
        // 1) lands directly on `"second line"`'s `'l'` in `"line"`.
        ed.handle_ui_event(
            &UiEvent::MouseDown {
                widget: None,
                button: crate::MouseButton::Left,
                position: crate::event::Point::new(7.0, 1.0),
                modifiers: Modifiers::default(),
            },
            rect,
            true,
        );
        let primary = *ed.selections().expect("view").primary();
        assert_eq!(primary.head, Pos::new(1, 7));
    }

    /// A raw `UiEvent::Scroll` inside `rect` reaches the session the same
    /// way, scrolling it without any pointer press first.
    #[test]
    fn handle_ui_event_translates_a_raw_wheel_scroll() {
        let lines = (0..40).map(|n| format!("line{n}")).collect::<Vec<_>>();
        let mut ed = EditorWidget::vscode("e", &lines.join("\n"));
        ed.set_viewport_size(5, 40);
        let rect = Rect::new(0.0, 0.0, 40.0, 5.0);

        ed.handle_ui_event(
            &UiEvent::Scroll {
                widget: None,
                delta: crate::ScrollDelta { x: 0.0, y: -1.0 },
                position: crate::event::Point::new(2.0, 2.0),
            },
            rect,
            true,
        );
        let top = ed.session_view().expect("view").scroll_top();
        assert_eq!(top, 3, "a wheel notch should scroll the session by 3 lines");
    }

    /// `translate_input` is the one translation step a host with its own
    /// generic native-leaf pointer routing still needs — a `UiEvent::Editor`
    /// already addressed to this widget's own id needs no hit-testing,
    /// unlike `handle_ui_event`'s raw-pointer leg above. A left-button
    /// press on a `BufferPos` hit becomes a `Place` input that moves the
    /// cursor there.
    #[test]
    fn translate_input_resolves_an_editor_pointer_event_into_a_place() {
        let mut ed = EditorWidget::vscode("e", "hello world");
        let input = ed
            .translate_input(&UiEvent::Editor(
                ed.id(),
                EditorEvent::Pointer {
                    hit: EditorHit::BufferPos { line: 0, col: 6 },
                    col: 6,
                    kind: PointerKind::Down(crate::MouseButton::Left),
                    mods: Modifiers::default(),
                },
            ))
            .expect("a pointer press on this widget's own id translates");
        ed.update(input);
        let primary = *ed.selections().expect("view").primary();
        assert_eq!(primary.head, Pos::new(0, 6));
    }

    /// `translate_input` returns `None` for a `UiEvent::Editor` addressed
    /// to a different widget — the generic routing resolved the gesture
    /// to some other node, not this session's to consume.
    #[test]
    fn translate_input_ignores_an_editor_event_for_another_id() {
        let ed = EditorWidget::vscode("e", "hello");
        let other = WidgetId::new("some-other-editor");
        assert_ne!(other, ed.id());
        let input = ed.translate_input(&UiEvent::Editor(
            other,
            EditorEvent::Wheel {
                dx: 0.0,
                dy: 1.0,
                mods: Modifiers::default(),
            },
        ));
        assert!(input.is_none());
    }

    #[test]
    fn handle_ui_event_ignores_an_unfocused_key() {
        let mut ed = EditorWidget::vim("e", "hello");
        let rect = Rect::new(0.0, 0.0, 40.0, 10.0);
        ed.handle_ui_event(&UiEvent::CharTyped('x'), rect, false);
        assert_eq!(
            ed.text(),
            "hello",
            "an unfocused key must not reach the editor"
        );
    }

    #[test]
    fn copy_cut_use_vim_visual_minds_inclusive_head() {
        // `v` then `4l` over "hello" selects every character of it: the
        // engine's `head` lands on the final `o`, inclusive — not one
        // column short of it the way `Selection::range`'s half-open
        // convention would read it.
        let mut ed = EditorWidget::vim("e", "hello");
        for c in "v4l".chars() {
            ed.update(key(c));
        }
        assert_eq!(ed.mode_label(), "Visual");
        assert!(ed.copy());
        assert_eq!(
            ed.clipboard(),
            Some(("hello".to_string(), false)),
            "copy must include the inclusive head's own character"
        );
        assert!(ed.cut());
        assert_eq!(
            ed.text(),
            "",
            "cut must remove the inclusive head's own character too"
        );
    }

    #[test]
    fn copy_cut_use_vim_visual_lines_whole_line_span() {
        // `V` selects line 0 in full as soon as it's pressed — Visual-line
        // mode, whose span is always whole lines, never a partial one.
        let mut ed = EditorWidget::vim("e", "one\ntwo\nthree");
        ed.update(key('V'));
        assert_eq!(ed.mode_label(), "VisualLine");
        assert!(ed.copy());
        assert_eq!(
            ed.clipboard(),
            Some(("one\n".to_string(), true)),
            "a linewise copy always ends in \\n, vim's own register convention"
        );
        assert!(ed.cut());
        assert_eq!(
            ed.text(),
            "two\nthree",
            "cut removes the whole line, not a partial one"
        );
    }

    /// A vim widget over `text` with line `line` selected by real `j`/`V`
    /// keys and `clip` on its clipboard.
    fn vim_line_selected(text: &str, line: usize, clip: (&str, bool)) -> EditorWidget {
        let mut ed = EditorWidget::vim("e", text);
        *ed.clipboard.borrow_mut() = Some((clip.0.to_string(), clip.1));
        for _ in 0..line {
            ed.update(key('j'));
        }
        ed.update(key('V'));
        assert_eq!(ed.mode_label(), "VisualLine");
        ed
    }

    #[test]
    fn paste_charwise_over_visual_line_replaces_the_line_in_place() {
        let mut ed = vim_line_selected("one\ntwo\nthree", 1, ("X", false));
        assert!(ed.paste());
        assert_eq!(ed.text(), "one\nX\nthree", "middle line");

        let mut ed = vim_line_selected("one\ntwo", 1, ("X", false));
        assert!(ed.paste());
        assert_eq!(ed.text(), "one\nX", "last line");
    }

    #[test]
    fn paste_linewise_over_visual_line_replaces_the_line_in_place() {
        let mut ed = vim_line_selected("one\ntwo\nthree", 1, ("x\n", true));
        assert!(ed.paste());
        assert_eq!(ed.text(), "one\nx\nthree", "middle line");

        let mut ed = vim_line_selected("one\ntwo", 1, ("x\n", true));
        assert!(ed.paste());
        assert_eq!(ed.text(), "one\nx", "last line");
        assert!(ed.undo(), "the replace undoes as one step");
        assert_eq!(ed.text(), "one\ntwo");
    }

    #[test]
    fn copy_in_visual_line_then_paste_over_another_line() {
        // A menu Copy in `V` followed by a menu Paste over another `V`
        // line — the flow that stores a line-wise entry and reads it back.
        let mut ed = EditorWidget::vim("e", "one\ntwo");
        ed.update(key('V'));
        assert!(ed.copy());
        ed.update(EditorInput::key(
            Key::Named(NamedKey::Escape),
            Modifiers::default(),
        ));
        ed.update(key('j'));
        ed.update(key('V'));
        assert!(ed.paste());
        assert_eq!(ed.text(), "one\none");
    }

    #[test]
    fn aliased_widgets_share_one_clipboard() {
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        let mut a = EditorWidget::vscode("a", "x y");
        let shared = a.shared_session();
        let doc_id = a.session_view().unwrap().document();
        let view_b = shared
            .borrow_mut()
            .new_view(doc_id, Box::new(VsCodeKeymap::new(Default::default())));
        let mut b = EditorWidget::from_shared_session("b", shared, view_b);

        // Copy "x" in a, then "y" in b, through the keymaps' own Ctrl+C.
        if let Some(mut view) = a.session_view_mut() {
            view.set_selections(Selections::single(Selection::new(
                Pos::new(0, 0),
                Pos::new(0, 1),
            )));
        }
        a.update(EditorInput::key(Key::Char('c'), ctrl));
        if let Some(mut view) = b.session_view_mut() {
            view.set_selections(Selections::single(Selection::new(
                Pos::new(0, 2),
                Pos::new(0, 3),
            )));
        }
        b.update(EditorInput::key(Key::Char('c'), ctrl));
        assert_eq!(a.clipboard(), Some(("y".to_string(), false)));

        // Ctrl+V in a pastes b's newer copy.
        a.place_cursor(0, 0, false);
        a.update(EditorInput::key(Key::Char('v'), ctrl));
        assert_eq!(a.text(), "yx y");

        // The menu path shares it too: a's copy() feeds b's paste().
        if let Some(mut view) = a.session_view_mut() {
            view.set_selections(Selections::single(Selection::new(
                Pos::new(0, 1),
                Pos::new(0, 2),
            )));
        }
        assert!(a.copy());
        b.place_cursor(0, 0, false);
        assert!(b.paste());
        assert_eq!(b.text(), "xyx y");

        // A separate session keeps its own clipboard.
        let c = EditorWidget::vscode("c", "");
        assert_eq!(c.clipboard(), None);
    }

    #[test]
    fn copy_cut_use_vim_visual_blocks_per_row_columns() {
        // Ctrl-V enters Visual-block at (0, 0); `j` extends it down one
        // row, keeping the column — a one-column, two-row block over the
        // first character of each of the first two lines.
        let mut ed = EditorWidget::vim("e", "ab\ncd\nef");
        ed.update(EditorInput::key(
            Key::Char('v'),
            Modifiers {
                ctrl: true,
                ..Modifiers::default()
            },
        ));
        ed.update(key('j'));
        assert_eq!(ed.mode_label(), "VisualBlock");
        assert!(ed.copy());
        assert_eq!(
            ed.clipboard(),
            Some(("a\nc".to_string(), false)),
            "each row's own inclusive-column slice, newline-joined"
        );
        assert!(ed.cut());
        assert_eq!(
            ed.text(),
            "b\nd\nef",
            "cut removes each row's own selected column, not the whole row"
        );
    }

    #[test]
    fn new_with_startup_keymap_resolves_vim_and_falls_back_to_vscode() {
        let vim = EditorWidget::new_with_startup_keymap("e", "hi", "vim");
        assert_eq!(vim.keymap_name(), "vim");

        let vscode = EditorWidget::new_with_startup_keymap("e", "hi", "vscode");
        assert_eq!(vscode.keymap_name(), "vscode");

        // An unrecognised/unset value falls back to the app's default
        // (`vscode`, this method's built-in one) rather than vim.
        let unset = EditorWidget::new_with_startup_keymap("e", "hi", "");
        assert_eq!(unset.keymap_name(), "vscode");
    }

    #[test]
    fn apply_keymap_command_toggles_between_vim_and_vscode() {
        let mut ed = EditorWidget::vim("e", "hi");
        assert_eq!(
            ed.apply_keymap_command("keymap.toggle", &[]),
            Some("vscode")
        );
        assert_eq!(ed.keymap_name(), "vscode");
        assert_eq!(ed.apply_keymap_command("keymap.toggle", &[]), Some("vim"));
        assert_eq!(ed.keymap_name(), "vim");
    }

    #[test]
    fn apply_keymap_command_sets_by_name_and_queries_without_switching() {
        let mut ed = EditorWidget::vim("e", "hi");
        assert_eq!(
            ed.apply_keymap_command("keymap.set", &["vscode".to_string()]),
            Some("vscode")
        );
        assert_eq!(ed.keymap_name(), "vscode");
        assert_eq!(
            ed.apply_keymap_command("keymap.set", &[]),
            Some("vscode"),
            "a bare keymap.set queries the current keymap without switching"
        );
        assert_eq!(ed.keymap_name(), "vscode", "query never switches");
        assert_eq!(ed.message(), Some("keymap=vscode"), "query reports");
    }

    #[test]
    fn keymap_indicator_shows_the_keymap_and_vim_mode() {
        let mut ed = EditorWidget::vim("e", "hi");
        assert_eq!(ed.keymap_indicator(), "[vim] -- Normal --");
        ed.update(key('i'));
        assert_eq!(ed.keymap_indicator(), "[vim] -- Insert --");
        let ed = EditorWidget::vscode("e", "hi");
        assert_eq!(ed.keymap_indicator(), "[vscode]");
    }

    #[test]
    fn apply_keymap_command_defers_an_unknown_keymap_name_to_the_app() {
        let mut ed = EditorWidget::vim("e", "hi");
        assert_eq!(
            ed.apply_keymap_command("keymap.set", &["excel".to_string()]),
            None,
            "a third keymap name isn't one of this widget's built-ins"
        );
        assert_eq!(ed.keymap_name(), "vim", "nothing switched");
    }

    #[test]
    fn apply_view_option_command_toggles_sets_and_queries_the_gutter() {
        let mut ed = EditorWidget::vim("e", "hi");
        assert!(ed.line_numbers(), "shown by default");

        assert_eq!(
            ed.apply_view_option_command("w", &[]),
            None,
            "a non-view-option id is left for the app"
        );

        assert_eq!(
            ed.apply_view_option_command("view.number", &["false".to_string()]),
            Some(false)
        );
        assert!(!ed.line_numbers());

        assert_eq!(
            ed.apply_view_option_command("view.number", &["toggle".to_string()]),
            Some(true)
        );
        assert!(ed.line_numbers());

        assert_eq!(
            ed.apply_view_option_command("view.number", &[]),
            Some(true),
            "a query reports the current value and switches nothing"
        );
        assert!(ed.line_numbers(), "query must not have changed it");
        assert_eq!(ed.message(), Some("number"));

        ed.apply_view_option_command("view.number", &["false".to_string()]);
        ed.apply_view_option_command("view.number", &[]);
        assert_eq!(ed.message(), Some("nonumber"));
    }

    #[test]
    fn apply_view_option_command_toggles_sets_and_queries_wrap() {
        let mut ed = EditorWidget::vim("e", "hi");
        assert!(!view_wrap(&ed), "off by default");

        assert_eq!(
            ed.apply_view_option_command("view.wrap", &["true".to_string()]),
            Some(true)
        );
        assert!(view_wrap(&ed));
        assert_eq!(ed.apply_view_option_command("view.wrap", &[]), Some(true));
        assert_eq!(ed.message(), Some("wrap"));

        assert_eq!(
            ed.apply_view_option_command("view.wrap", &["toggle".to_string()]),
            Some(false)
        );
        assert!(!view_wrap(&ed));
        ed.apply_view_option_command("view.wrap", &[]);
        assert_eq!(ed.message(), Some("nowrap"));
    }

    /// `:set nonumber`/`:set number` through the `:` prompt apply right
    /// away to this widget's own gutter — unlike `keymap`, which the app
    /// must apply itself — and still report through
    /// [`EditorWidget::take_host_commands`] exactly once per submitted
    /// line, so a host mirroring the setting onto its other editors
    /// doesn't see it twice.
    #[test]
    fn set_number_ex_command_hides_and_shows_the_gutter_and_reports_once() {
        let mut ed = EditorWidget::vim("e", "hi");
        assert!(ed.line_numbers());

        let effects = ed.run_command_line(":set nonumber");
        assert!(!ed.line_numbers());
        assert!(
            effects.is_empty(),
            "the command is fully handled, nothing left unhandled: {effects:?}"
        );
        assert_eq!(
            ed.take_host_commands(),
            vec![("view.number".to_string(), vec!["false".to_string()])]
        );
        assert_eq!(
            ed.take_host_commands(),
            Vec::new(),
            "draining again reports nothing new"
        );

        ed.run_command_line(":set number");
        assert!(ed.line_numbers());
    }

    /// `:set wrap` applies to [`crate::View::wrap`] through the same
    /// path, and an unknown option typed alongside it still falls
    /// through to `E518` untouched.
    #[test]
    fn set_wrap_ex_command_changes_the_view_and_an_unknown_option_still_errors() {
        let mut ed = EditorWidget::vim("e", "hi");
        assert!(!view_wrap(&ed));
        ed.run_command_line(":set wrap bogusoption");
        assert!(view_wrap(&ed));
        assert_eq!(ed.message(), Some("E518: Unknown option: bogusoption"));
        assert_eq!(
            ed.take_host_commands(),
            vec![("view.wrap".to_string(), vec!["true".to_string()])]
        );
    }

    #[test]
    fn apply_keymap_command_ignores_a_non_keymap_command() {
        let mut ed = EditorWidget::vim("e", "hi");
        assert_eq!(ed.apply_keymap_command("w", &[]), None);
    }

    #[test]
    fn with_command_line_false_disables_the_auto_trigger_but_not_the_api() {
        let mut ed = EditorWidget::vim("e", "foo").with_command_line(false);
        ed.update(key(':'));
        assert_eq!(ed.prompt_kind(), None, "the built-in trigger is off");
        ed.open_command_line();
        assert_eq!(ed.prompt_kind(), Some(PromptKind::Command));
    }

    #[test]
    fn a_click_between_a_mappings_keys_drops_the_pending_chord() {
        // `gw` is mapped to `:d` (delete the cursor's line). Pressing `g`
        // alone leaves it a strict prefix -- `Resolution::Pending` -- so
        // it never reaches the vim engine at all; it only sits in the
        // session's own pending chord buffer waiting for a second key.
        let mut ed = EditorWidget::vim("e", "line one\nline two");
        ed.run_command_line(":map n gw :d");
        ed.update(key('g'));
        assert_eq!(
            ed.text(),
            "line one\nline two",
            "g alone must not have run anything yet"
        );

        // A click moves the cursor to the second line without ever
        // going through `dispatch_key`. It must drop the buffered `g`:
        // completing it with `w` afterwards is two unrelated key
        // presses with a pointer action in between, not the `gw` chord.
        ed.update(EditorInput::place(1, 0, false));
        ed.update(key('w'));
        assert_eq!(
            ed.text(),
            "line one\nline two",
            "the stale g must not combine with the later w to run :d \
             against whatever line the click landed on"
        );
    }

    #[test]
    fn switching_keymap_mid_chord_drops_the_pending_chord() {
        // Same `gw` mapping, but the chord is interrupted by a keymap
        // switch instead of a click: the buffered `g` was resolved
        // against vim's own Normal mode, and must not survive into a
        // keymap that never saw it pressed.
        let mut ed = EditorWidget::vim("e", "line one\nline two");
        ed.run_command_line(":map n gw :d");
        ed.update(key('g'));
        ed.set_keymap(Box::new(VimKeymap::new(Default::default())));
        ed.update(key('w'));
        assert_eq!(
            ed.text(),
            "line one\nline two",
            "the stale g must not combine with w across a keymap swap"
        );
    }

    #[test]
    fn mappings_text_round_trips_through_set_mappings_text() {
        let mut ed = EditorWidget::vim("e", "line one\nline two");
        ed.run_command_line(":map n gw :d");
        assert_eq!(ed.mappings_text(), "n gw :d\n");

        // A host's `:Keymaps` save handler hands the edited buffer back
        // here; the new table takes over immediately, including for a
        // chord already registered under the old one.
        ed.set_mappings_text("n K :d\n").unwrap();
        assert_eq!(ed.mappings_text(), "n K :d\n");
        ed.update(key('g'));
        ed.update(key('w'));
        assert_eq!(
            ed.text(),
            "line one\nline two",
            "gw is no longer mapped once the table was replaced"
        );
        ed.update(key('K'));
        assert_eq!(ed.text(), "line two", "K now runs :d instead");
    }

    #[test]
    fn set_mappings_text_rejects_a_malformed_line_and_keeps_the_old_table() {
        let mut ed = EditorWidget::vim("e", "line one");
        ed.run_command_line(":map n K :d");
        let err = ed
            .set_mappings_text("not a valid mapping line")
            .unwrap_err();
        assert_eq!(err.len(), 1, "one error for the one malformed line");
        assert_eq!(
            ed.mappings_text(),
            "n K :d\n",
            "a rejected buffer must not clobber the table it was loaded against"
        );
    }

    fn decoration_range(a: (usize, usize), b: (usize, usize)) -> Range {
        Range::new(Pos::new(a.0, a.1), Pos::new(b.0, b.1))
    }

    #[test]
    fn take_last_edits_reports_the_edits_the_decoration_sync_drained() {
        // The widget drains the session's own last-edits buffer after
        // every input to shift its decorations; a host mirroring the
        // document still sees each edit, once, through the widget.
        let mut ed = EditorWidget::vscode("e", "");
        ed.update(key('h'));
        ed.update(key('i'));
        let edits = ed.take_last_edits();
        assert_eq!(
            edits,
            vec![
                Edit::insert(Pos::new(0, 0), "h"),
                Edit::insert(Pos::new(0, 1), "i"),
            ]
        );
        assert!(!ed.take_last_edits_overflowed());
        assert!(ed.take_last_edits().is_empty(), "a second drain is empty");
    }

    #[test]
    fn decorations_paint_through_the_descriptor_and_shift_with_an_edit_above_them() {
        let mut ed = EditorWidget::vim("e", "fn main() {\n    let bad = 1;\n    let ok = 2;\n}");
        ed.decorations_mut().diagnostics.insert(
            decoration_range((1, 8), (1, 11)),
            quadraui_editor::Diagnostic {
                severity: EdDiagnosticSeverity::Error,
                message: "unused".into(),
            },
        );
        ed.decorations_mut().gutter_signs.insert(
            decoration_range((2, 0), (3, 0)),
            quadraui_editor::GutterSign {
                status: EdGitLineStatus::Modified,
            },
        );
        // The cursor sits on line 0's `{`; `Editor::bracket_match_positions`
        // is a pure function of it, recomputed fresh every descriptor.
        ed.update(EditorInput::place(0, 10, false));

        let before = ed.descriptor(Rect::new(0.0, 0.0, 80.0, 10.0));
        assert_eq!(
            before.diagnostic_gutter.get(&1),
            Some(&DiagnosticSeverity::Error)
        );
        assert!(!before.lines[1].diagnostics.is_empty());
        assert_eq!(before.lines[2].git_diff, Some(GitLineStatus::Modified));
        assert_eq!(before.bracket_match_positions, vec![(0, 10), (3, 0)]);

        // vim `O` opens a new, empty line above the cursor's own line
        // (line 0) — every line below, and every decoration anchored to
        // one, shifts down by one.
        ed.update(key('O'));
        press(&mut ed, NamedKey::Escape);
        ed.update(EditorInput::place(1, 10, false));

        let after = ed.descriptor(Rect::new(0.0, 0.0, 80.0, 10.0));
        assert_eq!(
            after.diagnostic_gutter.get(&1),
            None,
            "the diagnostic is no longer on the line it started on"
        );
        assert_eq!(
            after.diagnostic_gutter.get(&2),
            Some(&DiagnosticSeverity::Error),
            "it shifted down with the text it was anchored to"
        );
        assert!(!after.lines[2].diagnostics.is_empty());
        assert_eq!(after.lines[3].git_diff, Some(GitLineStatus::Modified));
        assert_eq!(after.bracket_match_positions, vec![(1, 10), (4, 0)]);
    }

    /// `indent_width`/`set_indent_width` round-trip, and a non-zero width
    /// makes a doubly-indented line's `indent_guides` non-empty — see
    /// `quadraui_editor::decorations::indent_guides::for_line`'s own doc
    /// for why a single indent level draws no guide yet.
    /// `set_annotation` on a line that already has one replaces it, and
    /// leaves other lines' annotations alone.
    #[test]
    fn set_annotation_replaces_the_same_lines_entry_only() {
        let mut ed = EditorWidget::vim("e", "one\ntwo");
        ed.set_annotation(0, "alice".to_string());
        ed.set_annotation(1, "carol".to_string());
        let bob = ed.set_annotation(0, "bob".to_string());
        let mut entries: Vec<(usize, String)> = ed
            .decorations()
            .blame
            .iter()
            .map(|(_, r, t)| (r.start.line, t.clone()))
            .collect();
        entries.sort();
        assert_eq!(
            entries,
            vec![(0, "bob".to_string()), (1, "carol".to_string())]
        );
        assert_eq!(ed.decorations().blame.get(bob).unwrap().1, "bob");
    }

    /// `bracket_match` answers in buffer positions for the pair under the
    /// primary cursor, and `None` off any bracket.
    #[test]
    fn bracket_match_reports_the_buffer_pair_under_the_cursor() {
        let mut ed = EditorWidget::vim("e", "fn f() {\n}");
        assert_eq!(ed.bracket_match(), None, "cursor starts on `f`");
        ed.update(EditorInput::place(0, 7, false));
        assert_eq!(ed.bracket_match(), Some((Pos::new(0, 7), Pos::new(1, 0))));
    }

    #[test]
    fn set_indent_width_drives_the_descriptors_indent_guides() {
        let mut ed = EditorWidget::vim("e", "fn main() {\n        let x = 1;\n}");
        assert_eq!(ed.indent_width(), 0, "no guides by default");
        assert!(ed.descriptor(Rect::new(0.0, 0.0, 80.0, 10.0)).lines[1]
            .indent_guides
            .is_empty());

        ed.set_indent_width(4);
        assert_eq!(ed.indent_width(), 4);
        assert_eq!(
            ed.descriptor(Rect::new(0.0, 0.0, 80.0, 10.0)).lines[1].indent_guides,
            vec![4]
        );
    }

    #[test]
    fn vim_read_only_refuses_delete_paste_and_undo_but_keeps_navigation_and_copy() {
        let mut ed = EditorWidget::vim("e", "one\ntwo\nthree");
        ed.set_read_only(true);

        // `:d` (ex delete): refused, with a message, and the text stands.
        ed.open_command_line();
        ed.update(key('d'));
        press(&mut ed, NamedKey::Enter);
        assert_eq!(ed.text(), "one\ntwo\nthree");
        assert_eq!(ed.message(), Some(EditorWidget::READ_ONLY_MESSAGE));

        // Paste: refused, same message, same text.
        ed.update(EditorInput::paste("xx".to_string()));
        assert_eq!(ed.text(), "one\ntwo\nthree");
        assert_eq!(ed.message(), Some(EditorWidget::READ_ONLY_MESSAGE));

        // `dd` (vim delete-line, keymap-driven): refused too, same as the
        // ex form above — no edit reaches the document either way.
        ed.update(key('d'));
        ed.update(key('d'));
        assert_eq!(ed.text(), "one\ntwo\nthree");

        // Undo: nothing to report, since nothing was ever actually
        // committed to undo.
        assert!(!ed.undo());
        assert_eq!(ed.text(), "one\ntwo\nthree");

        // Navigation, selection and copy still work unchanged.
        ed.update(key('l'));
        ed.update(key('l'));
        assert_eq!(ed.selections().unwrap().primary().head, Pos::new(0, 2));
        ed.update(key('v'));
        ed.update(key('l'));
        assert_eq!(ed.selected_text(), Some(("e".to_string(), false)));
        assert!(ed.copy());
    }

    #[test]
    fn vscode_read_only_refuses_delete_and_paste_but_keeps_navigation_and_copy() {
        let mut ed = EditorWidget::vscode("e", "one\ntwo\nthree");
        ed.set_read_only(true);

        // The built-in `:` prompt runs the same ex grammar regardless of
        // the active keymap — `Self::open_command_line` opens it with no
        // vim-only trigger key needed.
        ed.open_command_line();
        ed.update(key('d'));
        press(&mut ed, NamedKey::Enter);
        assert_eq!(ed.text(), "one\ntwo\nthree");
        assert_eq!(ed.message(), Some(EditorWidget::READ_ONLY_MESSAGE));

        ed.update(EditorInput::paste("xx".to_string()));
        assert_eq!(ed.text(), "one\ntwo\nthree");

        // VS Code's own Backspace, keymap-driven: refused too.
        ed.update(EditorInput::place(0, 1, false));
        press(&mut ed, NamedKey::Backspace);
        assert_eq!(ed.text(), "one\ntwo\nthree");

        // Navigation and copy still work unchanged.
        press(&mut ed, NamedKey::Right);
        assert_eq!(ed.selections().unwrap().primary().head, Pos::new(0, 1));
    }

    fn ctrl(c: char) -> EditorInput {
        EditorInput::key(
            Key::Char(c),
            Modifiers {
                ctrl: true,
                ..Modifiers::default()
            },
        )
    }

    #[test]
    fn vim_read_only_u_refuses_a_committed_set_text_instead_of_undoing_it() {
        // The normal read-only viewer pattern: `Self::set_text` always
        // commits an undo step, even while read-only. `u` must refuse
        // it rather than walk the document's own `Document::undo`
        // backward through that step and then keep going.
        let mut ed = EditorWidget::vim("e", "one");
        ed.set_read_only(true);
        ed.set_text("two\nthree");
        assert_eq!(ed.text(), "two\nthree");

        ed.update(key('u'));
        assert_eq!(
            ed.text(),
            "two\nthree",
            "u must refuse, not undo the content set_text committed"
        );
        assert_eq!(ed.message(), Some(EditorWidget::READ_ONLY_MESSAGE));

        // A second `u` must not keep walking the history backward either.
        ed.update(key('u'));
        assert_eq!(ed.text(), "two\nthree");
    }

    #[test]
    fn vscode_read_only_ctrl_z_refuses_a_committed_set_text_instead_of_undoing_it() {
        let mut ed = EditorWidget::vscode("e", "one");
        ed.set_read_only(true);
        ed.set_text("two\nthree");
        assert_eq!(ed.text(), "two\nthree");

        ed.update(ctrl('z'));
        assert_eq!(
            ed.text(),
            "two\nthree",
            "Ctrl-Z must refuse, not undo the content set_text committed"
        );
        assert_eq!(ed.message(), Some(EditorWidget::READ_ONLY_MESSAGE));
    }

    #[test]
    fn vim_read_only_ctrl_r_refuses_a_real_pending_redo_instead_of_applying_it() {
        // Build up real redo history while writable, then turn read-only
        // on with that redo still pending — the one case where the
        // guarded call's own effect (`Effect::Redo`) moves the document
        // *forward* rather than backward, the opposite of the usual `u`/
        // a plain edit.
        let mut ed = EditorWidget::vim("e", "one");
        ed.update(key('x'));
        assert_eq!(ed.text(), "ne");
        ed.update(key('u'));
        assert_eq!(ed.text(), "one");
        assert!(ed.can_redo());

        ed.set_read_only(true);
        ed.update(ctrl('r'));
        assert_eq!(
            ed.text(),
            "one",
            "Ctrl-R must refuse, not redo the pending change"
        );
        assert_eq!(ed.message(), Some(EditorWidget::READ_ONLY_MESSAGE));
        assert!(
            ed.can_redo(),
            "the pending redo must still be there for later"
        );
    }

    /// Three separate commits on `ed`, one `x` each, from "abcd".
    fn three_commits(ed: &mut EditorWidget) {
        for expected in ["bcd", "cd", "d"] {
            ed.update(key('x'));
            assert_eq!(ed.text(), expected);
        }
    }

    #[test]
    fn vim_read_only_u_refuses_a_further_undo_with_a_redo_already_pending() {
        // Undo once while writable, so a redo is already queued going
        // into the refused `u` — the guarded call is then a genuine
        // further step backward with real history left on both sides.
        let mut ed = EditorWidget::vim("e", "abcd");
        three_commits(&mut ed);
        ed.update(key('u'));
        assert_eq!(ed.text(), "cd");
        assert!(ed.can_redo());

        ed.set_read_only(true);
        ed.update(key('u'));
        assert_eq!(ed.text(), "cd", "u must refuse, not walk further back");
        assert_eq!(ed.message(), Some(EditorWidget::READ_ONLY_MESSAGE));
        ed.update(key('u'));
        assert_eq!(ed.text(), "cd", "a second u must not drift either");
        ed.update(key('3'));
        ed.update(key('u'));
        assert_eq!(ed.text(), "cd", "a counted u must refuse every step");
        ed.update(ctrl('r'));
        assert_eq!(ed.text(), "cd", "Ctrl-R must refuse too");

        // The history itself is untouched: back to writable, one undo
        // and one redo each still land exactly one step away.
        ed.set_read_only(false);
        ed.update(key('u'));
        assert_eq!(ed.text(), "bcd");
        ed.update(ctrl('r'));
        ed.update(ctrl('r'));
        assert_eq!(ed.text(), "d");
    }

    #[test]
    fn vscode_read_only_ctrl_z_refuses_a_further_undo_with_a_redo_already_pending() {
        let mut ed = EditorWidget::vscode("e", "abcd");
        ed.set_text("one");
        ed.set_text("two");
        ed.set_text("three");
        ed.update(ctrl('z'));
        assert_eq!(ed.text(), "two");
        assert!(ed.can_redo());

        ed.set_read_only(true);
        ed.update(ctrl('z'));
        assert_eq!(
            ed.text(),
            "two",
            "Ctrl-Z must refuse, not walk further back"
        );
        assert_eq!(ed.message(), Some(EditorWidget::READ_ONLY_MESSAGE));
        ed.update(ctrl('z'));
        assert_eq!(ed.text(), "two");

        ed.set_read_only(false);
        ed.update(ctrl('z'));
        assert_eq!(ed.text(), "one");
    }

    #[test]
    fn tree_history_read_only_u_and_edits_restore_the_exact_node() {
        let mut ed = EditorWidget::new_with_undo_kind(
            "e",
            "abcd",
            Box::new(VimKeymap::new(Default::default())),
            UndoKind::Tree,
        );
        three_commits(&mut ed);
        ed.update(key('u'));
        assert_eq!(ed.text(), "cd");

        ed.set_read_only(true);
        ed.update(key('u'));
        assert_eq!(ed.text(), "cd");
        ed.update(ctrl('r'));
        assert_eq!(ed.text(), "cd");
        ed.update(key('x'));
        assert_eq!(ed.text(), "cd");
        assert_eq!(ed.message(), Some(EditorWidget::READ_ONLY_MESSAGE));

        ed.set_read_only(false);
        ed.update(key('u'));
        assert_eq!(ed.text(), "bcd");
    }

    #[test]
    fn read_only_refusal_leaves_decorations_anchored_and_reports_no_edit() {
        // Same setup and edit as
        // `decorations_paint_through_the_descriptor_and_shift_with_an_edit_above_them`,
        // but read-only: the `O` must never reach the document, so
        // nothing shifts and no edit surfaces to a host mirroring it.
        let text = "fn main() {\n    let bad = 1;\n    let ok = 2;\n}";
        let mut ed = EditorWidget::vim("e", text);
        ed.decorations_mut().diagnostics.insert(
            decoration_range((1, 8), (1, 11)),
            quadraui_editor::Diagnostic {
                severity: EdDiagnosticSeverity::Error,
                message: "unused".into(),
            },
        );
        ed.decorations_mut().gutter_signs.insert(
            decoration_range((2, 0), (3, 0)),
            quadraui_editor::GutterSign {
                status: EdGitLineStatus::Modified,
            },
        );
        ed.set_read_only(true);
        ed.update(EditorInput::place(0, 10, false));

        ed.update(key('O'));
        assert_eq!(
            ed.text(),
            text,
            "the refused edit must not reach the document"
        );
        assert_eq!(ed.message(), Some(EditorWidget::READ_ONLY_MESSAGE));
        press(&mut ed, NamedKey::Escape);

        assert!(
            ed.take_last_edits().is_empty(),
            "a refused edit must not surface to a host mirroring the document"
        );

        let after = ed.descriptor(Rect::new(0.0, 0.0, 80.0, 10.0));
        assert_eq!(
            after.diagnostic_gutter.get(&1),
            Some(&DiagnosticSeverity::Error),
            "the diagnostic must stay anchored to its original line"
        );
        assert_eq!(
            after.lines[2].git_diff,
            Some(GitLineStatus::Modified),
            "the gutter sign must stay anchored to its original line"
        );
    }

    #[test]
    fn a_key_clears_the_previous_messages_the_next_one_does_not_replace() {
        let mut ed = EditorWidget::vim("e", "one");
        ed.set_read_only(true);
        ed.update(EditorInput::paste("x".to_string()));
        assert_eq!(ed.message(), Some(EditorWidget::READ_ONLY_MESSAGE));

        // A plain navigation key sets no message of its own, but must
        // still clear the stale one left by the previous input.
        ed.update(key('l'));
        assert_eq!(ed.message(), None);
    }

    #[cfg(feature = "syntax")]
    mod with_language {
        use super::*;

        const RUST_SAMPLE: &str = "fn main() {\n    let s = \"hi\";\n}\n";

        fn rust_editor(text: &str) -> EditorWidget {
            EditorWidget::vim("e", text).with_language(SyntaxLanguage::Rust)
        }

        #[test]
        fn colours_keywords_and_strings_through_the_theme() {
            let ed = rust_editor(RUST_SAMPLE);
            let theme = Theme::default();
            let d = ed.descriptor(Rect::default());

            let fn_span = d.lines[0]
                .spans
                .iter()
                .find(|s| (s.start_byte, s.end_byte) == (0, 2))
                .expect("`fn` highlighted");
            assert_eq!(fn_span.style.fg, theme.accent_fg, "keyword colour");

            let let_span = d.lines[1]
                .spans
                .iter()
                .find(|s| (s.start_byte, s.end_byte) == (4, 7))
                .expect("`let` highlighted");
            assert_eq!(let_span.style.fg, theme.accent_fg, "keyword colour");

            // `    let s = "hi";` — the quoted string (with its quotes) is
            // bytes 12..16.
            let string_span = d.lines[1]
                .spans
                .iter()
                .find(|s| (s.start_byte, s.end_byte) == (12, 16))
                .expect("string literal highlighted");
            assert_eq!(string_span.style.fg, theme.match_fg, "string colour");
            assert_ne!(
                string_span.style.fg, fn_span.style.fg,
                "keyword and string are distinct colours"
            );
        }

        #[test]
        fn with_highlighter_overrides_the_attached_syntax() {
            let ed = rust_editor(RUST_SAMPLE).with_highlighter(|_, _| Vec::new());
            let d = ed.descriptor(Rect::default());
            assert!(
                d.lines[0].spans.is_empty(),
                "an explicit highlighter wins over the attached Syntax"
            );
        }

        #[test]
        fn set_text_reparses_to_match_a_fresh_widget_on_the_same_text() {
            let mut ed = rust_editor(RUST_SAMPLE);
            let replaced = "fn other() -> i32 {\n    42\n}\n";
            ed.set_text(replaced);
            let after = ed.descriptor(Rect::default()).lines;
            let fresh = rust_editor(replaced).descriptor(Rect::default()).lines;
            assert_eq!(
                after, fresh,
                "set_text's reparse must match a from-scratch parse"
            );
        }

        #[test]
        fn typing_then_undo_restores_the_original_spans() {
            let mut ed = rust_editor(RUST_SAMPLE);
            let before = ed.descriptor(Rect::default()).lines;

            for c in "ix".chars() {
                ed.update(key(c));
            }
            ed.update(EditorInput::key(
                Key::Named(NamedKey::Escape),
                Modifiers::default(),
            ));
            assert_eq!(ed.text(), format!("x{RUST_SAMPLE}"));
            ed.update(key('u'));
            assert_eq!(ed.text(), RUST_SAMPLE);

            let after = ed.descriptor(Rect::default()).lines;
            assert_eq!(
                before, after,
                "undo must restore the original highlight spans, not just the text"
            );
        }

        /// Same shape as
        /// `insert_then_frame_cost_through_the_widget_does_not_grow_with_document_size`,
        /// but with a `Syntax` tree attached — the path `Syntax::line_highlights`
        /// used to re-extract over the whole document on every single
        /// frame, and `Syntax::apply_edit`/undo's own `reparse` used to
        /// double-copy the whole document on every edit. A debug build on
        /// a loaded CI runner can't promise the issue's own release-build
        /// `8ms` number, so this keeps the same ratio-based bound its
        /// sibling test uses: a 100k-line document must not cost
        /// asymptotically more per insert+frame than a 1,000-line one.
        #[test]
        fn insert_then_frame_cost_with_syntax_does_not_grow_with_document_size() {
            const SMALL: usize = 1_000;
            const LARGE: usize = 100_000;
            const ITERS: usize = 30;
            // Tree-sitter's own grammar tables run through its C parsing
            // engine with no optimisation in a `cargo test` debug build
            // (this workspace has no `opt-level` override for it), so a
            // debug run is a great deal slower in absolute terms than the
            // issue's own release-build "8ms" target — the bound below is
            // calibrated to the realistic fixture `make_widget` builds
            // (~67ms observed on this machine, debug), not that target.
            const ABSOLUTE_MS_BOUND: f64 = if cfg!(debug_assertions) { 150.0 } else { 15.0 };
            const RATIO_BOUND: f64 = 20.0;
            const MIN_FLOOR_MS: f64 = 0.25;

            fn make_widget(lines: usize) -> EditorWidget {
                // Nested functions with real bodies (~20 lines each), not
                // one top-level item per line: a real 100k-line Rust file
                // is a few thousand top-level items at most, never one
                // per source line, and tree-sitter's own incremental
                // reparse/diff cost scales with top-level sibling count,
                // not file size — a one-line-per-function fixture would
                // be measuring tree-sitter's documented worst case, not
                // this crate's own behaviour.
                let mut text = String::with_capacity(lines * 24);
                let mut remaining = lines;
                let mut fn_i = 0usize;
                while remaining > 2 {
                    let body = 20.min(remaining - 2);
                    text.push_str(&format!("fn f{fn_i}() {{\n"));
                    for j in 0..body {
                        text.push_str(&format!("    let v{j} = {j};\n"));
                    }
                    text.push_str("}\n");
                    remaining -= body + 2;
                    fn_i += 1;
                }
                let mut ed = rust_editor(&text).with_line_numbers(false);
                ed.jump_to(Pos::new(lines / 2, 0));
                let _ = ed.descriptor(Rect::default()); // warm every cache before timing
                ed
            }

            fn ms_per_insert_and_frame(ed: &mut EditorWidget, iters: usize) -> f64 {
                let start = std::time::Instant::now();
                for _ in 0..iters {
                    ed.update(key('x'));
                    std::hint::black_box(ed.descriptor(Rect::default()));
                }
                start.elapsed().as_secs_f64() * 1000.0 / iters as f64
            }

            let mut small = make_widget(SMALL);
            let mut large = make_widget(LARGE);
            let small_ms = ms_per_insert_and_frame(&mut small, ITERS);
            let large_ms = ms_per_insert_and_frame(&mut large, ITERS);

            assert!(
                small_ms < ABSOLUTE_MS_BOUND,
                "insert+frame with syntax at {SMALL} lines cost {small_ms:.4}ms, over the \
                 {ABSOLUTE_MS_BOUND}ms ceiling"
            );
            assert!(
                large_ms < ABSOLUTE_MS_BOUND,
                "insert+frame with syntax at {LARGE} lines cost {large_ms:.4}ms, over the \
                 {ABSOLUTE_MS_BOUND}ms ceiling -- its cost has started growing with the \
                 document's line count again"
            );
            let bound = (small_ms * RATIO_BOUND).max(MIN_FLOOR_MS);
            assert!(
                large_ms <= bound,
                "insert+frame with syntax cost {large_ms:.4}ms at {LARGE} lines but only \
                 {small_ms:.4}ms at {SMALL} -- that's {:.1}x, over the {RATIO_BOUND}x bound: \
                 its cost is growing with the document's line count again",
                large_ms / small_ms.max(f64::MIN_POSITIVE)
            );
        }
    }

    /// `=` re-indenting through [`EditorWidget`]: `==`, a counted `3==`,
    /// the `=ip` text object, `gg=G` over the whole buffer, and Visual
    /// mode's own `V…=` — each one undone with a single `u`, the same
    /// acceptance bar `<`/`>` already meet.
    #[cfg(feature = "syntax")]
    mod reindent {
        use super::*;

        fn rust_editor(text: &str) -> EditorWidget {
            let mut ctx = quadraui_editor::keymap::VimHostContext::default();
            ctx.shiftwidth = 4;
            ctx.tabstop = 4;
            ctx.expandtab = true;
            EditorWidget::new("e", text, Box::new(VimKeymap::new(ctx)))
                .with_language(SyntaxLanguage::Rust)
        }

        #[test]
        fn double_equals_reindents_the_current_line_and_undoes_with_u() {
            let mut ed = rust_editor("fn f() {\nlet x = 1;\n}\n");
            ed.update(key('j'));
            type_str(&mut ed, "==");
            assert_eq!(ed.text(), "fn f() {\n    let x = 1;\n}\n");
            type_str(&mut ed, "u");
            assert_eq!(ed.text(), "fn f() {\nlet x = 1;\n}\n");
        }

        #[test]
        fn counted_equals_reindents_that_many_lines_as_one_undo_step() {
            let mut ed = rust_editor("fn f() {\nlet x = 1;\nlet y = 2;\n}\n");
            ed.update(key('j'));
            type_str(&mut ed, "3==");
            assert_eq!(ed.text(), "fn f() {\n    let x = 1;\n    let y = 2;\n}\n");
            type_str(&mut ed, "u");
            assert_eq!(ed.text(), "fn f() {\nlet x = 1;\nlet y = 2;\n}\n");
        }

        #[test]
        fn equals_i_p_reindents_the_inner_paragraph_as_one_undo_step() {
            let mut ed = rust_editor("fn f() {\nlet x = 1;\nlet y = 2;\n}\n\nfn g() {}\n");
            ed.update(key('j'));
            type_str(&mut ed, "=ip");
            assert_eq!(
                ed.text(),
                "fn f() {\n    let x = 1;\n    let y = 2;\n}\n\nfn g() {}\n"
            );
            type_str(&mut ed, "u");
            assert_eq!(
                ed.text(),
                "fn f() {\nlet x = 1;\nlet y = 2;\n}\n\nfn g() {}\n"
            );
        }

        #[test]
        fn gg_equals_g_reindents_the_whole_buffer_as_one_undo_step() {
            let mut ed =
                rust_editor("fn main() {\nlet x = 1;\n  if x == 1 {\nprintln!(\"{}\", x);\n}\n}\n");
            type_str(&mut ed, "gg=G");
            assert_eq!(
                ed.text(),
                "fn main() {\n    let x = 1;\n    if x == 1 {\n        println!(\"{}\", x);\n    }\n}\n"
            );
            type_str(&mut ed, "u");
            assert_eq!(
                ed.text(),
                "fn main() {\nlet x = 1;\n  if x == 1 {\nprintln!(\"{}\", x);\n}\n}\n"
            );
        }

        #[test]
        fn visual_line_equals_reindents_the_selected_lines_as_one_undo_step() {
            let mut ed = rust_editor("fn f() {\nlet x = 1;\nlet y = 2;\n}\n");
            ed.update(key('j'));
            type_str(&mut ed, "Vj=");
            assert_eq!(ed.text(), "fn f() {\n    let x = 1;\n    let y = 2;\n}\n");
            type_str(&mut ed, "u");
            assert_eq!(ed.text(), "fn f() {\nlet x = 1;\nlet y = 2;\n}\n");
        }

        #[test]
        fn second_pass_over_an_already_reindented_buffer_is_a_no_op() {
            let mut ed = rust_editor("fn f() {\nlet x = 1;\n}\n");
            ed.update(key('j'));
            type_str(&mut ed, "==");
            let once = ed.text();
            type_str(&mut ed, "==");
            assert_eq!(
                ed.text(),
                once,
                "a second `==` on an already-reindented line changes nothing"
            );
        }

        #[test]
        fn reindent_selection_drives_the_same_reindenter_outside_either_keymap() {
            let mut ed = rust_editor("fn f() {\nlet x = 1;\nlet y = 2;\n}\n");
            // A bare cursor (anchor == head) on line 1 only — `ip`-less
            // `=ip`-equivalent menu action over just the current line.
            if let Some(mut view) = ed.session_view_mut() {
                view.set_selections(Selections::single(Selection::new(
                    Pos::new(1, 0),
                    Pos::new(1, 0),
                )));
            }
            assert!(ed.reindent_selection());
            assert_eq!(ed.text(), "fn f() {\n    let x = 1;\nlet y = 2;\n}\n");
        }

        /// [`EditorWidget::set_auto_reindent`]`(false)` leaves the buffer
        /// untouched and hands the raw `CommandId::INDENT` command back
        /// to the app instead — the escape hatch an app with its own
        /// indenter needs.
        #[test]
        fn auto_reindent_off_leaves_the_buffer_untouched_and_reports_the_command() {
            let mut ed = rust_editor("fn f() {\nlet x = 1;\n}\n");
            ed.set_auto_reindent(false);
            ed.update(key('j'));
            type_str(&mut ed, "==");
            assert_eq!(
                ed.text(),
                "fn f() {\nlet x = 1;\n}\n",
                "the buffer is untouched with auto-reindent off"
            );
            assert_eq!(
                ed.take_host_commands(),
                vec![(
                    CommandId::INDENT.to_string(),
                    vec!["1".to_string(), "1".to_string()]
                )]
            );
        }
    }
}
