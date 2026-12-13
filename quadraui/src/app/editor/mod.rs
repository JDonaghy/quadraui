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
//! Input reaches the session two ways. A key press while the editor holds
//! keyboard focus goes through the view's [`quadraui_editor::Keymap`]
//! ([`quadraui_editor::Editor::handle_key`]), so undo, mode switches and
//! clipboard all follow the keymap's own grammar. A pointer press places
//! the primary cursor (Shift extends the selection, a drag extends it
//! further), and the wheel scrolls. Each input carries the size the
//! editor was placed at, so the scroll position follows the cursor at the
//! real viewport size.

mod keys;

use quadraui_editor::{Editor as Session, Keymap, UndoKind, View as SessionView, ViewId};
use quadraui_editor::{EditorHost, VimKeymap, VsCodeKeymap};
use quadraui_text::{Effect, Pos, Selection, Selections};

use super::node::{widget, Node};
use crate::behaviour::scroll::ensure_visible;
use crate::event::{Key, Rect, UiEvent};
use crate::interactive::PointerKind;
use crate::primitives::editor::{
    CursorPos, CursorShape, Editor, EditorCursor, EditorEvent, EditorHit, EditorLine,
    EditorSelection, EditorStyledSpan, SelectionKind,
};
use crate::types::Modifiers;
use crate::types::WidgetId;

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
    session: Session,
    view: ViewId,
    highlighter: Option<Highlighter>,
    line_numbers: bool,
    message: Option<String>,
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
}

/// Collects the session's status messages.
#[derive(Default)]
struct Host {
    message: Option<String>,
}

impl EditorHost for Host {
    fn message(&mut self, text: String) {
        self.message = Some(text);
    }
}

impl EditorWidget {
    /// A session on `text` driven by `keymap`, addressed as `id`.
    pub fn new(id: &str, text: &str, keymap: Box<dyn Keymap>) -> Self {
        let mut session = Session::new();
        let document = session.open_document(text, UndoKind::Linear);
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

    /// Shows `view` of an existing `session`, addressed as `id`.
    pub fn from_session(id: &str, session: Session, view: ViewId) -> Self {
        Self {
            id: WidgetId::new(id),
            session,
            view,
            highlighter: None,
            line_numbers: true,
            message: None,
        }
    }

    /// Sets the function that computes each line's syntax spans.
    pub fn with_highlighter(
        mut self,
        highlighter: impl Fn(usize, &str) -> Vec<EditorStyledSpan> + 'static,
    ) -> Self {
        self.highlighter = Some(Box::new(highlighter));
        self
    }

    /// Shows or hides the line-number gutter (shown by default).
    pub fn with_line_numbers(mut self, line_numbers: bool) -> Self {
        self.line_numbers = line_numbers;
        self
    }

    /// The id the widget is addressed by.
    pub fn id(&self) -> WidgetId {
        self.id
    }

    /// The editing session.
    pub fn session(&self) -> &Session {
        &self.session
    }

    /// The editing session, for a change this widget has no method for.
    pub fn session_mut(&mut self) -> &mut Session {
        &mut self.session
    }

    /// The id of the session view this widget shows.
    pub fn view_id(&self) -> ViewId {
        self.view
    }

    fn session_view(&self) -> Option<&SessionView> {
        self.session.view(self.view)
    }

    /// The document's whole text.
    pub fn text(&self) -> String {
        self.session_view()
            .and_then(|v| self.session.document(v.document()))
            .map(|d| d.text())
            .unwrap_or_default()
    }

    /// The view's selections; the primary one holds the cursor.
    pub fn selections(&self) -> Option<&Selections> {
        self.session_view().map(|v| v.selections())
    }

    /// The keymap's name for its current mode (`"Normal"`, `"Insert"`, …);
    /// empty until it reports one.
    pub fn mode_label(&self) -> &str {
        self.session_view().map_or("", |v| v.mode_label())
    }

    /// The active keymap's name: `"vim"` or `"vscode"`.
    pub fn keymap_name(&self) -> &'static str {
        self.session_view().map_or("", |v| v.keymap_name())
    }

    /// The last status message the keymap reported.
    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    /// Swaps the keymap, keeping the selections and closing whatever the
    /// outgoing keymap left open (a vim Insert session's undo group).
    pub fn set_keymap(&mut self, keymap: Box<dyn Keymap>) {
        let mut host = Host::default();
        self.session.set_keymap(&mut host, self.view, keymap);
        self.take_message(host);
    }

    /// The node showing this editor. `message` wraps each input it
    /// reports in the view's own message type.
    pub fn node<M: 'static>(&self, message: impl Fn(EditorInput) -> M + 'static) -> Node<M> {
        widget::<M, Editor>(self.descriptor(Rect::default())).on_leaf(move |cx, event| {
            let (rows, cols) = cx.cells();
            let kind = input_for(cx.id, cx.focused, event)?;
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
            if let Some(view) = self.session.view_mut(self.view) {
                view.set_viewport_size(rows.max(1), cols.max(1));
            }
        }
        let unhandled = match input.kind {
            InputKind::Key { key, mods } => {
                if let Some(undo) = self.history_step(&key, mods) {
                    self.step_history(undo);
                    self.scroll_to_cursor();
                    return Vec::new();
                }
                let mut host = Host::default();
                let effects =
                    self.session
                        .handle_key(&mut host, self.view, key.into(), mods.into());
                self.take_message(host);
                effects
            }
            InputKind::Place { line, col, extend } => {
                self.place_cursor(line, col, extend);
                Vec::new()
            }
            InputKind::SelectWord { line, col, extend } => {
                self.select_word(line, col, extend);
                Vec::new()
            }
            InputKind::Scroll { lines } => {
                self.scroll_by(lines);
                return Vec::new();
            }
        };
        self.scroll_to_cursor();
        unhandled
    }

    /// Whether `key` is the keymap's undo (`Some(true)`) or redo
    /// (`Some(false)`) binding: `u`/`Ctrl-R` in vim's Normal mode,
    /// `Ctrl-Z` and `Ctrl-Y`/`Ctrl-Shift-Z` in VS Code. Neither keymap's
    /// grammar has these yet, so the widget runs them against the
    /// document's own undo history.
    ///
    /// Vim's branch only fires when the engine isn't already mid
    /// multi-key command or count prefix (`fu`'s `u` is the find target
    /// for `f`, not a request to undo; `3u` is "undo 3 times" once the
    /// grammar grows a count, not one undo with `3` discarded) — see
    /// [`quadraui_editor::View::has_pending_normal_input`].
    fn history_step(&self, key: &Key, mods: Modifiers) -> Option<bool> {
        let Key::Char(c) = key else {
            return None;
        };
        let c = c.to_ascii_lowercase();
        let plain = !(mods.ctrl || mods.alt || mods.cmd);
        let ctrl = (mods.ctrl || mods.cmd) && !mods.alt;
        let vim_pending = self
            .session_view()
            .is_some_and(|v| v.has_pending_normal_input());
        match self.keymap_name() {
            "vim" if !vim_pending && matches!(self.mode_label(), "" | "Normal") => match c {
                'u' if plain => Some(true),
                'r' if ctrl && !mods.shift => Some(false),
                _ => None,
            },
            "vscode" => match c {
                'z' if ctrl => Some(!mods.shift),
                'y' if ctrl && !mods.shift => Some(false),
                _ => None,
            },
            _ => None,
        }
    }

    /// Undoes (`undo`) or redoes one step of the document's history and
    /// pulls the selections back inside the restored text.
    fn step_history(&mut self, undo: bool) {
        let Some(doc_id) = self.session_view().map(|v| v.document()) else {
            return;
        };
        let Some(doc) = self.session.document_mut(doc_id) else {
            return;
        };
        let changed = if undo { doc.undo() } else { doc.redo() };
        if !changed {
            self.message = Some(if undo {
                "Already at oldest change".into()
            } else {
                "Already at newest change".into()
            });
            return;
        }
        let last = self.line_count() - 1;
        let lens: Vec<usize> = (0..=last).map(|l| self.line_len(l)).collect();
        let clamp = |pos: Pos| {
            let line = pos.line.min(last);
            Pos::new(line, pos.col.min(lens[line]))
        };
        if let Some(view) = self.session.view_mut(self.view) {
            let mut sels = view.selections().clone();
            sels.map(|sel| Selection::cursor(clamp(sel.head)));
            view.set_selections(sels);
        }
    }

    /// The gutter's width in cells: the line numbers plus one space.
    fn gutter_cells(&self) -> usize {
        if self.line_numbers {
            self.line_count().to_string().len() + 1
        } else {
            0
        }
    }

    fn take_message(&mut self, host: Host) {
        if host.message.is_some() {
            self.message = host.message;
        }
    }

    fn line_count(&self) -> usize {
        self.session_view()
            .and_then(|v| self.session.document(v.document()))
            .map_or(1, |d| d.line_count().max(1))
    }

    fn line_len(&self, line: usize) -> usize {
        self.session_view()
            .and_then(|v| self.session.document(v.document()))
            .and_then(|d| {
                d.line(line)
                    .map(|l| l.trim_end_matches('\n').chars().count())
            })
            .unwrap_or(0)
    }

    fn place_cursor(&mut self, line: usize, col: usize, extend: bool) {
        let line = line.min(self.line_count() - 1);
        let pos = Pos::new(line, col.min(self.line_len(line)));
        let Some(view) = self.session.view_mut(self.view) else {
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
            .and_then(|v| self.session.document(v.document()))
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
        let Some(view) = self.session.view_mut(self.view) else {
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
        let last = self.line_count() - 1;
        if let Some(view) = self.session.view_mut(self.view) {
            let top = view.scroll_top().saturating_add_signed(lines).min(last);
            let left = view.scroll_left();
            view.set_scroll(top, left);
        }
    }

    /// Scrolls just far enough to show the primary cursor.
    fn scroll_to_cursor(&mut self) {
        let Some(view) = self.session.view_mut(self.view) else {
            return;
        };
        let head = view.selections().primary().head;
        let (rows, cols) = view.viewport_size();
        let top = ensure_visible(view.scroll_top(), rows, head.line);
        let left = ensure_visible(view.scroll_left(), cols, head.col);
        view.set_scroll(top, left);
    }

    /// The [`crate::Editor`] descriptor for the current state, at `rect`.
    pub fn descriptor(&self, rect: Rect) -> Editor {
        let mut editor = Editor::new(self.id, rect);
        let Some(view) = self.session_view() else {
            return editor;
        };
        let Some(doc) = self.session.document(view.document()) else {
            return editor;
        };
        let total = doc.line_count().max(1);
        let top = view.scroll_top().min(total - 1);
        let (rows, _) = view.viewport_size();
        let primary = *view.selections().primary();
        let digits = self.gutter_cells().saturating_sub(1);
        // The view's viewport size is the last placed size an input
        // reported, and none has before the first one; the primitive
        // clips whatever falls past its rect, so a floor of rows keeps a
        // tall first frame full.
        editor.lines = (top..total.min(top + rows.max(MIN_ROWS)))
            .map(|idx| {
                let raw = doc.line(idx).unwrap_or_default();
                let text = raw.trim_end_matches('\n');
                EditorLine {
                    raw_text: text.to_string(),
                    gutter_text: if self.line_numbers {
                        format!("{:>digits$} ", idx + 1)
                    } else {
                        String::new()
                    },
                    spans: self
                        .highlighter
                        .as_ref()
                        .map_or_else(Vec::new, |h| h(idx, text)),
                    line_idx: idx,
                    is_current_line: idx == primary.head.line,
                    is_fold_header: false,
                    folded_line_count: 0,
                    git_diff: None,
                    diff_status: None,
                    diagnostics: Vec::new(),
                    spell_errors: Vec::new(),
                    is_breakpoint: false,
                    is_conditional_bp: false,
                    is_dap_current: false,
                    is_wrap_continuation: false,
                    segment_col_offset: 0,
                    annotation: None,
                    annotation_runs: Vec::new(),
                    ghost_suffix: None,
                    is_ghost_continuation: false,
                    indent_guides: Vec::new(),
                    colorcolumns: Vec::new(),
                }
            })
            .collect();
        editor.total_lines = total;
        editor.scroll_top = top;
        editor.scroll_left = view.scroll_left();
        editor.max_col = (0..total).map(|l| self.line_len(l)).max().unwrap_or(0);
        editor.gutter_char_width = self.gutter_cells();
        editor.is_active = true;
        editor.cursorline = true;

        let visual = visual_kind(view);
        let block = view.keymap_name() == "vim" && !view.mode_label().starts_with("Insert");
        let on_screen = |pos: Pos| {
            (pos.line >= top && pos.line < top + editor.lines.len()).then(|| CursorPos {
                view_line: pos.line - top,
                col: pos.col,
            })
        };
        editor.cursor = on_screen(primary.head).map(|pos| EditorCursor {
            pos,
            shape: if block {
                CursorShape::Block
            } else {
                CursorShape::Bar
            },
        });
        editor.selection = selection_of(&primary, visual, |l| self.line_len(l));
        let primary_index = view.selections().primary_index();
        for (i, sel) in view.selections().iter().enumerate() {
            if i == primary_index {
                continue;
            }
            editor.extra_cursors.extend(on_screen(sel.head));
            editor
                .extra_selections
                .extend(selection_of(sel, visual, |l| self.line_len(l)));
        }
        editor
    }
}

/// The input `event` is for the editor `id`, if any.
fn input_for(id: WidgetId, focused: bool, event: &UiEvent) -> Option<InputKind> {
    match event {
        UiEvent::KeyPressed { key, modifiers, .. } if focused => Some(InputKind::Key {
            key: key.clone(),
            mods: *modifiers,
        }),
        UiEvent::CharTyped(c) if focused => Some(InputKind::Key {
            key: Key::Char(*c),
            mods: Modifiers::default(),
        }),
        UiEvent::Editor(target, event) if *target == id => match event {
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

/// The primitive's inclusive selection for `sel`, or `None` for a bare
/// cursor outside vim's Visual modes.
fn selection_of(
    sel: &Selection,
    visual: Option<SelectionKind>,
    line_len: impl Fn(usize) -> usize,
) -> Option<EditorSelection> {
    let (start, end) = if sel.anchor <= sel.head {
        (sel.anchor, sel.head)
    } else {
        (sel.head, sel.anchor)
    };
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
    use crate::event::NamedKey;

    fn key(c: char) -> EditorInput {
        EditorInput::key(Key::Char(c), Modifiers::default())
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
    fn vim_count_prefix_is_not_stolen_as_undo() {
        // A bare count prefix (`3`) must still reach the engine as part
        // of the next command instead of being discarded by an
        // intercepted `u`.
        let mut ed = EditorWidget::vim("e", "hello");
        ed.update(key('x'));
        assert_eq!(ed.text(), "ello");
        ed.update(key('3'));
        ed.update(key('u'));
        // The vim grammar has no `u` motion of its own, so `3u` is simply
        // an unrecognized Normal-mode command — the point is that the
        // widget's undo binding did not fire and swallow the `x`.
        assert_eq!(ed.text(), "ello", "3u must not undo the x");
    }

    #[test]
    fn descriptor_carries_text_cursor_and_gutter() {
        let ed = EditorWidget::vscode("e", "one\ntwo");
        let d = ed.descriptor(Rect::default());
        assert_eq!(d.lines.len(), 2);
        assert_eq!(d.lines[1].raw_text, "two");
        assert_eq!(d.lines[1].gutter_text, "2 ");
        assert_eq!(d.gutter_char_width, 2);
        let cursor = d.cursor.expect("cursor");
        assert_eq!((cursor.pos.view_line, cursor.pos.col), (0, 0));
        assert_eq!(cursor.shape, CursorShape::Bar);
        assert!(d.selection.is_none());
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
        let place = |col, extend| EditorInput {
            kind: InputKind::Place {
                line: 0,
                col,
                extend,
            },
            viewport: None,
        };
        ed.update(place(2, false));
        ed.update(place(99, true));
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
        ed.update(EditorInput {
            kind: InputKind::SelectWord {
                line: 0,
                col: 7,
                extend: false,
            },
            viewport: None,
        });
        let primary = *ed.selections().expect("view").primary();
        assert_eq!(primary.anchor, Pos::new(0, 6));
        assert_eq!(primary.head, Pos::new(0, 11));
    }

    #[test]
    fn shift_double_click_extends_to_the_word_far_edge() {
        let mut ed = EditorWidget::vscode("e", "hello world");
        ed.update(EditorInput {
            kind: InputKind::Place {
                line: 0,
                col: 2,
                extend: false,
            },
            viewport: None,
        });
        ed.update(EditorInput {
            kind: InputKind::SelectWord {
                line: 0,
                col: 7,
                extend: true,
            },
            viewport: None,
        });
        let primary = *ed.selections().expect("view").primary();
        assert_eq!(primary.anchor, Pos::new(0, 2));
        assert_eq!(primary.head, Pos::new(0, 11));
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
        let kind = input_for(id, true, &event).expect("mapped");
        assert_eq!(
            kind,
            InputKind::SelectWord {
                line: 0,
                col: 7,
                extend: false,
            }
        );
    }
}
